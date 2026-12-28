//! `Core\Json`: its own reader and its own writer.
//!
//! The registry (`crates/nvs-stdlib/src/registry.rs`, published by `nvs meta --json`)
//! is the one source of every signature, `rule:core-api/field-wise-precedence`. What
//! belongs here is how a document is read and written, the two shapes JSON has that
//! Novis does not, and the places this module refuses a value the C
//! `json_encode`/`json_decode` would have degraded instead.
//!
//! # The reader
//!
//! RFC 8259 is somebody else's specification, and
//! `rule:packaging/somebody-elses-specification-is-a-crate` argues why this
//! module owns its reader anyway. [`reader`] is a pull tokenizer: one event
//! per call, the grammar checked against one bit per open level, held inline,
//! and no recursion, so a document's depth is a loop bound and no caller
//! switches stacks. Every consumer is a loop over its events. [`build`] makes
//! [`nvs_runtime::NvsArray`]s and [`Value`]s directly, one allocation per
//! object key. `decodeAs<T>`'s [`fill`] is driven by the class's field list,
//! so an object the class fills becomes one slot per field and never an
//! array. [`secret_values`] finds the secret fields' spans in one read.
//! Nothing is ever materialized twice.
//!
//! The reader keeps `serde_json`'s message text, line and column for every
//! syntax error, because `.out` files pin them, and its tests hold it to that
//! crate as their oracle over every saved fuzz input.
//!
//! **What it spends:** per decode, one frame per open level in each
//! consumer's `Vec`, asked from the request's budget before it grows, and a
//! scratch buffer for a string with escapes. Both are freed with the call.
//!
//! # The writer
//!
//! [`Encodable`] walks the value, and [`Sink`] writes every byte: the
//! punctuation, the `pretty` profile's indentation, the numbers and the
//! strings. An integer is written in decimal from a buffer on the stack. A
//! float is written by `zmij`, the formatter `serde_json` itself calls. Each
//! string and key is written by [`escaped`], in one read of its bytes, against
//! one table, [`ESCAPE`]. The table has JSON's own escapes and the six of
//! `rule:security/json-text-is-safe-inside-html`: `<`, `>`, `&`, `'`, U+2028
//! and U+2029. There is no option to turn the six off, so the compact and the
//! pretty profile, `encodeEach` and every other writer of a program's values
//! in this crate escape them.
//!
//! `{ escapeUnicode: true }` is the same pass with one more class of byte:
//! the first byte of a non-ASCII character, whose character is written as
//! its `\uXXXX` escape, or a surrogate pair past U+FFFF. Its document is
//! written once, as a plain one is.
//!
//! **What it spends:** the document's chunks, and six bytes per escaped
//! character. A string with nothing to escape is copied in one write.
//!
//! # The refusals
//!
//! Each is `rule:core-api/shape-rules` R4
//! ("failure throws") applied where PHP's `json_encode`/`json_decode` returned
//! a degraded value instead:
//!
//! * **Nesting past `maximumDepth` throws**, and the cap is on by default at
//!   [`DEFAULT_MAX_DEPTH`] rather than opt-in — nesting is the one JSON input
//!   that costs unbounded work before any value exists. [`DEPTH_CEILING`] is
//!   the hard bound a call cannot raise past
//!   (`rule:http-server/engine-depth-is-bounded-per-decoder`). What
//!   it bounds is structure that is legal and merely deep: a value that
//!   encloses itself is refused by the entry below before this one can be
//!   reached, so the two failures name themselves rather than both reading as
//!   nesting.
//! * **A value the walk is already inside throws**, naming the dotted chain of
//!   keys that closed the cycle —
//!   `rule:classes/an-encoder-ends-a-cycle-by-identity`, decided against the
//!   [`Stack`] the walk descends on. The chain is what encloses the value and
//!   not everything already written, so an object two properties both hold is
//!   written out twice: JSON can express repetition and not sharing. Nothing
//!   is substituted into the document to stand for the cycle, because this
//!   document is somebody else's contract rather than our own diagnostic
//!   format.
//! * **An integer literal outside `int` throws, at any length**, rather than
//!   degrading to `float`: silent precision loss on a wire format is the bug
//!   `JSON_BIGINT_AS_STRING` exists to work around. A literal with no fraction
//!   and no exponent past `i64::MAX` is "too large for `int`", and one below
//!   `i64::MIN` is "too small", at the column after the literal. [`reader`]
//!   counts the digits as it reads them, so the message shows at most the
//!   first 32 and then `...`, and a long literal cannot fill a log line. A
//!   typed decode still reads such a literal into a `float` field, and a `uint`
//!   field takes one up to `u64::MAX`, since the program named that type.
//! * **A key written twice in one object throws**, naming the key
//!   (`rule:errors/ambiguous-input-refused`). Two readers keep different
//!   copies of a repeated key, so the document says two things at once. The
//!   insert's own lookup reports the repeat, and under `decodeAs` a declared
//!   key's own slot does, so the check costs nothing there. A key the class
//!   does not declare is kept in a set until its object is read, which is the
//!   one place the check spends memory.
//! * **A non-finite `float` refuses to encode.** JSON has no `NaN` and no
//!   `Infinity`; PHP's `json_encode` fails too, but only if
//!   `JSON_PARTIAL_OUTPUT_ON_ERROR` was not passed, and there is no such flag
//!   here.
//!
//! # A shape is a second contract, not a second walk
//!
//! `rule:types/shape-type`'s `{ n: int }` may be written where `decodeAs<T>`
//! takes its type argument, and what reaches this module is two things: the
//! class the compiler synthesized for the shape's *field names*, and a
//! [`nvs_runtime::ShapeCodec`] carrying the field *types*. They are separate
//! because `{ n: int }` and `{ n: string }` share one class, so a shape's wire
//! types have nowhere on a descriptor to live — `nvs-ir`'s module docs own that
//! fork and what it costs.
//!
//! [`Contract`] is the join. It answers the field list either way, so
//! [`decode_fields`] and everything under it is one walk over one
//! [`nvs_runtime::CodecField`] list rather than a decoder per door — and a
//! program catching a decode failure catches one shape of report whichever door
//! it wrote.
//!
//! **Both halves walk that list rather than code emitted per class.** A
//! compile-time pass records a deriving class's fields on its own descriptor,
//! down to the constant an absent optional key is filled with, and the walks
//! here read them off the class table they are already holding —
//! `rule:core-classes/derive-generates-what-is-missing` owns what that costs
//! and what it stores, which is nothing per object.
//!
//! Two answers differ, and each is the shape's own type saying so rather than a
//! second convention: a shape is built slot by slot ([`build_shape`]), because
//! it declares no constructor to run, and an absent optional key of one is
//! `rule:core-api/a-nullable-field-omits-as-the-never-written-marker`'s marker
//! rather than the constructor default there is no constructor to have
//! declared — [`decode_field`]'s own doc comment owns which and why.
//!
//! # An issue's `path` is the wire key, under every nesting that encloses it
//!
//! A `decodeAs<array<C>>` reports `2.name`, a nested class's field
//! `address.city` and a list field's bad element `tags.3` — `rule:core-classes/derive-reports-every-field`'s own spelling,
//! and `rule:core-classes/derive-reports-every-field`'s dotted path. An
//! [`Issue`] carries its path as segments relative to the value that failed,
//! and each frame it passes on the way up pushes the key or position it was
//! reached through. [`decode_nested`]'s issues join the enclosing object's
//! under `address` rather than throwing where they were found, and
//! [`decode_list`]'s under `tags` and then `3`. An enum
//! costs no nesting at all: a case is its backing integer, so [`scalar`]
//! answers it as a membership test against the roster
//! [`nvs_runtime::CodecField::cases`] carries.
//!
//! # `isValid` reads and builds nothing
//!
//! It answers exactly what [`nvs_core_json_decode()`] would accept, which is the
//! property that matters. [`validate`] is a loop over the same reader's events
//! that keeps only a set of keys for each open object, to refuse a repeated
//! key as `decode` does. On a 109 KB document it took 0.97 ms a call where
//! decoding and discarding took 2.25 ms. A document `decode` could not build
//! under the memory limit is answered `true` when its keys fit.
//!
//! # A value type crosses as text, not as its slots
//!
//! `rule:core-classes/derive-property-list` admits the named `Core` value types as
//! fields and JSON has a type for none of them. Each of them crosses as a
//! **string** — written by [`Encodable`] and read by [`scalar`], so a document
//! this crate writes is one it accepts back.
//!
//! A `decimal` is `"19.99"`. JSON has one number type and every consumer reads
//! it as an `f64`, including [`build`], so a `decimal` written as a number
//! comes back rounded — the degradation the integer band above already refuses.
//! The cost is that a client sees a string where it may have expected a number,
//! spent under `rule:programs/memory-priority` to buy exactness, which is
//! the whole of what `rule:types/decimal` makes the type for.
//!
//! The seven classes of [`VALUE_TEXT`] cross as the text their own class reads
//! back, one row each, and that table is the one place the encoder, the
//! decoder and an issue's message look a class up:
//!
//! | Class | Text | Read by |
//! |---|---|---|
//! | `Core\Time\Date` | `"2026-01-05"` | `Date::fromIso` |
//! | `Core\Time\TimeOfDay` | `"08:30:00"` | `TimeOfDay::fromIso` |
//! | `Core\Time\Instant` | `"2024-03-01T12:00:00Z"` (RFC 3339) | `Instant::fromIso` |
//! | `Core\Time\DateTime` | `"2026-01-05T08:30:00+01:00[Europe/Vienna]"` (RFC 9557) | `DateTime::fromIso` |
//! | `Core\Time\Duration` | `"1h30m"` | `Duration::parse` |
//! | `Core\Time\Zone` | `"Europe/Vienna"`, or `"+01:00"` for a fixed zone | `Zone::of` |
//! | `Core\Uuid` | `"0190f3a2-7b1c-7def-8a12-3456789abcde"` | `Core\Uuid::parse` |
//!
//! The four time texts are the ones `nvs_runtime::iso` reads for `fromIso`, a
//! route and a command argument alike, so one value has one text at every
//! door. A `DateTime` needs its `[Zone]`, because a document has no zone
//! argument to fall back on. A negative `Duration` refuses to encode, because
//! `Duration::parse` refuses the `-` its `toString` writes. A value is **not**
//! the object its slots would spell — an `Instant`'s epoch second and
//! subsecond nanosecond are this runtime's storage and no part of what a
//! document promises. `crate::db` answers the same question at the other door
//! and answers it differently, because a column has its own components to
//! build one out of. `Core\Uri` is a `Core` value type with no row here, and
//! a field of it is `E0756`.
//!
//! **What it spends:** one string per value encoded and one parse per value
//! decoded, charged to the request, as every other field is.
//!
//! `rule:core-api/required-optional-and-nullable`'s three shipped rows are
//! answered here, and on the field itself: `nvs_runtime::CodecField::default`
//! carries the constructor parameter's own constant beside `required`, so an
//! absent optional key is filled rather than reported missing. That table's
//! fourth row is another door's — a written `= null` parameter default is
//! refused while checking, which is `nvs_types::defaults`' own gap. A **shape**
//! is in neither and never will be: it declares no constructor, so there is no
//! default to be missing, and [`decode_field`] answers an absent optional key
//! with the never-written marker instead.
//!
//! A constructor position **no field names** is not that question at all: a
//! property `#[Json\Field(skip: true)]` took off the contract while its
//! parameter stayed, so there is no field to read a constant off.
//! `nvs_types::derive`'s `check_json_sites` refuses the call that asks for an
//! instance out of a document over such a class — `E0820`, at every member that
//! writes one, and over every deriving class the written one reaches, since a
//! document is a tree. [`Fields::finish`]'s engine fault for the same shape
//! stays under it as the backstop for a class built by hand, as the row door's
//! does.
//!
//! A class that declared **no codec at all** is refused by that same pass, one
//! condition earlier and as `E0821`: `rule:core-classes/derive-attribute` makes
//! participation opt-in, so a call naming a class that carries neither
//! `#[Json\Derive]` nor a written `fromJson` names something no document can be
//! read into, and the call is where that is known. [`check_codec`]'s
//! `LogicError` stays under it on the same terms — the backstop for a
//! descriptor built by hand, which no call site named.
//!
//! **A class that wrote `fromJson` is decoded through that member**, which is
//! `rule:core-classes/derive-generates-what-is-missing` at run time: the derive
//! fills in the half a class does not write, so where the class wrote the
//! decoding half the decode **is** that member — and a field list recorded
//! beside it, the class carrying the attribute as well, is the encoder's alone.
//! [`hand_written`] is that call, and every decode reaches it —
//! the class a call site named, each element of an `array<T>` of one, and a
//! field or a list element typed as one, since a document is a tree and a door
//! at its root only is not a door. What the member is handed is the value as it
//! arrived, the member being declared over `mixed`, so this door reads a document the
//! field walk would refuse for not being an object.
//!
//! **The encoding half parts at the same place, one condition ahead of the
//! field list.** [`Stack::object`] asks the class table for
//! [`ENCODE`] before it reads the derived codec, so a class that wrote `toJson`
//! encodes as that member answers, and one carrying `#[Json\Derive]` as well
//! keeps its own encoder while the derived field list stays the decoder's. What
//! the member answers with is written at the value's own position by this same
//! walk, so a member answering with an object that wrote one of its own is one
//! more level of the same descent — counted against [`DEPTH_CEILING`], and a
//! member answering with the object it was called on is the cycle
//! `rule:classes/an-encoder-ends-a-cycle-by-identity` already ends.
//!
//! **That call may run any code, and the walk keeps what it is inside.**
//! [`Encodable`] descends through borrowed handles that take no reference of
//! their own, so a member that replaces a container the walk is inside would
//! otherwise leave a handle over freed memory. The first call under a container
//! retains it ([`Stack::hold`]), and the container is released when the walk
//! leaves it: the walk reads its next entry after the member returned, so a
//! reference for the length of the call is too short. That release, like the one
//! of what a member answered, may run the `finally` of a generator. It is safe
//! because every container still open around it is held too. A held array is a
//! shared one, so a write a member makes to it takes the copy-on-write path and
//! the document has the entries the array had. What that spends is one refcount
//! pair per container around a hand-written member, one for the object itself,
//! and nothing at all on a document with none. The [`Fault`] such a
//! member raises travels out on [`Reentry`] rather than as a [`Refused`],
//! which is a string and would lose the class a `catch` names.
//!
//! # The walk carries its own stack
//!
//! The encoder descends on a `Vec` of [`Frame`]s rather than on native ones:
//! one value is written per turn of a loop, and a container pushes a frame the
//! next turn steps into. So [`DEPTH_CEILING`] is a bound the encoder actually
//! keeps — a document nested past it is a catchable throw whatever thread the
//! request is running on, rather than an abort once that thread's stack happens
//! to run out, which is a process-wide failure on behalf of one request.
//!
//! **What it spends:** one `Vec` per encode, at most `DEPTH_CEILING - 1` frames
//! long and each frame under 64 bytes — the `const` assertion beside [`Frame`]
//! is what keeps that second half true. So tens of kilobytes for a document
//! actually nested to the ceiling, a few frames for the ones programs write,
//! and nothing at all left behind: it is released with the call, which is the
//! O(in-flight) shape `rule:programs/memory-priority` asks for.
//!
//! The stack is the ancestor chain as well, so the cycle test and the path a
//! message names a value with read off it rather than out of a second
//! structure.
//!
//! **The decoder builds objects the same way.** [`fill`] builds while the
//! reader reads, on the task's own stack, as § *`decodeAs` reads the text
//! against the class* says. [`walk`] builds from values a call already holds:
//! an object or a list nested in them pushes a [`Build`] frame, and an
//! object's constructor runs when its frame is popped, once every field is a
//! value. So
//! a document inside `maximumDepth` is built whatever the build's native frames
//! weigh, and `maximumDepth` is the only bound on its depth. Two calls still take
//! native stack, and each is compiled code with its own check: a constructor,
//! which [`Fields::finish`] compares the stack against first, and a written
//! `fromJson`.
//!
//! **What it spends:** one `Vec` per object the call site names, one frame per
//! level, and a frame is 128 bytes — the `const` assertion beside [`Build`]
//! keeps it at most that. So about 128 KB at [`DEPTH_CEILING`], freed with the
//! call. Each open object also holds its argument vector, as it did on the
//! native stack. No frame holds an issue path: an issue's path is a list of
//! segments that borrow the contract's keys, one push per level it rises
//! through, rendered once at the root. So a document's paths cost the issues'
//! own depth and never the square of the document's.
//!
//! # `decodeAs` reads the text against the class
//!
//! `Core\Json::decodeAs` and `Core\Request::jsonAs` check the class's codec
//! once ([`check_codec`]) and parse once, through [`decode_checked`], with
//! [`fill`] driven by the class's field list, building every instance while
//! they parse. A JSON object the class fills pushes one slot per field onto a
//! stack the whole decode shares ([`Builder`]). Each key is compared as bytes
//! with the declared keys, starting after the one matched last, so a document
//! in declared order costs one compare per key. Only an undeclared key is
//! validated as text and kept. At its closing brace, [`build_object`] runs
//! [`decode_fields`] over those slots and pops them, so the object's parent
//! finds a built instance, or the object's issues, in its own slot. No tree of
//! the document is ever made. Every other value is read by [`build`]
//! unchanged, so each check that loop makes is made at the same place, with
//! the same message. That covers a key the class does not declare, a `mixed`
//! field, a class that wrote its own `fromJson`, and a value of the wrong JSON
//! type, whose issue names what it found.
//!
//! **The count law.** A list of n objects of one class, each with s string
//! properties, allocates n × (1 + s) times plus a constant: the object, whose
//! storage is inline behind its header, and one string per string property.
//! [`Spares`] makes that hold: it finds each class's constructor once per
//! decode, and lends each object an argument vector an earlier object gave
//! back. Which parameters are filled is a `u64` for a class of up to 64.
//! `a_typed_decode_allocates_the_object_its_storage_and_its_strings` holds it.
//!
//! A constructor may run before a later part of the text fails to parse. That
//! failure frees every slot still on the stack and every instance built, and
//! throws the same `ParseError`. A fault a constructor raised ends the parse,
//! and is what the call throws, so of two throwing constructors the first in
//! the document wins.
//!
//! **What it spends:** nothing held past the call. Per decode, one slot stack,
//! `size_of::<Option<Found>>()` times the fields of the objects open at once,
//! so depth × fields and never the document's size, and one [`Spares`]: a
//! `(class, constructor)` pair per class it builds and one argument vector
//! per object open at once. A list field's elements wait in one vector until
//! the list's object is built. A set of undeclared keys is made only once an
//! object has one, and lives until that object is read. Generic arrays are
//! built only for the values above that [`build`] reads, and each one a built
//! object's slots held is kept until the call returns ([`Builder::kept`]),
//! because [`Lists`] knows a JSON list by its address. Every value counts one
//! step of the deadline's poll, a decrement of a plain counter ([`Deadline`]).
//!
//! `Core\Request::queryParametersAs`, `postAs` and `Core\Arr::shapeAs` hold their
//! values already, and [`hydrate`] runs the same walk over those.
//!
//! # What a list decode costs
//!
//! **A decode is linear in the document, and so is its issue list.** An
//! `array<T>` field reports every bad position, as
//! `rule:core-classes/derive-reports-every-field` asks, so a list of n bad
//! elements throws with n issues, each path the field's own plus one position.
//! That is work in proportion to what the sender wrote, which the decode
//! already does by reading it, and the request body's cap bounds both. A
//! path is formatted only for an issue, once, so a list that decodes cleanly
//! formats none. A whole document that is
//! a list, [`decode_each`], stops at the first bad element instead: which of the
//! two a list field should do is not a cost question, and it stays as written.
//!
//! # What a document costs per byte, at every size
//!
//! **Time per document byte at the largest size is within 1.5 times its time at
//! 64 KiB, or within the oracle crate's own growth on the same shape where
//! that is larger:** its parse for a decode, and its write of its own `Value`
//! for an encode. Past the caches every reader and writer pays for fresh pages and for
//! a value tree larger than the cache, and no change here removes that.
//! `tests::serde_reference_ladder` prints both, shape by shape, from 1 KiB to
//! 32 MiB. Each member's `.scale.nvs` ladder judges what the member adds above
//! the parse. Allocations per document byte do not grow with the size.
//!
//! **Peak memory per document byte**, which
//! `tests::a_response_document_of_any_size_peaks_at_its_size_plus_one_chunk`,
//! `tests::allocations_per_document_byte_do_not_grow_with_the_document` and
//! `request`'s `a_decoded_body_of_any_size_is_held_once` pin:
//!
//! * `Core\Response::sendJson`: the value, plus the document, plus one 64 KiB
//!   chunk. The encoder writes into a [`ChunkWriter`], whose chunks become the
//!   body's chunks, and nothing is copied or moved.
//! * `Core\Json::encode`: the value, plus twice the document, since the chunks
//!   are joined once into a `string`.
//! * `Core\Request::jsonAs` and `Core\Json::decodeAs`: the body once, plus the
//!   objects built, plus a scratch that grows with the nesting depth. Reading
//!   a body over 64 KiB peaks under twice its size during the buffer's last
//!   growth. A peer can declare a length it never sends, so only a short
//!   declared length is reserved before the bytes arrive (`request`'s
//!   `pull_whole`).
//!
//! A document larger than memory is read and written by `decodeEach` and
//! `encodeEach`, below.
//!
//! # A document read one element at a time
//!
//! `Core\Json::decodeEach` reads with [`reader`] inside a coroutine of its own.
//! The coroutine suspends after each element it builds, and whenever the
//! reader needs the next chunk of the source. A token cut by a chunk end is
//! kept in the reader's frame, which the coroutine keeps alive. [`build`] and
//! `decodeAs`'s checks build each element, and a message names the line and
//! column in the whole document. The rule is
//! `rule:core-classes/json-whole-and-stream`, and `each`'s module doc says what
//! a walk holds.
//!
//! **What it spends:** one coroutine stack per walk in flight, plus one chunk
//! of the source, the reader's scratch buffer and the element being built.

use std::fmt;

use nvs_runtime::budget::ChunkWriter;
use nvs_runtime::{
    ClassDesc, CodecTy, EnumCases, Fault, NvsArray, NvsObj, NvsStr, OwnedValue, Tag, ThrownClass,
    Value,
};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

// ============================================================================
// Registration — this class's rows, and where its symbols live
// ============================================================================

/// `Core\Json`'s registry rows — all six of its members: `encode`, `decode`,
/// `decodeAs` and `isValid` over a whole document, and `decodeEach` and
/// `encodeEach` one element at a time (`rule:core-classes/json-whole-and-stream`).
///
/// `decodeAs` and `decodeEach` are rows whose helper takes arguments its
/// `params` does not declare: `registry::WRITTEN_CLASS_MEMBERS` puts the class
/// its call site wrote in slot 0, and that roster owns why. `Core\Request::jsonAs`
/// is the same decode over a request body and calls [`decode_as`] too.
// rank: 100
pub const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: r"Core\Json",
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "encode",
            names: &["value"],
            params: &[CoreTy::Mixed, CoreTy::Options(ENCODE_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_json_encode",
            doc: Some(&ENCODE_DOC),
        },
        CoreMethod {
            name: "decode",
            names: &["json"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(DECODE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Mixed,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_json_decode",
            doc: Some(&DECODE_DOC),
        },
        CoreMethod {
            name: "decodeAs",
            names: &["json"],
            params: &[
                CoreTy::Text(Qual::Contagious),
                CoreTy::Options(DECODE_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_json_decode_as",
            doc: Some(&DECODE_AS_DOC),
        },
        CoreMethod {
            name: "isValid",
            names: &["json"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Bool,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_json_is_valid",
            doc: Some(&IS_VALID_DOC),
        },
        CoreMethod {
            name: "decodeEach",
            names: &["source", "at"],
            // The source is any `Core\Bytes::Source` or `Core\Bytes::Chunks`,
            // the forward source `Core\Csv::rows` takes too, because a
            // document is the same document wherever its bytes are. The
            // parameter has no qualifier mark, so the bytes arm is `tainted
            // bytes` and a plain `bytes` widens to it, as a plain chunk widens
            // to the chunks arm's `tainted bytes`. When `T` is `mixed`, every string
            // an element holds is tainted whatever the source was. With a
            // shape or a `#[Json\Derive]` class, a `string` property is a
            // plain `string` and a `tainted string` property stays tainted,
            // as `decodeAs` reads them. The pointer selects and is never written into anything, so it is
            // `Neutral`.
            params: &[
                CoreTy::Union(&[
                    CoreTy::Alias(
                        r"Core\Bytes::Source",
                        &CoreTy::Union(&[
                            CoreTy::TaintedBytes,
                            CoreTy::Instance(crate::io::FILE_NAME),
                            CoreTy::Instance(crate::request::PART_NAME),
                            CoreTy::Instance(crate::request::BODY_STREAM_NAME),
                        ]),
                    ),
                    CoreTy::Alias(
                        r"Core\Bytes::Chunks",
                        &CoreTy::Iterated(&CoreTy::TaintedBytes),
                    ),
                ]),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(DECODE_EACH_OPTIONS),
            ],
            defaults: &[Const::Str("")],
            // `Iterable<T>` at the type the call site wrote, exactly as
            // `Core\Db\Queryable::queryEachAs<T>` answers its walk: one generic
            // class, so the element is the receiver's own `T`.
            return_ty: CoreTy::InstanceAt(ELEMENTS_NAME, &[CoreTy::Written("T")]),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_json_decode_each",
            doc: Some(&DECODE_EACH_DOC),
        },
        CoreMethod {
            name: "encodeEach",
            names: &["items"],
            // `encode`'s `mixed`, one item at a time, through
            // `rule:iteration/foreach-subjects`' three shapes.
            params: &[
                CoreTy::Iterated(&CoreTy::Mixed),
                CoreTy::Options(ENCODE_EACH_OPTIONS),
            ],
            defaults: &[],
            // `bytes`, and `tainted bytes` when an item can hold outside text,
            // as `encode`'s `string` is (`registry::CELL_CLASSES`).
            return_ty: CoreTy::InstanceAt(PIECES_NAME, &[CoreTy::Bytes]),
            text: TextOrigin::Derived,
            symbol: "nvs_core_json_encode_each",
            doc: Some(&ENCODE_EACH_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Json`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Converts values to JSON text and back. `encode` writes a value as JSON, `decode` reads \
            JSON into arrays and scalars, and `decodeAs` reads it into a class or a shape. \
            `decodeEach` and `encodeEach` read and write a large document one element at a time. \
            A document that is not valid JSON throws a `ParseError`.",
};

/// `Core\Json\Elements`'s fully-qualified name, written once for the reason
/// `Core\Csv\Rows`'s is.
pub(crate) const ELEMENTS_NAME: &str = r"Core\Json\Elements";

/// The symbols behind [`ELEMENTS`]' `iterate()`, `advance()` and `current()`,
/// reached by name through [`crate::instance`]'s dispatch roster rather than
/// registered as members — `Core\Csv\Rows`' three, for its reason.
pub(crate) const ELEMENTS_ITERATE_SYMBOL: &str = "nvs_core_json_elements_iterate";
/// See [`ELEMENTS_ITERATE_SYMBOL`].
pub(crate) const ELEMENTS_ADVANCE_SYMBOL: &str = "nvs_core_json_elements_advance";
/// See [`ELEMENTS_ITERATE_SYMBOL`].
pub(crate) const ELEMENTS_CURRENT_SYMBOL: &str = "nvs_core_json_elements_current";

/// What `Core\Json::decodeEach` answers with: the walk over one array's
/// elements, generic over the `T` its call site wrote, as `Core\Db\Stream` is.
///
/// It is its own iterator, as `Core\Csv\Rows` is and for the same reason: an
/// element does not exist until the reader has parsed that far, so there is no
/// snapshot a cursor could walk. It has no members, only the iteration trio
/// dispatched by name, which makes it a handle beside `Core\Csv\Rows`.
///
/// Its slots are the key the reader's suspended parse is filed under, `0` once
/// the walk has ended, the element the last `advance()` built — the one
/// element the walk holds, whatever the document's size — and the source.
/// [`each`] owns the walk.
// rank: 101
pub(crate) const ELEMENTS: CoreClass = CoreClass {
    properties: &[],
    name: ELEMENTS_NAME,
    doc: Some(&ELEMENTS_CARD),
    methods: &[],
    instance: &[],
    slots: &["reader", "element", "source"],
    constants: &[],
};

/// `Core\Json\Elements`' class card — `rule:core-api/reference-card`.
const ELEMENTS_CARD: ClassDoc = ClassDoc {
    short: "The elements of a JSON array, read one at a time while a `foreach` loop runs. The \
            whole document is never in memory at once.",
};

/// `Core\Json\Pieces`' fully-qualified name.
pub(crate) const PIECES_NAME: &str = r"Core\Json\Pieces";

/// The symbols behind [`PIECES`]' iteration trio. See
/// [`ELEMENTS_ITERATE_SYMBOL`].
pub(crate) const PIECES_ITERATE_SYMBOL: &str = "nvs_core_json_pieces_iterate";
/// See [`PIECES_ITERATE_SYMBOL`].
pub(crate) const PIECES_ADVANCE_SYMBOL: &str = "nvs_core_json_pieces_advance";
/// See [`PIECES_ITERATE_SYMBOL`].
pub(crate) const PIECES_CURRENT_SYMBOL: &str = "nvs_core_json_pieces_current";

/// What `Core\Json::encodeEach` answers with: the document's text in pieces,
/// each written when the walk asks for it, so the items it pulls are pulled one
/// at a time. A handle with only the iteration trio, as [`ELEMENTS`] is.
///
/// Its slots are the key the writer's state is filed under, `0` once the last
/// piece has been given, the piece the last `advance()` wrote (at most 64 KiB),
/// and the cursor over the items. [`pieces`] owns the walk.
// rank: 102
pub(crate) const PIECES: CoreClass = CoreClass {
    properties: &[],
    name: PIECES_NAME,
    doc: Some(&PIECES_CARD),
    methods: &[],
    instance: &[],
    slots: &["writer", "piece", "items"],
    constants: &[],
};

/// `Core\Json\Pieces`' class card — `rule:core-api/reference-card`.
const PIECES_CARD: ClassDoc = ClassDoc {
    short: "The text of a JSON document in pieces of `bytes`, written one at a time while a \
            `foreach` loop runs. The whole document is never in memory at once. The text is \
            escaped as `Core\\Json::encode` escapes it, so it is safe inside an HTML page. The \
            pieces are `tainted bytes` when an item can contain tainted text.",
};

/// `Core\Json::decodeEach`'s reference card — `rule:core-api/reference-card`.
const DECODE_EACH_DOC: MethodDoc = MethodDoc {
    short: "Reads the elements of a JSON array one at a time, in a `foreach` loop. Each element \
            must match `T`, with the same checks that `decodeAs` makes. Only one element is in memory at a time, so \
            a document larger than memory works. You can loop over the result only once.",
    params: &[
        ParamDoc {
            name: "source",
            desc: "The JSON to read. It is `bytes`, an open `Core\\IO\\File`, an uploaded \
                   `Core\\Request\\Part`, `Core\\Request::bodyStream()`, or a list or loop of \
                   `bytes` pieces. A file is read from its first byte.",
            shape: &[],
        },
        ParamDoc {
            name: "at",
            desc: "The path to the array to read, written as a JSON Pointer. A JSON Pointer \
                   names a field with a `/` before each key, so `/items` is the field `items` of \
                   the top-level object. The default is `''`, which is the whole document.",
            shape: &[],
        },
        ParamDoc {
            name: "lines",
            desc: "When `true`, the source is JSON Lines. JSON Lines is a text format with one \
                   JSON value on each line, and no brackets or commas between them. Then `at` \
                   must be `''`. The default is `false`.",
            shape: &[],
        },
        ParamDoc {
            name: "maximumDepth",
            desc: "The deepest nesting allowed in the document. The default is `512`, and the \
                   largest value is `1024`.",
            shape: &[],
        },
    ],
    ret: "The elements, one at a time. Each element is a new `T`. When `T` is `mixed`, each \
          element is read as `decode` reads a document, and each string in it is `tainted`. \
          Nothing is read until the loop starts.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "The JSON is not valid, nests deeper than `maximumDepth`, or an element does not \
                   match `T`. It is also thrown when `at` does not name an array. The error is \
                   thrown only when the loop reaches the problem. So the loop body has already \
                   run for every element before the problem. The message gives the byte offset \
                   of the problem.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`at` is not a valid JSON Pointer, or `maximumDepth` is `0` or above `1024`. It \
                   is also thrown when `lines` is `true` and `at` is not `''`. It is \
                   thrown too when the code that produces `$source` reads the elements of this \
                   same call.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The file is closed, or reading from the source fails.",
        },
    ],
};

/// `Core\Json::encodeEach`'s reference card — `rule:core-api/reference-card`.
const ENCODE_EACH_DOC: MethodDoc = MethodDoc {
    short: "Returns the JSON text of a list in pieces, which you read in a `foreach` loop. It takes \
            the next item from `$items` only when it needs it. It encodes each item as `encode` \
            does, with the same `\\u` escapes, so the text is safe inside an HTML page. You can \
            write the pieces to a file with `Core\\IO::writeStream`, or send them with \
            `Core\\Response::startStream`. A response stream does not accept `tainted` pieces.",
    params: &[
        ParamDoc {
            name: "items",
            desc: "The values to write. It can be an array or an iterable, such as a database \
                   stream.",
            shape: &[],
        },
        ParamDoc {
            name: "lines",
            desc: "When `true`, it writes JSON Lines: one value on each line, with no brackets and \
                   no commas. The default is `false`.",
            shape: &[],
        },
    ],
    ret: "The JSON text as `bytes`, in pieces of at most 64 KiB. The pieces form one JSON array, or \
          JSON Lines when `lines` is `true`. Nothing is encoded until the loop starts. If an item \
          can contain tainted text (text from outside the program), the pieces are \
          `tainted bytes`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "An item contains something that JSON cannot represent, as for `encode`. The error \
               is thrown when the loop reaches that item. Your loop may already have received \
               some pieces. The text of earlier items that the loop has not received yet is \
               lost. The error is also thrown when the code that produces `$items`, or the \
               `toJson` method of an item, reads the pieces of this same call.",
    }],
};

/// `Core\Json::encode`'s `{ pretty?: bool, escapeUnicode?: bool }` — the two
/// options that survive `json_encode`'s fifteen `JSON_*` flags.
///
/// Both default to `false`, which is `json_encode`'s own no-flags behaviour:
/// the compact document, and UTF-8 written through. The other thirteen flags
/// are gone rather than moved here — `rule:core-api/shape-rules` R20 leaves no room for a second
/// spelling of an escaping rule that is already the crate's.
/// `Core\Json::encode`'s reference card (`rule:core-api/reference-card`): each option is its own
/// [`ParamDoc`] under the option's name, which is how [`MethodDoc::params`]
/// says a bag is documented. What is stated here is what
/// [`nvs_core_json_encode`] and [`Encodable`] do, and nothing beyond them.
const ENCODE_DOC: MethodDoc = MethodDoc {
    short: "Converts `$value` to JSON text. It can be a scalar, an array, an anonymous object \
            or an instance of a class with `#[Core\\Json\\Derive]` or with its own method \
            `toJson(): mixed`. The text is on one line unless \
            `pretty` is set. In every string, `<`, `>`, `&`, `'`, U+2028 and U+2029 are written as `\\u` escapes, \
            so the text is safe inside an HTML page.",
    params: &[
        ParamDoc {
            name: "value",
            desc: "The value to encode: `null`, `bool`, `int`, `uint`, `float`, `decimal`, \
                   `string`, an array, an anonymous object such as `{ name: \"Kim\" }`, or an \
                   instance of a class with `#[Core\\Json\\Derive]`. A class with its own method \
                   `toJson(): mixed` needs no attribute. The value that the method returns is written in place of the \
                   object. A `Core\\Time\\Date`, `TimeOfDay`, `DateTime`, \
                   `Instant`, `Duration`, `Zone` or `Core\\Uuid` is written as a JSON string. A \
                   date or a time is its ISO text, a `Zone` is its name, such as \
                   `\"Europe/Vienna\"`, and a `Duration` is text such as `\"1h30m\"`.",
            shape: &[],
        },
        ParamDoc {
            name: "pretty",
            desc: "Writes the output across several lines, with indentation. By default, the \
                   output is on one line.",
            shape: &[],
        },
        ParamDoc {
            name: "escapeUnicode",
            desc: "Writes every non-ASCII character as a `\\uXXXX` escape. By default, UTF-8 text \
                   is written as it is.",
            shape: &[],
        },
    ],
    ret: "The JSON text. It is a `tainted string` when `$value` can contain text from outside \
          the program. Tainted text is text that you must check before you use it. A `tainted` \
          string, or a `mixed` or `object` value, anywhere inside `$value` makes the result \
          tainted.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`$value` contains something that JSON cannot represent. This is a `NaN` or \
               infinite `float`, a value of a type with no JSON form, or more than 1024 levels \
               of nesting. It is also an instance of a class that has neither `#[Core\\Json\\Derive]` \
               nor its own `toJson` method.",
    }],
};

/// `Core\Json::decode`'s reference card — `rule:core-api/reference-card`.
const DECODE_DOC: MethodDoc = MethodDoc {
    short: "Parses the JSON text `$json` into a value. A JSON object becomes an array with \
            string keys, and a JSON array becomes a list. A JSON number becomes an `int` or a \
            `float`, and JSON text becomes a `string`. `true`, `false` and `null` stay the \
            same. Text that is not valid JSON throws an error.",
    params: &[
        ParamDoc {
            name: "json",
            desc: "The JSON text to parse.",
            shape: &[],
        },
        ParamDoc {
            name: "maximumDepth",
            desc: "The deepest nesting allowed. Each array or object adds one level. A document \
                   such as `5` has depth 1, and `[1]` has depth 2. The default is `512`, and the \
                   largest value is `1024`.",
            shape: &[],
        },
    ],
    ret: "The decoded value: `null`, `bool`, `int`, `float`, `string`, or an array. A JSON object \
          is always an array with string keys, never an object.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "`$json` is not a valid JSON document, or nests deeper than `maximumDepth`. It \
                   is also thrown when an object has the same key twice, or a whole number is \
                   too large for `int`. The error's `issues` list has one entry. The entry's \
                   `path` is the empty string, because the problem is not in one field.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`maximumDepth` is `0` or above `1024`.",
        },
    ],
};

/// `Core\Json::decodeAs`'s reference card — `rule:core-api/reference-card`.
const DECODE_AS_DOC: MethodDoc = MethodDoc {
    short: "Parses the JSON text `$json` into the type `T` that you write in the call. `T` is a \
            class with the `#[Core\\Json\\Derive]` attribute, or an object type such as \
            `{ name: string }`. Each property reads the JSON field with the same name. The \
            constructor of a class runs only when every field has the right type. To read a JSON \
            array of objects, write a type such as `array<User>`. A property of type \
            `Core\\Time\\Date`, `TimeOfDay`, `DateTime`, `Instant`, `Duration`, `Zone` or \
            `Core\\Uuid` reads a JSON string, such as `\"2026-05-14\"` for a `Date`.",
    params: &[
        ParamDoc {
            name: "json",
            desc: "The JSON text to parse. Its top level must be an object. For a type such as \
                   `array<User>`, its top level must be an array.",
            shape: &[],
        },
        ParamDoc {
            name: "maximumDepth",
            desc: "The deepest nesting allowed. Each array or object adds one level. A document \
                   such as `5` has depth 1, and `[1]` has depth 2. The default is `512`, and the \
                   largest value is `1024`.",
            shape: &[],
        },
    ],
    ret: "A new `T` created from the fields of the document. For `array<User>`, it is a list with \
          one new `User` for each element, in the order of the document.",
    errors: &[
        ErrorDoc {
            error: "ParseError",
            desc: "`$json` is not valid JSON, nests deeper than `maximumDepth`, or does not match \
                   `T`. It does not match when a field is missing or has the wrong type. It also \
                   does not match when the top level is not an object, or not an array for \
                   `array<User>`. A key written twice and a whole number too large for `int` throw \
                   this error too. The error has an `issues` list with one entry for each wrong \
                   field. Each entry has a `path`, such as `items.2.price`, and a `message`. \
                   That `path` names the `price` of element 2 of the list `items`. The `message` \
                   of an entry is a `tainted string`, because it can contain text from outside the \
                   program. For `array<User>`, reading stops at \
                   the first bad element, and the entries are the wrong fields of that element. \
                   The list has at most 64 entries. When more fields are wrong, the last entry \
                   says that the list was cut, and its `path` is the empty string.",
        },
        ErrorDoc {
            error: "LogicError",
            desc: "`maximumDepth` is `0` or above `1024`. It is also the error for a class `T` that \
                   has neither `#[Core\\Json\\Derive]` nor its own `fromJson` method. The compiler \
                   finds that mistake before the program runs.",
        },
        ErrorDoc {
            error: "RecursionError",
            desc: "The call stack has no more room when a constructor is called. This happens \
                   when a constructor calls itself many times, or when `decodeAs` is called from \
                   deep recursion. A deeply nested document within `maximumDepth` does not throw this \
                   error.",
        },
    ],
};

/// `Core\Json::isValid`'s reference card — `rule:core-api/reference-card`.
const IS_VALID_DOC: MethodDoc = MethodDoc {
    short: "Checks whether `$json` is a valid JSON document at the default depth of `512`. It \
            reads the text and builds no values, so it is faster than `decode` and uses less \
            memory.",
    params: &[ParamDoc {
        name: "json",
        desc: "The JSON text to check.",
        shape: &[],
    }],
    ret: "`true` when `$json` is a valid JSON document. `false` for text that is not valid \
          JSON, nesting deeper than `512`, or a whole number too large or too small for \
          `int`. An object with the same key twice gives `false` too. A valid document returns \
          `true` even when `decode` would run out of memory for it.",
    errors: &[],
};

const ENCODE_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "pretty",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    CoreOption {
        name: "escapeUnicode",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// `Core\Json::decode`'s `{ maximumDepth?: uint }` — see [`DEFAULT_MAX_DEPTH`].
///
/// `pub(crate)` because `Core\Request::json` reads a document out of a request
/// body and carries the same bag: one default for the depth of a JSON document,
/// wherever the octets came from.
pub(crate) const DECODE_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "maximumDepth",
    ty: CoreTy::Uint,
    default: Const::Uint(DEFAULT_MAX_DEPTH),
}];

/// `Core\Json::decodeEach`'s `{ lines?: bool, maximumDepth?: uint }`: JSON Lines
/// instead of one document, and `decode`'s own depth bound.
const DECODE_EACH_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "lines",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
    CoreOption {
        name: "maximumDepth",
        ty: CoreTy::Uint,
        default: Const::Uint(DEFAULT_MAX_DEPTH),
    },
];

/// `Core\Json::encodeEach`'s `{ lines?: bool }`: JSON Lines instead of one
/// array.
const ENCODE_EACH_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "lines",
    ty: CoreTy::Bool,
    default: Const::Bool(false),
}];

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_json_encode" => nvs_core_json_encode::ENTRY,
        "nvs_core_json_decode" => nvs_core_json_decode::ENTRY,
        "nvs_core_json_decode_as" => nvs_core_json_decode_as::ENTRY,
        "nvs_core_json_is_valid" => nvs_core_json_is_valid::ENTRY,
        "nvs_core_json_decode_each" => each::nvs_core_json_decode_each::ENTRY,
        "nvs_core_json_encode_each" => pieces::nvs_core_json_encode_each::ENTRY,
        // The two walks' trios, which no registry row names: they are reached
        // by name through the dispatch roster, which resolves them here.
        ELEMENTS_ITERATE_SYMBOL => each::nvs_core_json_elements_iterate::ENTRY,
        ELEMENTS_ADVANCE_SYMBOL => each::nvs_core_json_elements_advance::ENTRY,
        ELEMENTS_CURRENT_SYMBOL => each::nvs_core_json_elements_current::ENTRY,
        PIECES_ITERATE_SYMBOL => pieces::nvs_core_json_pieces_iterate::ENTRY,
        PIECES_ADVANCE_SYMBOL => pieces::nvs_core_json_pieces_advance::ENTRY,
        PIECES_CURRENT_SYMBOL => pieces::nvs_core_json_pieces_current::ENTRY,
        _ => return None,
    }))
}

// ============================================================================
// Depth
// ============================================================================

/// The default `maximumDepth`, which is also PHP's `$depth` default.
///
/// Counted PHP's way: a scalar document is depth 1, so `[1]` is depth 2 and a
/// `maximumDepth` of 1 rejects it. That is the same arithmetic a program migrating
/// from `json_decode` already has in its head.
pub const DEFAULT_MAX_DEPTH: u64 = 512;

/// The largest `maximumDepth` a call may ask for.
///
/// The parse recurses — one Rust frame per JSON nesting level — so `maximumDepth`
/// is a bound on *stack*, and a `uint` option is user input, so the bound is a
/// security one. A request past this
/// throws rather than being silently clamped, because a clamp would make a
/// document's acceptance depend on a number the call site never sees.
///
/// Twice [`DEFAULT_MAX_DEPTH`], which is the deepest anything real nests by
/// four orders of magnitude. [`read`] parses a deep document on the thread's
/// spare stack, and `a_document_at_the_ceiling_decodes_whatever_stack_the_caller_has`
/// is the test that checks this many levels fit on it.
pub const DEPTH_CEILING: u64 = 1024;

/// The default is a depth a call may actually ask for, and both fit the `u32`
/// the counters are — checked here rather than in a test, because a `const`
/// assertion cannot be forgotten to run.
const _: () = assert!(DEFAULT_MAX_DEPTH < DEPTH_CEILING);
const _: () = assert!(DEPTH_CEILING < u32::MAX as u64);

/// The `maximumDepth` option, checked, for the member `who` names.
///
/// The member is a parameter because [`DECODE_OPTIONS`] is carried by every
/// reader of a JSON document, including `Core\Request::json`, and a refusal
/// that named this class regardless would send a program looking at a call it
/// did not write.
pub(crate) fn max_depth(value: &Value, who: &str) -> Result<u32, Fault> {
    // Unreachable from source: `maximumDepth` is a `CoreTy::Uint` option in
    // `DECODE_OPTIONS` below, so `{ maximumDepth: $m }` over a `mixed` is `E0401:
    // expected uint, found mixed` at the checker and the bag a call that
    // omits it passes carries the `Const::Uint` default. The `1..=1024`
    // refusal underneath is the reachable half, and it throws.
    let asked = value.as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{who} expected {:?} for the `maximumDepth` option, got tag {}",
            Tag::Uint,
            value.tag_byte()
        ))
    })?;
    if asked == 0 || asked > DEPTH_CEILING {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!("{who}(): a `maximumDepth` of {asked} is outside 1..={DEPTH_CEILING}"),
        ));
    }
    // The `1..=DEPTH_CEILING` refusal above is the boundary and it throws; this
    // is its post-condition and is unreachable from source, since a value that
    // got past it is at most 1024 and every `u64` that small is a `u32`.
    u32::try_from(asked).map_err(|_| {
        Fault::fatal(format!(
            "{who}(): a checked `maximumDepth` always fits a `u32`"
        ))
    })
}

// ============================================================================
// Encoding
// ============================================================================

/// The encoding half of `Core\Json\Codec` — `toJson(): mixed`.
/// `nvs_types::derive` owns the spelling as the half a `#[Json\Derive]`
/// generates where the class does not write it, and `E0757` refuses an
/// attribute on a class that wrote both. [`DECODE`] is its twin, and the two
/// doors are read the same way: off the flattened method table, so a class
/// inheriting the member is encoded through it.
const ENCODE: &str = "toJson";

/// The walk's door back into compiled code, and the way a [`Fault`] raised
/// behind it gets out.
///
/// Two things the walk cannot hold for itself. The context is a **pointer**
/// because one [`Reentry`] is shared by every level of a descent and by a
/// hand-written [`ENCODE`] running inside it, so there is no `&mut` to thread
/// down; it is re-derived for exactly the length of one call and never held
/// across a nested walk, which is the same shape every helper's own ABI
/// boundary gives a `Ctx`. The fault is behind a cell because a
/// [`Refused`] is a string and a thrown class is not: the walk stops
/// with an ordinary one and the [`Fault`] — a [`Fault::Pending`] whose
/// exception object is already recorded on the context — is picked up by
/// [`rendered`] on the way out.
#[derive(Debug)]
pub(crate) struct Reentry {
    /// The context the member that is encoding holds.
    ///
    /// A reference is built from it for the length of one call into compiled
    /// code and no longer, which is what makes a
    /// [`Core\Json::encode`](nvs_core_json_encode) reached from inside a
    /// `toJson` an ordinary nested walk rather than an alias: this walk is not
    /// holding a reference of its own while that one runs.
    ctx: *mut nvs_runtime::Ctx,
    /// What a hand-written [`ENCODE`] raised, where that is what stopped the
    /// walk, and `None` where the refusal was this encoder's own.
    raised: std::cell::RefCell<Option<Fault>>,
    /// The request's deadline, polled once per value the walk writes.
    /// [`Deadline`] owns how often it is read and what that costs.
    deadline: Deadline,
    /// The message of the `LogicError` a class value stops the walk with, and
    /// `None` where a class value is written as its name. A store sets it
    /// ([`stored`]), because a class value it read back would be a string.
    class_refused: Option<String>,
}

impl Reentry {
    /// The door, opened on the context of the member that is encoding.
    fn new(ctx: &mut nvs_runtime::Ctx) -> Self {
        Self {
            deadline: deadline_of(ctx),
            ctx: std::ptr::from_mut(ctx),
            raised: std::cell::RefCell::new(None),
            class_refused: None,
        }
    }

    /// Records the `LogicError` of a class value a store's walk reached, and
    /// answers the [`Refused`] that stops the walk. `message` is
    /// [`Self::class_refused`], and the refusal carries it too, so a caller
    /// that never asks [`Self::raised`] renders the same text.
    fn stopped_by_class(&self, message: &str) -> Refused {
        *self.raised.borrow_mut() = Some(Fault::thrown_as(ThrownClass::Logic, message.to_owned()));
        refuse(message.to_owned())
    }

    /// Counts one value the walk writes, and returns whether the request's
    /// deadline has passed.
    fn deadline_passed(&self) -> bool {
        self.deadline.stopped()
    }

    /// Records `fault` and answers the [`Refused`] that stops the walk.
    ///
    /// The message is what a caller that never asks [`Self::raised`] would
    /// render, so it names the member rather than describing the machinery;
    /// every caller in this crate asks, and gets the class the member threw.
    fn stopped_by(&self, fault: Fault, class: &str) -> Refused {
        *self.raised.borrow_mut() = Some(fault);
        refuse(format!("`{class}::{ENCODE}()` did not answer a document"))
    }

    /// Records the `RevokedObjectError` of a revoked object the walk reached,
    /// and answers the [`Refused`] that stops the walk
    /// (`rule:classes/revocable-objects`).
    fn stopped_by_revoked(&self, fault: Fault) -> Refused {
        *self.raised.borrow_mut() = Some(fault);
        refuse("a revoked object cannot be encoded")
    }

    /// The fault a member raised, taken, and `None` where the walk stopped on
    /// something this encoder itself refused.
    fn raised(&self) -> Option<Fault> {
        self.raised.take()
    }
}

/// One whole document being written as JSON: the value at its root, and the
/// door back into compiled code every level under it shares.
///
/// `Copy`, and holding the [`Value`] by value rather than by reference: a
/// `Value` is sixteen bytes the caller owns for the length of the call, and
/// every array this walks into is reached through a *borrowed* handle
/// ([`crate::arr::borrowed`]) that takes no reference of its own. Where the
/// walk has got to lives on [`Stack`] rather than here.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Encodable<'a> {
    value: Value,
    /// The door a class that wrote [`ENCODE`] is encoded through. Borrowed
    /// rather than held, so every level of one walk shares the one context and
    /// the one place a raised fault lands.
    walk: &'a Reentry,
}

/// One container the walk is inside, and where it has got to in it.
///
/// The stack of these **is** the descent: a document's nesting is a `Vec` on
/// the heap rather than a chain of native frames, so what bounds an encode is
/// [`DEPTH_CEILING`] and not whatever stack the thread happens to have been
/// given. It is also the ancestor chain
/// `rule:classes/an-encoder-ends-a-cycle-by-identity` decides a cycle against,
/// and the path a message names a value with.
#[derive(Debug)]
struct Frame {
    /// The allocation's address, which is a live value's identity. An object
    /// and an array are distinct allocations, so one `usize` answers for both.
    id: usize,
    /// The container, and the handle every step of this frame is re-borrowed
    /// from, so the frame holds no borrow of its own and the `Vec` stays plain
    /// data.
    value: Value,
    /// Whether this frame owns a reference to [`Self::value`], which
    /// [`Stack::hold`] takes before a hand-written member runs and
    /// [`Frame::release`] gives back. The held frames are always the outermost
    /// ones, because `hold` takes every open frame.
    held: bool,
    /// Where the walk has got to inside it.
    at: Cursor,
    /// Whether an entry has been written already, which is the `first` every
    /// [`Sink`] separator asks for.
    wrote: bool,
}

/// A frame at its widest, which is the half of [`Stack`]'s per-request cost
/// the code enforces — this module's § *The walk carries its own stack* states
/// the product.
const _: () = assert!(std::mem::size_of::<Frame>() <= 64);

/// Where a [`Frame`] has got to: the entry it is in, and the one to look at
/// next.
///
/// The entry it is in is held as a *position* rather than as a key, because
/// the key is the array's or the descriptor's own and re-reading it costs
/// nothing until a message asks for a path, which almost no encode does.
#[derive(Debug)]
enum Cursor {
    /// An array's entries: the slot to look at next, the slot the walk is in,
    /// and whether this array's keys made it a JSON array rather than a JSON
    /// object.
    Entries { next: usize, at: usize, list: bool },
    /// An `rule:types/anonymous-object` shape's slots, written under each field's
    /// own name.
    Shape { next: usize, at: usize },
    /// A declared class's derived codec fields, by position in
    /// [`ClassDesc::codec`].
    Fields { next: usize, at: usize },
    /// What a hand-written [`ENCODE`] answered, written where the object was:
    /// one value, no punctuation of its own, and no path segment either.
    Returned { produced: Value, written: bool },
}

/// How a document is laid out, and which characters its strings escape.
///
/// [`Profile::COMPACT`] is every writer's but `Core\Json::encode`'s, which
/// reads its two options into this.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Profile {
    /// Two spaces per level and a newline before each entry, with `": "`
    /// after a key: the `pretty` option.
    pretty: bool,
    /// Every non-ASCII character written as its `\uXXXX` escape, a
    /// surrogate pair past U+FFFF: the `escapeUnicode` option.
    ascii: bool,
}

impl Profile {
    /// No whitespace, and every character outside the escape table as itself.
    pub(crate) const COMPACT: Self = Self {
        pretty: false,
        ascii: false,
    };
}

/// The document being written: every byte of it, in one pass.
///
/// The structure is the walk's: each call below is one brace, separator, key
/// or scalar, made in the order the [`Stack`] reaches it. The `pretty`
/// profile's layout is the indent and one flag, `has_value`, carried between
/// calls. That flag is set by the last entry written at any level and cleared
/// by each container opened, so an empty container closes on its own line
/// exactly when a nested one wrote last. Every byte matches what `serde_json`
/// writes for the same value, and the differential tests hold that.
///
/// The buffer is a [`ChunkWriter`], so the bytes already written never move,
/// and each new chunk asks the request's memory ceiling first. After a refusal
/// it writes nothing, and [`Encodable::written`] ends the walk at its next
/// value.
struct Sink {
    out: ChunkWriter,
    profile: Profile,
    /// The `pretty` profile's level, which is the number of open containers.
    indent: usize,
    /// Whether the `pretty` profile closes the next container on a line of
    /// its own.
    has_value: bool,
}

/// The `pretty` profile's indent for one level.
const INDENT: &[u8] = b"  ";

impl Sink {
    /// An empty document under `profile`.
    fn new(profile: Profile) -> Self {
        Self {
            out: ChunkWriter::new(),
            profile,
            indent: 0,
            has_value: false,
        }
    }

    fn null(&mut self) {
        self.out.put(b"null");
    }

    fn boolean(&mut self, value: bool) {
        self.out.put(if value { b"true" } else { b"false" });
    }

    fn int(&mut self, value: i64) {
        if value < 0 {
            self.out.put(b"-");
        }
        self.uint(value.unsigned_abs());
    }

    /// `value` in decimal, written from a buffer on the stack.
    fn uint(&mut self, mut value: u64) {
        let mut digits = [0_u8; 20];
        let mut at = digits.len();
        loop {
            at -= 1;
            // `value % 10` is below ten, so it fits a byte.
            digits[at] = b'0' + u8::try_from(value % 10).unwrap_or(0);
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.out.put(digits.get(at..).unwrap_or_default());
    }

    /// A finite `f64` in its shortest form that reads back as the same
    /// number, which is `zmij`'s, as `serde_json` writes it.
    fn float(&mut self, value: f64) {
        let mut buffer = zmij::Buffer::new();
        self.out.put(buffer.format_finite(value).as_bytes());
    }

    /// `text` in quotes, with [`ESCAPE`]'s escapes.
    fn string(&mut self, text: &str) {
        self.out.put(b"\"");
        escaped(&mut self.out, text, self.profile.ascii);
        self.out.put(b"\"");
    }

    fn open_array(&mut self) {
        self.open(b"[");
    }

    fn close_array(&mut self) {
        self.close(b"]");
    }

    fn open_object(&mut self) {
        self.open(b"{");
    }

    fn close_object(&mut self) {
        self.close(b"}");
    }

    fn open(&mut self, bracket: &[u8]) {
        self.indent += 1;
        self.has_value = false;
        self.out.put(bracket);
    }

    fn close(&mut self, bracket: &[u8]) {
        self.indent = self.indent.saturating_sub(1);
        if self.profile.pretty && self.has_value {
            self.out.put(b"\n");
            self.indented();
        }
        self.out.put(bracket);
    }

    /// The separator before an array's element or an object's key.
    fn open_element(&mut self, first: bool) {
        if self.profile.pretty {
            self.out.put(if first { b"\n" } else { b",\n" });
            self.indented();
        } else if !first {
            self.out.put(b",");
        }
    }

    fn indented(&mut self) {
        for _ in 0..self.indent {
            self.out.put(INDENT);
        }
    }

    fn close_element(&mut self) {
        self.has_value = true;
    }

    /// The separator, the key and the colon that reach one entry's value.
    fn key(&mut self, first: bool, name: &str) {
        self.open_element(first);
        self.string(name);
        self.out.put(if self.profile.pretty { b": " } else { b":" });
    }

    fn close_entry(&mut self) {
        self.has_value = true;
    }
}

/// Why the encoder stopped, as the message a caller words its own refusal
/// around.
#[derive(Debug)]
pub(crate) struct Refused(String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A byte [`ESCAPE`] writes as its own `\u00XX`: a control character, and
/// the four ASCII characters of `rule:security/json-text-is-safe-inside-html`.
const UU: u8 = b'u';
/// The first byte of U+2028 and U+2029, which the same rule escapes. Other
/// characters share it, so the next two bytes decide.
const SEP: u8 = 1;
/// The first byte of any other non-ASCII character, escaped under
/// `escapeUnicode` alone.
const NON: u8 = 2;

/// The one escape table of every string and key the encoder writes.
///
/// `0` writes the byte as itself. A letter is the escape's second byte, after
/// the backslash: JSON's own `\b`, `\t`, `\n`, `\f`, `\r`, `\"` and `\\`.
/// [`UU`], [`SEP`] and [`NON`] are the three longer escapes. A continuation
/// byte of a non-ASCII character is `0`: the scan steps over it, or past it
/// with the whole character under `escapeUnicode`.
static ESCAPE: [u8; 256] = {
    let mut table = [0_u8; 256];
    let mut byte = 0;
    while byte < 0x20 {
        table[byte] = UU;
        byte += 1;
    }
    table[0x08] = b'b';
    table[0x09] = b't';
    table[0x0A] = b'n';
    table[0x0C] = b'f';
    table[0x0D] = b'r';
    table[b'"' as usize] = b'"';
    table[b'\\' as usize] = b'\\';
    table[b'<' as usize] = UU;
    table[b'>' as usize] = UU;
    table[b'&' as usize] = UU;
    table[b'\'' as usize] = UU;
    let mut lead = 0xC0;
    while lead < 0x100 {
        table[lead] = NON;
        lead += 1;
    }
    table[0xE2] = SEP;
    table
};

#[cfg(test)]
thread_local! {
    /// The string bytes [`escaped`] has read on this thread, for the test
    /// that holds each string to one scan.
    static SCANNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The contents of one JSON string: `text` with [`ESCAPE`]'s escapes, and with
/// every non-ASCII character escaped too where `ascii` is set.
///
/// One read of `text`. A run of bytes that needs no escape is copied in one
/// write. **What it spends:** six bytes per escaped character, twelve for a
/// surrogate pair, and nothing for a string without one.
fn escaped(out: &mut ChunkWriter, text: &str, ascii: bool) {
    #[cfg(test)]
    SCANNED.with(|scanned| scanned.set(scanned.get() + text.len()));
    let bytes = text.as_bytes();
    let mut written = 0;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let class = ESCAPE[usize::from(byte)];
        if class == 0 {
            at += 1;
            continue;
        }
        let width = match class {
            SEP | NON if ascii => {
                let Some(ch) = text.get(at..).and_then(|rest| rest.chars().next()) else {
                    break;
                };
                out.put(bytes.get(written..at).unwrap_or_default());
                let mut units = [0_u16; 2];
                for unit in ch.encode_utf16(&mut units) {
                    unit_escape(out, *unit);
                }
                ch.len_utf8()
            }
            SEP => match bytes.get(at + 1..at + 3) {
                Some([0x80, low @ (0xA8 | 0xA9)]) => {
                    out.put(bytes.get(written..at).unwrap_or_default());
                    unit_escape(out, 0x2000 | u16::from(*low - 0x80));
                    3
                }
                _ => {
                    at += 1;
                    continue;
                }
            },
            NON => {
                at += 1;
                continue;
            }
            UU => {
                out.put(bytes.get(written..at).unwrap_or_default());
                unit_escape(out, u16::from(byte));
                1
            }
            short => {
                out.put(bytes.get(written..at).unwrap_or_default());
                out.put(&[b'\\', short]);
                1
            }
        };
        at += width;
        written = at;
    }
    out.put(bytes.get(written..).unwrap_or_default());
}

/// One UTF-16 code unit as `\u` and four lowercase hex digits.
fn unit_escape(out: &mut ChunkWriter, unit: u16) {
    let [high, low] = unit.to_be_bytes().map(crate::encoding::hex_pair);
    out.put(&[b'\\', b'u', high[0], high[1], low[0], low[1]]);
}

/// The walk's own stack, on the heap.
///
/// Empty at the document and never longer than [`DEPTH_CEILING_FRAMES`],
/// because the arms refuse to descend past that — so the walk's native cost is
/// one frame whatever the document does, and the ceiling is a bound the encoder
/// keeps rather than a number the thread's stack decides first.
#[derive(Debug)]
struct Stack {
    frames: Vec<Frame>,
}

impl Drop for Stack {
    /// Every reference the open frames own, released.
    ///
    /// The ordinary path releases as it pops ([`Stack::close`]); this is the
    /// refusal path, where the walk stops with frames still open. A popped
    /// frame is gone from the `Vec`, so nothing is released twice.
    fn drop(&mut self) {
        while let Some(frame) = self.frames.pop() {
            frame.release();
        }
    }
}

impl<'a> Encodable<'a> {
    /// A whole document — the value at the top level, which is where
    /// [`DEFAULT_MAX_DEPTH`] counts from.
    ///
    /// A constructor rather than public fields because a document is the only
    /// thing this may be: a caller outside this module has no business starting
    /// a walk part-way down. Every member that writes a program's value as JSON
    /// reaches this through [`written`], [`document`] or [`written_chunks`].
    /// One encoder, so a `float` or a nested array cannot be written two ways
    /// depending on which member wrote it.
    pub(crate) fn document(walk: &'a Reentry, value: Value) -> Self {
        Self { value, walk }
    }

    /// The whole document, written under `profile`.
    ///
    /// A loop over [`Stack`] rather than a recursion: one value is written per
    /// turn, and a container pushes a frame the next turn steps into, so the
    /// only thing a document's nesting spends is that `Vec`. Each [`Sink`]
    /// call is made in document order — separator, key, colon, value, end —
    /// because the `pretty` profile carries its indentation between them.
    ///
    /// # Errors
    ///
    /// The refusal that stopped the walk. Where a hand-written [`ENCODE`] is
    /// what refused, its [`Fault`] is on [`Reentry`] for [`rendered`] to
    /// prefer, and this is the message nobody reads.
    ///
    /// A document the request's memory ceiling refused is empty. The breach is
    /// already recorded, and the request's next poll stops it.
    ///
    /// The bytes are UTF-8: the punctuation is ASCII, and [`escaped`] cuts a
    /// string only at an ASCII byte or at the edge of a whole character. They
    /// are the writer's own chunks, so the caller copies them once, into
    /// whatever it hands on.
    fn written(self, profile: Profile) -> Result<ChunkWriter, Refused> {
        let mut sink = Sink::new(profile);
        let mut stack = Stack { frames: Vec::new() };
        let mut next = Some(self.value);
        loop {
            // A refusal stops the work and not only the writes, so a graph
            // that shares one array many times costs no more visits.
            if sink.out.stopped().is_some() {
                return Ok(ChunkWriter::new());
            }
            if let Some(value) = next.take() {
                // A walk the deadline stopped writes nothing more. The caller
                // reports the deadline's FATAL in place of this error.
                if self.walk.deadline_passed() {
                    return Err(refuse(DEADLINE_PASSED));
                }
                if !stack.value(self.walk, value, &mut sink)? {
                    stack.finished(&mut sink);
                }
            } else if stack.frames.is_empty() {
                break;
            } else if let Some(value) = stack.advance(&mut sink)? {
                next = Some(value);
            } else {
                stack.close(&mut sink);
                stack.finished(&mut sink);
            }
        }
        Ok(sink.out)
    }
}

/// [`DEPTH_CEILING`] as the length [`Stack`] is capped at: the document is
/// level 1, so the deepest container allowed to descend leaves one frame short
/// of the ceiling.
#[expect(
    clippy::cast_possible_truncation,
    reason = "DEPTH_CEILING is a small constant; `a_document_at_the_ceiling_decodes` \
              pins its value"
)]
const DEPTH_CEILING_FRAMES: usize = DEPTH_CEILING as usize - 1;

/// One refusal, as the error every door into this encoder answers with.
///
/// A caller words its own message around it ([`document`]).
fn refuse(why: impl fmt::Display) -> Refused {
    Refused(why.to_string())
}

/// A live object's handle and the descriptor its class compiled in, and `None`
/// where `value` is not an object.
///
/// Both are borrows nothing here drops: the handle takes no reference of its
/// own. The unit's class table owns a class's descriptor, and the context keeps
/// that table. A `Core` class's descriptor is the process's. The descriptor is
/// `'static` in the type alone, so a caller reads it only during its walk.
fn described(value: Value) -> Option<(std::mem::ManuallyDrop<NvsObj>, &'static ClassDesc)> {
    let ptr = value.obj_ptr()?;
    #[expect(
        unsafe_code,
        reason = "the caller's operand, or a container the walk is inside, has a \
                  reference to the object while the handle is read, and the \
                  handle is never dropped, so it releases nothing"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
    #[expect(
        unsafe_code,
        reason = "the unit's class table owns the descriptor, and the context keeps \
                  the table for longer than any walk. A `Core` class's is never freed"
    )]
    let desc = unsafe { &*object.class() };
    Some((object, desc))
}

/// What this value's class answers for it through the [`ENCODE`] it wrote
/// itself.
///
/// The receiver goes over **borrowed**: `nvs_runtime::call_method` retains
/// it and every argument before it calls, because a compiled function
/// releases its parameters, and what comes back is a fresh reference the
/// caller owns. The caller holds every container the walk is inside, and the
/// receiver, before it calls ([`Stack::hold`]).
///
/// # Errors
///
/// The [`Refused`] that stops the walk, with the member's own [`Fault`]
/// left on [`Reentry`] for [`rendered`] to answer with — so a `LogicError` a
/// `toJson` threw reaches the program as that class rather than as this
/// encoder's refusal.
fn answered(walk: &Reentry, value: Value, class: &str) -> Result<Value, Refused> {
    let called = {
        #[expect(
            unsafe_code,
            reason = "the pointer is the `&mut Ctx` the encoding member holds \
                      for the whole walk, and this walk holds no reference of \
                      its own: the one built here lives for this call alone"
        )]
        let ctx = unsafe { &mut *walk.ctx };
        nvs_runtime::call_method(ctx, value, ENCODE, &[], "Core\\Json::encode")
    };
    match called {
        Ok(Some(produced)) => Ok(produced),
        // Unreachable from source with no diagnostic to name: `None` is the
        // answer for a class with no such method, and the arm that reached
        // this door read that same method table one condition earlier.
        Ok(None) => Err(refuse(format!(
            "internal error: `{class}` answers `{ENCODE}` where the encoder asked its \
             class table and not where it called"
        ))),
        Err(fault) => Err(walk.stopped_by(fault, class)),
    }
}

/// One more segment on a dotted path.
fn step(path: &mut String, name: &str) {
    if !path.is_empty() {
        path.push('.');
    }
    path.push_str(name);
}

impl Frame {
    /// The next value this frame has for the walk, with everything that reaches
    /// it already written: the separator, and for an object the key and the
    /// colon. `None` once the frame is spent.
    ///
    /// # Errors
    ///
    /// An array key that is not UTF-8 — JSON has nowhere to put one — and a
    /// slot the class descriptor does not name.
    fn advance(&mut self, sink: &mut Sink) -> Result<Option<Value>, Refused> {
        let first = !self.wrote;
        let held = self.value;
        match &mut self.at {
            Cursor::Returned { produced, written } => {
                if *written {
                    return Ok(None);
                }
                *written = true;
                Ok(Some(*produced))
            }
            Cursor::Entries { next, at, list } => {
                let ptr = held
                    .array_ptr()
                    .ok_or_else(|| refuse("a `Tag::Array` value is always an array"))?;
                let array = crate::arr::borrowed(ptr);
                let Some(slot) = array.next_slot(*next) else {
                    return Ok(None);
                };
                let value = array
                    .value_at(slot)
                    .expect("next_slot only names live entries");
                *at = slot;
                *next = slot + 1;
                if *list {
                    sink.open_element(first);
                } else {
                    // The key in the form the array stores it: a position is
                    // spelled on the stack, so no key allocates.
                    match array
                        .slot_key(slot)
                        .expect("next_slot only names live entries")
                    {
                        nvs_runtime::SlotKey::Index(position) => {
                            use std::io::Write as _;
                            let mut digits = [0_u8; 20];
                            let mut cursor = &mut digits[..];
                            write!(cursor, "{position}").expect("an i64 fits 20 bytes");
                            let len = 20 - cursor.len();
                            let name =
                                std::str::from_utf8(&digits[..len]).expect("a decimal is ASCII");
                            sink.key(first, name);
                        }
                        nvs_runtime::SlotKey::Str(key) => {
                            let name = std::str::from_utf8(key.as_bytes()).map_err(|_| {
                                refuse("an array key that is not UTF-8 has no JSON encoding")
                            })?;
                            sink.key(first, name);
                        }
                    }
                }
                Ok(Some(value))
            }
            Cursor::Shape { next, at } => {
                let (object, desc) = described(held)
                    .ok_or_else(|| refuse("a `Tag::Object` value is always an object"))?;
                while *next < desc.field_count() {
                    let slot = *next;
                    *next += 1;
                    // A revocable class's hidden slot is no property.
                    if desc.is_hidden_slot(slot) {
                        continue;
                    }
                    let value = object.field(slot);
                    // An optional field the document a hydration read did not
                    // carry (`rule:types/shape-type`) is the never-written
                    // storage state, so the key that was absent on the way in
                    // is absent on the way out. Nothing else can put a slot in
                    // that state — an anonymous object writes every one of its
                    // fields — and reading it from Novis is that rule's own
                    // catchable throw, which is not this encoder's answer to
                    // give.
                    if value.tag() == Some(Tag::Unset) {
                        continue;
                    }
                    let name = desc
                        .field_name(slot)
                        .ok_or_else(|| refuse("a slot below the field count is named"))?;
                    *at = slot;
                    sink.key(first, name);
                    return Ok(Some(value));
                }
                Ok(None)
            }
            Cursor::Fields { next, at } => {
                let (object, desc) = described(held)
                    .ok_or_else(|| refuse("a `Tag::Object` value is always an object"))?;
                let Some(field) = desc.codec().get(*next) else {
                    return Ok(None);
                };
                *at = *next;
                *next += 1;
                sink.key(first, &field.key);
                // A borrowed read, exactly as `nvs_ir::InstKind::FieldGet` is:
                // the object holds the reference for the length of this call
                // and nothing here hands the value on to Novis code.
                Ok(Some(object.field(field.slot)))
            }
        }
    }

    /// This frame's step towards the value inside it, appended to `path`.
    ///
    /// Read off the cursor rather than held beside it, so a walk no message
    /// ever asks a path of spends nothing on one. A [`Cursor::Returned`]
    /// contributes nothing: the document holds the member's answer where the
    /// object was, so a value inside it is named by the object's own path and
    /// not by a step no key spells.
    fn segment(&self, path: &mut String) {
        match self.at {
            Cursor::Returned { .. } => {}
            Cursor::Entries { at, .. } => {
                let Some(ptr) = self.value.array_ptr() else {
                    return;
                };
                let array = crate::arr::borrowed(ptr);
                let Some(key) = array.key_at(at) else {
                    return;
                };
                if let Ok(name) = std::str::from_utf8(key.as_bytes()) {
                    step(path, &nvs_runtime::quoted(name).to_string());
                }
            }
            Cursor::Shape { at, .. } => {
                let Some((_, desc)) = described(self.value) else {
                    return;
                };
                if let Some(name) = desc.field_name(at) {
                    step(path, name);
                }
            }
            Cursor::Fields { at, .. } => {
                let Some((_, desc)) = described(self.value) else {
                    return;
                };
                if let Some(field) = desc.codec().get(at) {
                    step(path, &field.key);
                }
            }
        }
    }
}

impl Frame {
    /// Every reference this frame owns, released: what a member answered, then
    /// the container itself where [`Stack::hold`] took one.
    ///
    /// Either may be the last one, and may then run a `finally`. So the caller
    /// has popped the frame first, and reads nothing through it afterwards.
    fn release(self) {
        if let Cursor::Returned { produced, .. } = self.at {
            #[expect(
                unsafe_code,
                reason = "`call_method` handed this frame a fresh reference, the \
                          walk above it kept none of it, and the frame is consumed \
                          here, so it is released once"
            )]
            drop(unsafe { OwnedValue::from_raw(produced) });
        }
        if self.held {
            #[expect(
                unsafe_code,
                reason = "`held` says this frame owns one reference to `value`, and \
                          the frame is consumed here, so it is released once"
            )]
            drop(unsafe { OwnedValue::from_raw(self.value) });
        }
    }
}

impl Stack {
    /// Every open container retained, so the code that runs next cannot free
    /// one the walk still reads.
    ///
    /// It stops at the first frame that is held already, because every frame
    /// outside that one is held too. So a container is retained once, however
    /// many of its entries wrote [`ENCODE`].
    fn hold(&mut self) {
        for frame in self.frames.iter_mut().rev().take_while(|frame| !frame.held) {
            #[expect(
                unsafe_code,
                reason = "no code of the program ran since the walk reached this \
                          container through one that is live, or that run would \
                          have held it, so it is live here; `Frame::release` \
                          gives the reference back"
            )]
            let _ = unsafe { OwnedValue::retained(frame.value) }.into_raw();
            frame.held = true;
        }
    }

    /// One value written where the walk has reached, answering whether it
    /// opened a frame of its own rather than writing a whole value.
    ///
    /// The scalar arms are the crate's spelling of each tag; the two container
    /// arms push and let the loop step in.
    ///
    /// # Errors
    ///
    /// A value with no JSON encoding at all — a `bytes` buffer, a non-finite
    /// `float`, an instance of a class that declared no codec — and whatever
    /// the descent itself refuses.
    fn value(&mut self, walk: &Reentry, value: Value, sink: &mut Sink) -> Result<bool, Refused> {
        match value.tag() {
            Some(Tag::Null) => sink.null(),
            Some(Tag::Bool) => sink.boolean(value.as_bool().unwrap_or(false)),
            Some(Tag::Int) => sink.int(value.as_int().unwrap_or(0)),
            Some(Tag::Uint) => sink.uint(value.as_uint().unwrap_or(0)),
            Some(Tag::Float) => {
                let number = value.as_float().unwrap_or(0.0);
                if !number.is_finite() {
                    // Spelled the way `echo` would spell it — `INF`, not
                    // Rust's `inf` — so the value the message quotes back is
                    // the one the program can see for itself.
                    return Err(refuse(format!(
                        "`{}` has no JSON spelling — JSON has no `NaN` and no `Infinity`",
                        nvs_runtime::php_float_to_string(number)
                    )));
                }
                sink.float(number);
            }
            // `rule:types/decimal`'s scalar is exact and JSON's one number type is
            // an `f64` in every consumer that reads it — this module's own, in
            // [`build`], as much as a browser's — so a `decimal` is written as
            // a **string**: `"19.99"`, digits and scale intact. That is the
            // spelling [`scalar`] reads back, so `Core\Json::encode` and
            // `decodeAs<T>` are one round trip rather than a pair that loses
            // digits at the seam, which is the same refusal to degrade the
            // integer band above is written for.
            Some(Tag::Decimal) => {
                let text = value
                    .as_decimal()
                    .ok_or_else(|| refuse("a `Tag::Decimal` value is always a decimal"))?
                    .to_string();
                sink.string(&text);
            }
            // `rule:types/bytes` makes a `string` guaranteed-valid UTF-8 and
            // [`Tag::Bytes`] is its own tag over the shared allocation, so "the
            // caller passed binary data into a text format" is the arm below
            // rather than a failure here — what is left is the tag check
            // itself, which is exactly what [`Value::as_text`] is.
            Some(Tag::Str) => {
                let text = value
                    .as_text()
                    .ok_or_else(|| refuse("a `Tag::Str` value always has text"))?;
                sink.string(text);
            }
            Some(Tag::Array) => return self.array(value, sink),
            Some(Tag::Object) => return self.object(walk, value, sink),
            // A class value is written as a JSON string of the class name,
            // and a store's walk stops at it ([`stored`]).
            Some(Tag::Class) => {
                if let Some(message) = &walk.class_refused {
                    return Err(walk.stopped_by_class(message));
                }
                let name = value
                    .named_class()
                    .ok_or_else(|| refuse("a `Tag::Class` value always names a class"))?;
                sink.string(name);
            }
            // The tag is named rather than numbered: `bytes` is the arm a
            // program actually reaches, and a caller who handed a buffer to a
            // text format needs to be told *that* rather than told a number
            // only this crate can read.
            _ => {
                return Err(refuse(format!(
                    "{} has no JSON encoding",
                    nvs_runtime::describe_value(value)
                )));
            }
        }
        Ok(false)
    }

    /// An object, as the document its class declares: the [`ENCODE`] it wrote
    /// itself, and where it wrote none its
    /// `rule:core-classes/derive-attribute` derived codec — one entry per
    /// field, in declaration order, under the field's own wire key.
    ///
    /// The field list is compiled in — `nvs_runtime::ClassDesc::codec`, filled
    /// by `nvs-codegen` from what `nvs_types::derive` read off the declaration
    /// — so the one question this asks the program at run time is the one a
    /// class that wrote its own encoder answers, and [`answered`] is
    /// where that goes. Neither a member nor a field list means the class
    /// carries no `#[Json\Derive]` and wrote nothing either, which is the
    /// refusal `rule:core-api/written-participation` asks
    /// for: participation in a wire format is written, never inferred.
    ///
    /// Two instances are not declared classes and answer before either is
    /// read. An `rule:types/anonymous-object` shape encodes as a JSON object
    /// keyed by its own field names, and a [`VALUE_TEXT`] class as the string
    /// this module's § *A value type crosses as text* fixes it at;
    /// neither is an exception to the rule above, because neither has a
    /// declaration to carry an attribute and both are wire forms the language
    /// names rather than a program does —
    /// `rule:core-classes/derive-generates-what-is-missing` owns the first and
    /// that section the second.
    fn object(&mut self, walk: &Reentry, value: Value, sink: &mut Sink) -> Result<bool, Refused> {
        self.room()?;
        let ptr = value
            .obj_ptr()
            .ok_or_else(|| refuse("a `Tag::Object` value is always an object"))?;
        // Before a field is read, so the walk turns back at the first repeat
        // rather than at the ceiling above —
        // `rule:classes/an-encoder-ends-a-cycle-by-identity`. An instance is
        // the half of the graph that can close a cycle at all: a property
        // holds a reference, where an array entry holds a copy.
        let id = ptr as usize;
        if let Some(cycle) = self.cycle(id) {
            return Err(cycle);
        }
        // `rule:classes/revocable-objects`: a revoked object throws before any
        // of its properties is read.
        if let Err(fault) = nvs_runtime::revoke::revoked_use(&value) {
            return Err(walk.stopped_by_revoked(fault));
        }
        let (_, desc) =
            described(value).ok_or_else(|| refuse("a `Tag::Object` value is always an object"))?;
        // `rule:types/anonymous-object`'s shape, before the codec is read: a shape is a bag of
        // named fields with no declaration to hang `#[Json\Derive]` on, so the
        // refusal below has nothing to ask it for — `rule:core-classes/derive-generates-what-is-missing`. Its slots are
        // walked the way an array's entries are, each value spelled by its own
        // tag, because the class is keyed on field *names* alone
        // (`nvs_ir::lower::shape_class_label`) and so has no per-field wire
        // type a `CodecField` could honestly carry: `{ n: 1 }` and `{ n: "s" }` are
        // one class. Key order is that label's, which is sorted, so a shape's
        // document is byte-deterministic on `rule:core-classes/derive-property-list`'s terms.
        if desc.is_shape() {
            sink.open_object();
            self.frames.push(Frame {
                id,
                value,
                held: false,
                at: Cursor::Shape { next: 0, at: 0 },
                wrote: false,
            });
            return Ok(true);
        }
        // A [`VALUE_TEXT`] class, whose wire form is its text rather than the
        // object its slots would spell — this module's § *A value type crosses
        // as text* owns the decision, and the row's `read` is the half that
        // reads it back. A `Core` value type declares no member a codec could
        // be generated from, so the refusal below would otherwise be the only
        // answer a wire type of its own already has.
        if let Some(row) = VALUE_TEXT
            .iter()
            .find(|row| crate::instance::is_instance(value, row.class))
        {
            let text = (row.write)(value).ok_or_else(|| refuse(row.unwritable))?;
            sink.string(&text);
            return Ok(false);
        }
        // `rule:core-classes/derive-generates-what-is-missing` read at the one
        // place the two encoders part, and read first: the derive fills in the
        // half the class does not write, so where the class wrote this half the
        // encoding **is** that member, and a field list recorded beside it —
        // the class carrying the attribute as well — is the decoder's alone.
        // The table is the flattened chain, so a class inheriting the member
        // encodes through it.
        if desc.method(ENCODE).is_some() {
            self.hold();
            #[expect(
                unsafe_code,
                reason = "the innermost container, held above, the answer a \
                          `Returned` frame owns, or the caller's operand has a \
                          reference to this object, and no program code ran since \
                          the walk read it"
            )]
            let receiver = unsafe { OwnedValue::retained(value) };
            let produced = answered(walk, value, desc.name())?;
            self.frames.push(Frame {
                id,
                value: receiver.into_raw(),
                held: true,
                at: Cursor::Returned {
                    produced,
                    written: false,
                },
                wrote: false,
            });
            return Ok(true);
        }
        if desc.codec().is_empty() {
            return Err(refuse(format!(
                "an instance of `{}` has no JSON encoding — a class participates by \
                 carrying `#[Json\\Derive]` or by writing `{ENCODE}` itself",
                desc.name()
            )));
        }
        // `rule:security/derived-codec-qualifiers`: a derived decoder fills a
        // `secret` property, and no encoder writes one. The checker refuses the
        // call it can see. This is the value it cannot: one typed `mixed`, or
        // handed to an encoder that takes a bag. A class with no `secret` slot
        // pays one scan of its slot bits.
        if desc.has_secret_field()
            && let Some(field) = desc.codec().iter().find(|f| desc.field_is_secret(f.slot))
        {
            return Err(refuse(format!(
                "an instance of `{}` cannot be encoded, because its property `${}` is `secret`",
                desc.name(),
                desc.field_name(field.slot).unwrap_or(&field.key)
            )));
        }
        sink.open_object();
        self.frames.push(Frame {
            id,
            value,
            held: false,
            at: Cursor::Fields { next: 0, at: 0 },
            wrote: false,
        });
        Ok(true)
    }

    /// An array, as a JSON array if its keys are `0, 1, …, n-1` and a JSON
    /// object otherwise — `Core\Arr::isList`'s rule, reached from here rather
    /// than through a helper call.
    ///
    /// One rule, not an option: an Novis array is PHP's one ordered-map type, so
    /// *something* has to decide, and `json_encode`'s own list test is the
    /// answer every program migrating from PHP already expects.
    fn array(&mut self, value: Value, sink: &mut Sink) -> Result<bool, Refused> {
        self.room()?;
        let ptr = value
            .array_ptr()
            .ok_or_else(|| refuse("a `Tag::Array` value is always an array"))?;
        // An array is copied where an object is referenced, so this arm alone
        // cannot close a cycle — but the allocation copy-on-write shares is
        // reachable from an object that is inside it, and then the walk does
        // not end. What the ancestor chain answers is that walk, not the
        // language's value semantics: an address repeating on the current path
        // is a descent with no bottom whichever tag it wears.
        let id = ptr as usize;
        if let Some(cycle) = self.cycle(id) {
            return Err(cycle);
        }
        // `Core\Arr::isList`'s own test, which reads each key in the form the
        // array stores it and allocates nothing. Rendering every key as a
        // string cost one allocation per element of a list.
        let list = crate::arr::is_list(&crate::arr::borrowed(ptr));
        if list {
            sink.open_array();
        } else {
            sink.open_object();
        }
        self.frames.push(Frame {
            id,
            value,
            held: false,
            at: Cursor::Entries {
                next: 0,
                at: 0,
                list,
            },
            wrote: false,
        });
        Ok(true)
    }

    /// Room for one more level.
    ///
    /// # Errors
    ///
    /// The nesting refusal past [`DEPTH_CEILING`], which is a throw and never
    /// an abort: what this bounds is the `Vec` above and not the thread's own
    /// stack.
    fn room(&self) -> Result<(), Refused> {
        if self.frames.len() >= DEPTH_CEILING_FRAMES {
            return Err(refuse(format!(
                "a value nested past {DEPTH_CEILING} levels has no JSON encoding"
            )));
        }
        Ok(())
    }

    /// The refusal `rule:classes/an-encoder-ends-a-cycle-by-identity` asks for
    /// when the allocation at `id` is one this walk is already inside, and
    /// `None` when it is not.
    ///
    /// The test is against the stack and never against everything already
    /// written: an object two properties both hold is shared rather than
    /// cyclic, and a format that cannot express sharing has no answer but to
    /// write it twice. Only a repeat on the current path is a walk that would
    /// not end, and it ends here — named by the chain that closed it, with no
    /// marker invented in a document somebody else's reader parses.
    fn cycle(&self, id: usize) -> Option<Refused> {
        if !self.frames.iter().any(|frame| frame.id == id) {
            return None;
        }
        // The document itself where there is no path to name, which is the
        // value a hand-written [`ENCODE`] answered with at the top level: a
        // [`Cursor::Returned`] contributes no segment, so the whole chain to it
        // can be empty where an element's never is.
        let path = self.path();
        let at = if path.is_empty() {
            "the document".to_owned()
        } else {
            format!("`{path}`", path = nvs_runtime::quoted(&path))
        };
        Some(refuse(format!(
            "a value that holds itself has no JSON encoding — {at} is a value \
             it is already inside"
        )))
    }

    /// The dotted chain of keys and positions from the document to the value
    /// the walk is at, spelled as a decode's issue path is ([`path_of`]). It
    /// stops at the part a message quotes, because the keys are the program's
    /// data and there may be [`DEPTH_CEILING`] of them.
    fn path(&self) -> String {
        let mut path = String::new();
        for frame in &self.frames {
            frame.segment(&mut path);
            if path.len() > nvs_runtime::QUOTED_BYTES {
                break;
            }
        }
        path
    }

    /// The next value the innermost frame has, and `None` where it is spent.
    ///
    /// # Errors
    ///
    /// As [`Frame::advance`]'s.
    fn advance(&mut self, sink: &mut Sink) -> Result<Option<Value>, Refused> {
        match self.frames.last_mut() {
            Some(frame) => frame.advance(sink),
            None => Ok(None),
        }
    }

    /// One whole value written, told to the level it belongs to: the next
    /// entry writes a comma, and the `pretty` profile closes the container on
    /// a line of its own.
    fn finished(&mut self, sink: &mut Sink) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        match frame.at {
            Cursor::Returned { .. } => {}
            Cursor::Entries { list: true, .. } => sink.close_element(),
            _ => sink.close_entry(),
        }
        frame.wrote = true;
    }

    /// The innermost frame closed and popped: its own closing bracket, and
    /// every reference it owns released ([`Frame::release`]).
    ///
    /// [`Stack`]'s own `drop` is the half for a walk that was refused.
    fn close(&mut self, sink: &mut Sink) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        match frame.at {
            Cursor::Entries { list: true, .. } => sink.close_array(),
            Cursor::Returned { .. } => {}
            _ => sink.close_object(),
        }
        frame.release();
    }
}

/// `value` as one compact JSON document, refused under `member` where it holds
/// something JSON cannot write.
///
/// [`Encodable`] and not a second walk, for that type's own reason: a `float`,
/// a nested array and a cycle are spelled the same however the document was
/// asked for. The caller outside this module is `Core\Test::answerHttp`, whose
/// `json` option is a document exactly as [`nvs_core_json_encode`]'s argument
/// is — a faked reply that spelled a number differently from a real one would
/// be a fixture that passes against a client the wire would fail.
///
/// # Errors
///
/// A `LogicError`, named after `member`, for a value this encoder refuses —
/// the program built it, so an unencodable one is a bug in the program. What a
/// hand-written [`ENCODE`] raised instead travels out unchanged, so the class a
/// `catch` names is the one that member threw.
pub(crate) fn written(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    member: &str,
) -> Result<String, Fault> {
    rendered(ctx, value, Profile::COMPACT, member, None, |why| {
        Fault::thrown_as(ThrownClass::Logic, format!("{member}(): {why}"))
    })
}

/// [`written`] for a caller that words its own refusal — the members that write
/// a document into something of their own (a claims payload, a job's `args`, an
/// event's `data`) and say so in the message.
///
/// # Errors
///
/// `refused`'s fault for a value this encoder refuses, and whatever a
/// hand-written [`ENCODE`] raised where that is what stopped the walk. A walk
/// the request's deadline stopped is the deadline's FATAL, named after
/// `Core\Json::encode`, the encoder these members run.
pub(crate) fn document(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    refused: impl FnOnce(&Refused) -> Fault,
) -> Result<String, Fault> {
    rendered(ctx, value, Profile::COMPACT, ENCODE_MEMBER, None, refused)
}

/// [`document`] for a store, which keeps the document and reads it back later.
/// A class value at any depth, in an array, an anonymous object or a property
/// the walk writes, throws `LogicError` with `class_refused` as its message.
/// [`document`] writes its name instead, and a store would read that back as a
/// `string`.
///
/// # Errors
///
/// As [`document`]'s, and the `LogicError` above.
pub(crate) fn stored(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    class_refused: String,
    refused: impl FnOnce(&Refused) -> Fault,
) -> Result<String, Fault> {
    rendered(
        ctx,
        value,
        Profile::COMPACT,
        ENCODE_MEMBER,
        Some(class_refused),
        refused,
    )
}

/// The member a deadline stop names where the caller names none.
const ENCODE_MEMBER: &str = "Core\\Json::encode";

/// [`written`] as the encoder's own chunks, in order, for a caller that hands
/// the bytes on unjoined. `Core\Response::sendJson` passes them to the body this
/// way, so the document is never copied into a `String` or one buffer, and it
/// peaks at its own size plus one chunk. A refused document is no chunks, and
/// the breach is already recorded.
///
/// # Errors
///
/// As [`written`]'s.
pub(crate) fn written_chunks(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    member: &str,
) -> Result<Vec<Vec<u8>>, Fault> {
    let chunks = rendered_chunks(ctx, value, Profile::COMPACT, member, None, |why| {
        Fault::thrown_as(ThrownClass::Logic, format!("{member}(): {why}"))
    })?;
    Ok(chunks.finish().unwrap_or_default())
}

/// The whole encoding half in one call: the walk, the option that frames it,
/// and the one place a [`Fault`] a member raised is preferred to the
/// encoder's own [`Refused`].
///
/// Every door into this encoder comes through here, which is what makes the
/// module's "one encoder" claim true of the hand-written half as well: a class
/// that wrote `toJson` is called wherever a document is written, not only where
/// `Core\Json::encode` wrote it.
///
/// # Errors
///
/// As [`document`]'s. `class_refused` is [`Reentry::class_refused`].
fn rendered(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    profile: Profile,
    member: &str,
    class_refused: Option<String>,
    refused: impl FnOnce(&Refused) -> Fault,
) -> Result<String, Fault> {
    let out = rendered_bytes(ctx, value, profile, member, class_refused, refused)?;
    #[expect(
        unsafe_code,
        clippy::disallowed_methods,
        reason = "the writer emits UTF-8: its punctuation is ASCII, and it \
                  cuts a string only at an ASCII byte or a whole character"
    )]
    let written = unsafe { String::from_utf8_unchecked(out) };
    Ok(written)
}

/// [`rendered`] as one buffer of UTF-8 bytes. A document of one chunk is the
/// encoder's own buffer. A longer one is joined once, so its peak is twice the
/// document and one chunk.
///
/// # Errors
///
/// As [`document`]'s.
fn rendered_bytes(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    profile: Profile,
    member: &str,
    class_refused: Option<String>,
    refused: impl FnOnce(&Refused) -> Fault,
) -> Result<Vec<u8>, Fault> {
    let chunks = rendered_chunks(ctx, value, profile, member, class_refused, refused)?;
    Ok(chunks.joined().unwrap_or_default())
}

/// [`rendered`] as the encoder's chunks, for a caller that copies them once
/// into what it hands on.
///
/// # Errors
///
/// As [`document`]'s.
fn rendered_chunks(
    ctx: &mut nvs_runtime::Ctx,
    value: Value,
    profile: Profile,
    member: &str,
    class_refused: Option<String>,
    refused: impl FnOnce(&Refused) -> Fault,
) -> Result<ChunkWriter, Fault> {
    let mut walk = Reentry::new(ctx);
    walk.class_refused = class_refused;
    let written = Encodable::document(&walk, value).written(profile);
    // A walk the deadline stopped is the deadline's FATAL, naming `member`.
    // What it wrote drops with `written`.
    deadline_finished(&walk.deadline, ctx, member)?;
    written.map_err(|why| walk.raised().unwrap_or_else(|| refused(&why)))
}

/// The encoder's chunks as one `string`, copied once into a string of the
/// document's exact length. Each chunk is freed once it is copied, so the peak
/// is the document twice. A refused document is the empty string, and the
/// breach is already recorded.
fn joined_text(chunks: ChunkWriter) -> Value {
    let len = chunks.len();
    let Ok(chunks) = chunks.finish() else {
        return Value::text("");
    };
    let text = nvs_runtime::NvsStr::build(len, |out| {
        for chunk in chunks {
            out.push(&chunk);
        }
    });
    #[expect(
        clippy::disallowed_methods,
        reason = "the writer emits UTF-8, and a chunk boundary inside a \
                  character is joined back here"
    )]
    let text = Value::str(text);
    text
}

nvs_runtime::nvs_helper! {
    /// `Core\Json::encode(mixed $value, { pretty?: bool, escapeUnicode?: bool }): string`
    /// — replacing `json_encode` and its fifteen `JSON_*` flags.
    ///
    /// Anything it cannot write throws a `LogicError`: the value was built by
    /// the program, so an unencodable one is a bug in it rather than something
    /// the world did. This module's own docs list what those are.
    ///
    /// **What it spends:** twice the document, on top of the value: the
    /// encoder's 64 KiB chunks and the `string` they are joined into once. The
    /// reference ladder's peak per document byte is 2.00 from 1 MiB to 32 MiB
    /// on every shape, and its allocations per byte are one per chunk.
    fn nvs_core_json_encode(ctx, args: [3]) {
        let profile = Profile {
            pretty: flag(&args[1], "pretty")?,
            ascii: flag(&args[2], "escapeUnicode")?,
        };
        let refused = |why: &Refused| Fault::thrown_as(
            ThrownClass::Logic,
            format!("Core\\Json::encode(): {why}"),
        );
        Ok(joined_text(rendered_chunks(ctx, args[0], profile, ENCODE_MEMBER, None, refused)?))
    }
}

/// One `bool` option.
fn flag(value: &Value, option: &str) -> Result<bool, Fault> {
    // Unreachable from source: both callers pass an `ENCODE_OPTIONS` slot and
    // both of those are `CoreTy::Bool`, so `{ pretty: $m }` over a `mixed` is
    // `E0401: expected bool, found mixed` at the checker.
    value.as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Json::encode expected {:?} for the `{option}` option, got tag {}",
            Tag::Bool,
            value.tag_byte()
        ))
    })
}

// ============================================================================
// Decoding
// ============================================================================

/// The deadline poll one parse shares across every value it reads.
///
/// `rule:http-server/time-is-bounded-inside-a-helper`: each value the
/// reader's consumer builds counts one step of a
/// [`nvs_runtime::DeadlineBatch`], and the deadline is read once every
/// [`nvs_runtime::DEADLINE_POLL_BATCH`] values. A step that finds it passed
/// fails the parse at once, and the caller turns that into the deadline's
/// FATAL. One value costs at most a copy of its own bytes, so the poll gap
/// is 256 values.
///
/// Cost: one decrement of a plain counter per value, here and not in the
/// batch, so a value borrows no `RefCell`. Once every 256 values the batch is
/// borrowed and the shared word is read. The counter is here, and not in a
/// consumer, because [`fill`] and the [`build`] it calls for a generic value
/// share one poll: two counters would let 510 values pass between two reads.
/// [`deadline_finished`] takes the
/// batch out once the parse ends, so a caller can end the poll while what the
/// parse built still borrows this poll.
#[derive(Debug)]
pub(crate) struct Deadline {
    /// Values left before the next read of the shared word.
    until_poll: std::cell::Cell<usize>,
    /// The batch that reads the word, and `None` once the poll has ended.
    batch: std::cell::RefCell<Option<nvs_runtime::DeadlineBatch>>,
}

impl Deadline {
    /// A poll over `batch`, with a full count before its first read. With
    /// `None`, no value ever stops the parse.
    pub(crate) const fn new(batch: Option<nvs_runtime::DeadlineBatch>) -> Self {
        Self {
            until_poll: std::cell::Cell::new(nvs_runtime::DEADLINE_POLL_BATCH),
            batch: std::cell::RefCell::new(batch),
        }
    }

    /// Counts one value, and returns whether the deadline has passed.
    #[inline]
    fn stopped(&self) -> bool {
        let left = self.until_poll.get() - 1;
        if left != 0 {
            self.until_poll.set(left);
            return false;
        }
        let passed = self
            .batch
            .borrow_mut()
            .as_mut()
            .is_some_and(nvs_runtime::DeadlineBatch::poll);
        // Once the deadline has passed, every later value reads the batch
        // again, and the batch keeps its answer, so each one is `true`.
        self.until_poll.set(if passed {
            1
        } else {
            nvs_runtime::DEADLINE_POLL_BATCH
        });
        passed
    }

    /// Ends the poll: the batch, and `None` where it has ended already.
    fn take(&self) -> Option<nvs_runtime::DeadlineBatch> {
        self.batch.take()
    }
}

/// A [`Deadline`] over `ctx`'s deadline, for one parse.
fn deadline_of(ctx: &nvs_runtime::Ctx) -> Deadline {
    Deadline::new(Some(nvs_runtime::DeadlineBatch::new(ctx)))
}

/// Ends the poll of one parse.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, where a step of the parse
/// found the deadline passed.
fn deadline_finished(
    deadline: &Deadline,
    ctx: &nvs_runtime::Ctx,
    member: &str,
) -> Result<(), Fault> {
    deadline
        .take()
        .map_or(Ok(()), |batch| batch.finish(ctx, member))
}

/// The error a parse fails with once its deadline has passed. Nobody reads it:
/// the caller reports the deadline's FATAL instead.
const DEADLINE_PASSED: &str = "the request's deadline has passed";

/// Whether the request can afford one more entry in `array`, with a key of
/// `key` bytes.
///
/// The entry is asked for first, so the ask is never zero. Then the array's
/// own growth is asked for in front of itself.
/// `rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself`
/// is the rule.
fn affords_entry(array: &NvsArray, key: usize) -> bool {
    nvs_runtime::budget::affords(size_of::<Value>().saturating_add(key)) && array.affords_write()
}

/// Reads one whole document, refusing anything after it.
///
/// [`build`] reads it in a loop over [`reader::Reader`]'s events, so the read
/// takes the same native stack at any depth and runs on the caller's own.
pub(crate) fn read(text: &str, max: u32) -> Result<Value, reader::Error> {
    read_with(text, max, None, None)
}

/// [`read`] for a class decode: each array the parse builds from a JSON list
/// is noted in `lists`, which the decode asks where it needs an object.
/// Tests call it. A member calls [`read_polled`], which also polls the
/// request's deadline.
#[cfg(test)]
pub(crate) fn read_marked(text: &str, max: u32, lists: &Lists) -> Result<Value, reader::Error> {
    read_with(text, max, Some(lists), None)
}

/// [`read`] for a member, polling the request's deadline as it parses
/// ([`Deadline`] owns how often). `lists` is [`read_marked`]'s.
///
/// The inner result is [`read`]'s. Under a deadline that has not passed it is
/// exactly what [`read`] returns.
///
/// # Errors
///
/// The deadline's [`Fault::Fatal`], naming `member`, once it has passed. The
/// parse stops there, and nothing it built is kept.
pub(crate) fn read_polled(
    ctx: &nvs_runtime::Ctx,
    member: &str,
    text: &str,
    max: u32,
    lists: Option<&Lists>,
) -> Result<Result<Value, reader::Error>, Fault> {
    let deadline = deadline_of(ctx);
    let read = read_with(text, max, lists, Some(&deadline));
    if let Err(fault) = deadline_finished(&deadline, ctx, member) {
        if let Ok(value) = read {
            #[expect(
                unsafe_code,
                reason = "the decoded value owns the one reference this read made, \
                          and nothing else holds it"
            )]
            drop(unsafe { OwnedValue::from_raw(value) });
        }
        return Err(fault);
    }
    Ok(read)
}

/// How many keys the set of a closed object may have room for and still be used
/// again by [`validate`].
const KEPT_KEYS: usize = 128;

/// [`nvs_core_json_is_valid`]'s read: every check [`read_with`] makes, with no
/// value built. The reader checks the grammar and the depth, [`number_of`]
/// the range of each integer, and a set of keys for each open object finds a
/// key written twice. A key set of at most [`KEPT_KEYS`] places is cleared and
/// used again by the next object. A larger one is freed, because clearing it
/// costs its size, and each small object after one large one would pay that.
///
/// **What it spends:** one copy of each key of each open object, asked from
/// the request's budget, freed with the call. A string value or a number is
/// read and not kept.
fn validate(text: &str, max: u32, deadline: Option<&Deadline>) -> Result<(), reader::Error> {
    use reader::{Code, Event};
    use std::collections::HashSet;
    let mut reader = reader::Reader::new(reader::Text(text.as_bytes()), max);
    // One entry for each open container: an object's key set, and `None` for
    // a list. The reader's depth bound is this stack's bound.
    let mut open: Vec<Option<HashSet<Box<str>>>> = Vec::new();
    let mut spare: Vec<HashSet<Box<str>>> = Vec::new();
    loop {
        let Some(event) = reader.next()? else {
            // Unreachable: the reader refuses a text that ends inside a value.
            return Err(reader.refuse(Code::EofWhileParsingValue));
        };
        match event {
            Event::Key(key) => {
                let Some(Some(keys)) = open.last_mut() else {
                    // Unreachable: the reader gives a key only inside an object.
                    return Err(reader.refuse(Code::KeyMustBeAString));
                };
                let place = key.len().saturating_add(2 * size_of::<Box<str>>());
                if !nvs_runtime::budget::affords(place.saturating_add(set_growth(keys))) {
                    return Err(reader.refuse(Code::OverMemory));
                }
                if !keys.insert(Box::from(key)) {
                    let name = Code::repeated(key);
                    return Err(reader.refuse(name));
                }
                continue;
            }
            Event::EndArray | Event::EndObject => {
                if let Some(Some(mut keys)) = open.pop()
                    && keys.capacity() <= KEPT_KEYS
                {
                    keys.clear();
                    spare.push(keys);
                }
            }
            Event::StartArray | Event::StartObject => {
                if stopped(deadline) {
                    return Err(reader.refuse(Code::Stopped));
                }
                let list = matches!(event, Event::StartArray);
                open.push((!list).then(|| spare.pop().unwrap_or_default()));
                continue;
            }
            Event::Number(number) => {
                if stopped(deadline) {
                    return Err(reader.refuse(Code::Stopped));
                }
                number_of(number).map_err(|code| reader.refuse(code))?;
            }
            Event::Null | Event::Bool(_) | Event::Str(_) => {
                if stopped(deadline) {
                    return Err(reader.refuse(Code::Stopped));
                }
            }
        }
        if open.is_empty() {
            break;
        }
    }
    // The reader gives `None` only at the text's end, and refuses anything but
    // whitespace after the document.
    reader.next().map(|_| ())
}

/// [`read`], [`read_marked`] and [`read_polled`]: [`build`] over the whole
/// text, and then nothing but whitespace.
fn read_with(
    text: &str,
    max: u32,
    lists: Option<&Lists>,
    deadline: Option<&Deadline>,
) -> Result<Value, reader::Error> {
    let mut reader = reader::Reader::new(reader::Text(text.as_bytes()), max);
    let value = build(&mut reader, lists, deadline)?;
    match reader.next() {
        // The reader gives `None` only at the text's end, and refuses
        // anything but whitespace after the document.
        Ok(_) => Ok(value),
        Err(why) => {
            #[expect(
                unsafe_code,
                reason = "the decoded value owns exactly the one reference `read` \
                          would have handed back, and nothing else holds it"
            )]
            drop(unsafe { OwnedValue::from_raw(value) });
            Err(why)
        }
    }
}

/// One container [`build`] has open.
struct Open {
    /// What the container holds so far. Dropping it releases all of that.
    array: NvsArray,
    /// The key the object's next value goes under, once the reader gave it.
    key: Option<NvsStr>,
    /// Whether the document wrote a list.
    list: bool,
}

/// Builds the one value `reader` reads next, as `Core\Json::decode` gives it.
///
/// A loop over the reader's events, which checks the grammar and the depth.
/// `open` keeps the containers not yet closed, and each of its growths is
/// asked from the request's budget first. A key is built once, as the string
/// the array stores. Each value read counts one step of `deadline`'s poll, and
/// each array built from a JSON list is noted in `lists`.
///
/// **What it spends:** one [`Open`] per open level, the first
/// [`LEVELS_INLINE`] on the call's own stack and the rest on the heap
/// ([`Levels`]), freed with the call. On an error, dropping `open` frees
/// everything built so far.
fn build<S: reader::Source>(
    reader: &mut reader::Reader<S>,
    lists: Option<&Lists>,
    deadline: Option<&Deadline>,
) -> Result<Value, reader::Error> {
    build_in(reader, Levels::new(), lists, deadline)
}

/// [`build`] for a container whose start the caller has read already: an
/// array where `list` is `true`, and an object where it is `false`.
fn build_open<S: reader::Source>(
    reader: &mut reader::Reader<S>,
    list: bool,
    lists: Option<&Lists>,
    deadline: Option<&Deadline>,
) -> Result<Value, reader::Error> {
    let mut open = Levels::new();
    push_open(&mut open, list).map_err(|code| reader.refuse(code))?;
    build_in(reader, open, lists, deadline)
}

/// Opens one more container on `open`, asking the request's budget for its
/// place first.
fn push_open(open: &mut Levels<Open>, list: bool) -> Result<(), reader::Code> {
    if !open.affords_push() {
        return Err(reader::Code::OverMemory);
    }
    let Some(array) = NvsArray::try_new() else {
        return Err(reader::Code::OverMemory);
    };
    open.push(Open {
        array,
        key: None,
        list,
    });
    Ok(())
}

/// The value a scalar event is, as `Core\Json::decode` gives it. A string's
/// place is asked from the request's budget first.
fn scalar_of(event: reader::Event<'_>) -> Result<Value, reader::Code> {
    use reader::{Code, Event};
    match event {
        Event::Null => Ok(Value::null()),
        Event::Bool(value) => Ok(Value::bool(value)),
        Event::Number(number) => number_of(number),
        Event::Str(text) => {
            if !nvs_runtime::budget::affords(size_of::<Value>().saturating_add(text.len())) {
                return Err(Code::OverMemory);
            }
            Ok(Value::text(text))
        }
        // Unreachable: every caller hands a scalar here.
        _ => Err(Code::ExpectedSomeValue),
    }
}

/// [`build`]'s loop, with the containers in `open` already open. It returns
/// once every container it opened, and those in `open`, are closed again.
fn build_in<S: reader::Source>(
    reader: &mut reader::Reader<S>,
    mut open: Levels<Open>,
    lists: Option<&Lists>,
    deadline: Option<&Deadline>,
) -> Result<Value, reader::Error> {
    use reader::{Code, Event};
    loop {
        let Some(event) = reader.next()? else {
            // Unreachable: the reader refuses a text that ends inside a value.
            return Err(reader.refuse(Code::EofWhileParsingValue));
        };
        let value = match event {
            Event::Key(key) => {
                let top = open.last_mut().filter(|top| !top.list);
                let Some(top) = top else {
                    // Unreachable: the reader gives a key only inside an object.
                    return Err(reader.refuse(Code::KeyMustBeAString));
                };
                if !affords_entry(&top.array, key.len()) {
                    return Err(reader.refuse(Code::OverMemory));
                }
                top.key = Some(NvsStr::new(key.as_bytes()));
                continue;
            }
            Event::EndArray | Event::EndObject => {
                let Some(done) = open.pop() else {
                    // Unreachable: the reader closes only what it opened.
                    return Err(reader.refuse(Code::TrailingCharacters));
                };
                if done.list && lists.is_some_and(|lists| !lists.affords_note()) {
                    return Err(reader.refuse(Code::OverMemory));
                }
                let value = Value::array(done.array);
                if done.list
                    && let Some(lists) = lists
                {
                    lists.note(value);
                }
                value
            }
            start => {
                if stopped(deadline) {
                    return Err(reader.refuse(Code::Stopped));
                }
                if open
                    .last()
                    .is_some_and(|top| top.list && !affords_entry(&top.array, 0))
                {
                    return Err(reader.refuse(Code::OverMemory));
                }
                if matches!(start, Event::StartArray | Event::StartObject) {
                    let list = matches!(start, Event::StartArray);
                    push_open(&mut open, list).map_err(|code| reader.refuse(code))?;
                    continue;
                }
                scalar_of(start).map_err(|code| reader.refuse(code))?
            }
        };
        let Some(top) = open.last_mut() else {
            return Ok(value);
        };
        if top.list {
            top.array.append(value);
            continue;
        }
        let Some(key) = top.key.take() else {
            // Unreachable: the reader gives a member's key before its value.
            // The value is not stored, so the stack frees it.
            #[expect(unsafe_code, reason = "this frame holds the value's only reference")]
            drop(unsafe { OwnedValue::from_raw(value) });
            return Err(reader.refuse(Code::KeyMustBeAString));
        };
        // A second reference to the key, which costs no allocation, so the
        // refusal of a repeat can name it.
        let name = key.clone();
        if top.array.replace(key, value) {
            // The key came from the reader as text, so this borrows it.
            let name = String::from_utf8_lossy(name.as_bytes());
            return Err(reader.refuse(Code::repeated(&name)));
        }
    }
}

/// The `int` or `float` a number decodes to. An integer literal outside
/// `int` is refused at any length, with its digits.
fn number_of(number: reader::Number) -> Result<Value, reader::Code> {
    use reader::{Code, Digits, Number};
    match number {
        Number::Int(value) => Ok(Value::int(value)),
        Number::Float(value) => Ok(Value::float(value)),
        Number::Uint(value) => Err(Code::TooLarge(Digits::of(value.to_string().as_bytes()))),
        Number::Big {
            negative: false,
            digits,
            ..
        } => Err(Code::TooLarge(digits)),
        Number::Big {
            negative: true,
            digits,
            ..
        } => Err(Code::TooSmall(digits)),
    }
}

/// Whether `deadline` has passed, counting one step of its poll.
fn stopped(deadline: Option<&Deadline>) -> bool {
    deadline.is_some_and(Deadline::stopped)
}

/// The arrays one class decode's parse built from a JSON list, by address.
///
/// A JSON list and a JSON object both become one `NvsArray`, and `["a"]` has
/// the same entries as `{"0": "a"}`, so the array alone cannot say which the
/// document wrote. A class decodes from an object only, and this is how it
/// tells a list apart. An address is unique while the document is alive,
/// which is the whole of the decode that asks. [`read_marked`] notes every
/// list it builds. [`decode_as`]'s read notes each list [`build`] builds
/// inside it, and a list [`fill`] reads against a list field is a
/// [`Found::List`], which needs no note.
///
/// **What it spends:** one address per array built from a JSON list, on a
/// class decode only, freed with the decode. The document's own size bounds
/// it.
#[derive(Debug, Default)]
pub(crate) struct Lists(std::cell::RefCell<std::collections::HashSet<usize>>);

impl Lists {
    /// Whether the request can afford one more [`Lists::note`]. The ask is in
    /// front of the set's growth, and is never zero.
    fn affords_note(&self) -> bool {
        let grow = set_growth(&self.0.borrow());
        nvs_runtime::budget::affords(size_of::<usize>().saturating_add(grow))
    }

    /// Notes `value`, an array the parse just built from a JSON list.
    fn note(&self, value: Value) {
        if let Some(ptr) = value.array_ptr() {
            self.0.borrow_mut().insert(ptr.addr());
        }
    }

    /// Whether `value` is an array the parse built from a JSON list.
    fn holds(&self, value: Value) -> bool {
        value
            .array_ptr()
            .is_some_and(|ptr| self.0.borrow().contains(&ptr.addr()))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Json::decode(string $json, { maximumDepth?: uint }): mixed` — replacing
    /// `json_decode`, `json_last_error`, `json_last_error_msg` and `$depth`.
    ///
    /// Always the associative shape: there is no `$associative` flag, because
    /// `rule:types/object-top`'s anonymous object is not what a JSON object decodes to —
    /// `decodeAs<T>` is.
    ///
    /// **What it spends:** the value it builds, and no copy of the document.
    /// Per document byte the reference ladder's peak is 1.0 for one long
    /// string, 1.5 for an escaped one, 3.0 for a list of numbers, 5 to 10 for
    /// objects, and 79 for lists nested one element deep, where every two
    /// bytes open one array.
    fn nvs_core_json_decode(ctx, args: [2]) {
        let text = text_of(&args[0], "decode")?;
        let max = max_depth(&args[1], "Core\\Json::decode")?;
        read_polled(ctx, "Core\\Json::decode", text, max, None)?.map_err(|why| {
            // `rule:core-classes/derive-reports-every-field`'s last sentence: a malformed document records one
            // issue, so a `catch (ParseError $e)` reads the same shape whether
            // the failure was the syntax or the fields. Its `path` is empty —
            // there is no field to point at when the document did not parse.
            crate::issue::parse_error("", format!("Core\\Json::decode(): {why}"))
        })
    }
}

// ============================================================================
// Decoding into a class — `rule:core-classes/derive-attribute`'s generated decoder
// ============================================================================

nvs_runtime::nvs_helper! {
    /// `Core\Json::decodeAs<T>(string $json, { maximumDepth?: uint }): T` — replacing
    /// hand-written hydration.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values: `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` puts this
    /// member on the roster whose helper is handed a `nvs_runtime::ClassDesc`,
    /// the `array<...>` flag and an inline shape's wire contract ahead of its
    /// declared parameters, and that roster's docs own why. So the arity here
    /// is three more than the registry row's.
    ///
    /// **What it spends:** the instances it builds, and no copy of the
    /// document, plus [`fill`]'s slot stack, which grows with the nesting
    /// depth and not with the size.
    fn nvs_core_json_decode_as(ctx, args: [5]) {
        // Unreachable from source, because arguments 0 to 2 are not a
        // program's values: `crate::registry::WRITTEN_CLASS_MEMBERS` is what
        // puts the resolved `ClassDesc` in slot 0 and the list flag in slot 1,
        // and `nvs_ir::lower` writes both out of the type argument at the call
        // site. A call naming none is `E0442` — `takes 1 type argument(s)` —
        // before any of this runs.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Json::decodeAs` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Json::decodeAs` was called with no list flag in argument 1",
        ))?;
        // Slot 2 is an inline shape's wire contract, and a written *class* gets
        // the zero word there — which is the whole of what tells the two apart,
        // since `Value::as_shape_codec` answers `None` for a zero payload. A
        // shape class carries no codec of its own, so this is the only thing
        // that says what `{ n: int }`'s `n` is on the wire.
        let shape = args[2].as_shape_codec();
        let text = text_of(&args[3], "decodeAs")?;
        let max = max_depth(&args[4], "Core\\Json::decodeAs")?;
        #[expect(
            unsafe_code,
            reason = "the descriptor and the contract came out of the constants a \
                      compiled unit owns, so both outlive this call and every \
                      object made from it"
        )]
        unsafe {
            decode_as(ctx, class, shape, text, max, list, "Core\\Json::decodeAs")
        }
    }
}

/// `rule:core-classes/derive-property-list`'s decode: the
/// contract checked once, the document read once, and then one instance —
/// or, for `list`, one per element of a JSON array.
///
/// The text is read in one pass against the contract ([`fill`]): an object
/// the class fills is read into one slot per field, and never into an array.
/// Every check [`build`] makes still applies, at the same place, with the
/// same message. The read is a loop on the caller's own stack, so each
/// constructor runs on the stack the call came in on. Each object is built when its closing brace is read, from
/// slots on one stack the whole decode shares ([`Builder`]), so the parse ends
/// with the document's outermost value already built. A constructor may run
/// before a later part of the document fails to parse, and that failure frees
/// every instance built. A class that wrote [`DECODE`] is handed the document
/// as it arrived, so its text is read by [`read_polled`] and built by
/// [`hydrate`]. The context is in hand for the whole call, so a caller whose
/// text is the request's body holds a handle on the bytes and not a borrow of
/// the context (`Core\Request::jsonAs`).
///
/// # Errors
///
/// `ParseError`, worded `{member}(): ...`, where `text` is not one document
/// [`fill`] reads against the class at `max`, and every issue the build finds.
///
/// The two shapes share this frame because the codec questions are the
/// contract's and not the document's: an `Opaque` field is a decoder this crate
/// has not written, whether it is asked for once or a thousand times.
///
/// `shape` is the wire contract where the call site wrote an inline shape
/// rather than a class name, and `None` where it wrote one — [`Contract`] owns
/// what the two answer differently.
///
/// `Core\Jwt::verifyIssued` is the one caller outside this module: a token's
/// payload is a JSON document by the time its signature has held, so what that
/// member owes its `T` is exactly this decode and not a second one written
/// beside it.
///
/// # Safety
///
/// `class` must refer to a live descriptor whose method table `nvs-codegen`
/// has filled, and `shape` to a live contract where it is `Some`.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(crate) unsafe fn decode_as(
    ctx: &mut nvs_runtime::Ctx,
    class: *const nvs_runtime::ClassDesc,
    shape: Option<*const nvs_runtime::ShapeCodec>,
    text: &str,
    max: u32,
    list: bool,
    member: &str,
) -> Result<Value, Fault> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    unsafe {
        check_codec(class, shape, member)?;
        decode_checked(ctx, class, shape, text, max, list, member)
    }
}

/// [`decode_as`] for a caller that has run [`check_codec`] on `class` and
/// `shape` already, so the call checks the codec once.
///
/// # Errors
///
/// As [`decode_as`]'s, but for `check_codec`'s.
///
/// # Safety
///
/// As [`decode_as`]'s.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(crate) unsafe fn decode_checked(
    ctx: &mut nvs_runtime::Ctx,
    class: *const nvs_runtime::ClassDesc,
    shape: Option<*const nvs_runtime::ShapeCodec>,
    text: &str,
    max: u32,
    list: bool,
    member: &str,
) -> Result<Value, Fault> {
    let unparsed =
        |why: &dyn fmt::Display| crate::issue::parse_error("", format!("{member}(): {why}"));
    let lists = Lists::default();
    let reading = Reading::Wire(&lists);
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor and the contract are live"
    )]
    let contract = unsafe { Contract::new(class, shape) }.over(reading);
    if contract.writes_decoder() {
        let document =
            read_polled(ctx, member, text, max, Some(&lists))?.map_err(|why| unparsed(&why))?;
        #[expect(
            unsafe_code,
            reason = "the same live descriptor the caller vouched for and checked, and \
                      `document` is the one reference `read_polled` just made, which \
                      `hydrate` takes"
        )]
        return unsafe { hydrate(ctx, class, shape, document, list, reading, member) };
    }
    let deadline = deadline_of(ctx);
    let mut builder = Builder::new(&mut *ctx);
    let read = read_against(text, max, contract, list, &mut builder, Some(&deadline));
    // The slots of an object the read left open, and the arrays kept for
    // `Lists`, drop with this and release what they hold.
    let Builder {
        ctx,
        kept,
        mut spares,
        ..
    } = builder;
    // A read the deadline stopped is the deadline's FATAL. What it read is
    // dropped with `read`.
    deadline_finished(&deadline, ctx, member)?;
    // The outermost value: an instance or its issues, a list of those, or a
    // value of the wrong JSON type, which the calls below report. A fault a
    // build raised ends the read, and is what the call throws.
    let found = match read {
        Ok(found) => found,
        Err(Halt::Built(fault)) => return Err(fault),
        Err(Halt::Read(why)) => return Err(unparsed(&why)),
    };
    #[expect(
        unsafe_code,
        reason = "the same live descriptor the caller vouched for, and a value this \
                  frame keeps alive across the call"
    )]
    let decoded = unsafe {
        if list {
            decode_each(ctx, &mut spares, contract, found.seen(), member)
        } else {
            decode_object(ctx, &mut spares, contract, found.seen(), None, member)
        }
    };
    // What the calls above returned took a reference of its own, so this
    // frees exactly what nothing else holds.
    drop(found);
    drop(kept);
    decoded
}

// ============================================================================
// Reading a document against a contract — `decodeAs`'s one pass
// ============================================================================

/// One value [`fill`] read: the generic value [`build`] builds, an object
/// built against the contract, or a list of such objects.
///
/// An object the contract fills is built while the parse reads its closing
/// brace ([`build_object`]), so it arrives as [`Found::Built`] or
/// [`Found::Failed`]. A [`Found::List`] is made only where a list's elements
/// nest such an object. Everything else is a [`Found::Value`], so the walk
/// meets every value it judges in the same form [`hydrate`]'s callers hand it.
///
/// Dropping one releases every value under it. Only a [`Found::List`] holds
/// others, and lists nest only as deep as the field's declared element chain,
/// so the drop's depth is the program's and never the document's.
enum Found<'a> {
    /// A value [`build`] read, with the one reference that read made.
    Value(Value),
    /// A JSON list whose elements were read against a list field's element.
    List(Vec<Found<'a>>),
    /// An instance built at its closing brace, with the one reference the
    /// build made.
    Built(Value),
    /// An object built at its closing brace whose fields did not match, with
    /// the issues the build found, each path relative to the object.
    Failed(Vec<Issue<'a>>),
}

impl Found<'_> {
    /// This value as the walk reads it.
    fn seen(&self) -> Seen<'_> {
        match self {
            Self::Value(value) => Seen::Value(*value),
            Self::List(items) => Seen::List(items),
            Self::Built(value) => Seen::Built(*value),
            Self::Failed(issues) => Seen::Failed(issues),
        }
    }
}

impl Drop for Found<'_> {
    fn drop(&mut self) {
        if let Self::Value(value) | Self::Built(value) = self {
            #[expect(
                unsafe_code,
                reason = "a `Found::Value` owns the one reference its read made, a \
                          `Found::Built` the one its build made, and the walk took its \
                          own reference to anything it kept"
            )]
            drop(unsafe { OwnedValue::from_raw(*value) });
        }
    }
}

/// One value the walk reads: the document's own value, or an object or a list
/// [`fill`] built against the contract.
///
/// The walk is one walk over both. [`hydrate`]'s callers hand it values, and
/// [`build_object`] hands it the slots of the object whose closing brace the
/// parse just read.
#[derive(Clone, Copy)]
enum Seen<'a> {
    /// A value, borrowed from whoever owns the document.
    Value(Value),
    /// A list whose elements were read against the field's element.
    List(&'a [Found<'a>]),
    /// An instance the parse built, borrowed. [`taken`] takes a reference of
    /// its own.
    Built(Value),
    /// The issues of an object the parse built and that did not match.
    Failed(&'a [Issue<'a>]),
}

/// A value the parse already built, as the walk takes it: the instance with a
/// reference of its own, or a copy of its issues. `None` for every other
/// value, which the walk still has to build.
fn taken<'a>(found: Seen<'a>) -> Option<Result<Value, DecodeFailure<'a>>> {
    match found {
        Seen::Built(value) => {
            #[expect(
                unsafe_code,
                reason = "a slot or a list owns this instance until it drops, and \
                          the reference taken here is the walk's own"
            )]
            let value = unsafe { OwnedValue::retained(value) };
            Some(Ok(value.into_raw()))
        }
        Seen::Failed(issues) => Some(Err(DecodeFailure::Issues(issues.to_vec()))),
        Seen::Value(_) | Seen::List(_) => None,
    }
}

/// The object one [`Fields`] frame reads its fields from.
enum Object<'a> {
    /// An array the document built, borrowed. A field is found by its key.
    Array(std::mem::ManuallyDrop<NvsArray>),
    /// The slots of an object [`fill`] read, one per field, on the decode's
    /// slot stack. A field is found by its index.
    Slots(&'a [Option<Found<'a>>]),
}

impl<'a> Object<'a> {
    /// The `index`th field's value, whose wire key is `key`, or `None` where
    /// the object has no such key.
    fn field(&self, index: usize, key: &str) -> Option<Seen<'a>> {
        match self {
            Self::Array(array) => array.get(key.as_bytes()).map(Seen::Value),
            Self::Slots(slots) => {
                let slots: &'a [Option<Found<'a>>] = slots;
                slots.get(index)?.as_ref().map(Found::seen)
            }
        }
    }
}

/// The list one [`Positions`] frame, or [`decode_each`], reads its positions
/// from.
enum Sequence<'a> {
    /// An array the document built, borrowed, and the value it is, which a
    /// message describes.
    Array {
        /// The array as a value.
        found: Value,
        /// The same array, borrowed.
        items: std::mem::ManuallyDrop<NvsArray>,
    },
    /// A list [`fill`] read.
    Read(&'a [Found<'a>]),
}

impl<'a> Sequence<'a> {
    /// How many positions the list has.
    fn count(&self) -> usize {
        match self {
            Self::Array { items, .. } => items.count(),
            Self::Read(items) => items.len(),
        }
    }

    /// The value at position `at`, or `None` where an array has no such
    /// position: a JSON object read where a list was declared.
    fn at(&self, at: usize) -> Option<Seen<'a>> {
        match self {
            Self::Array { items, .. } => i64::try_from(at)
                .ok()
                .and_then(|position| items.get_index(position))
                .map(Seen::Value),
            Self::Read(items) => {
                let items: &'a [Found<'a>] = items;
                items.get(at).map(Found::seen)
            }
        }
    }

    /// What the list is, for an issue's "found" half.
    fn describe(&self, contract: Contract<'_>) -> &'static str {
        match self {
            Self::Array { found, .. } => contract.describe(*found),
            Self::Read(_) => "a list",
        }
    }
}

/// The engine fault for a value the read built in a form the walk does not
/// take there: an object or a list where the wire type reads a value, or the
/// reverse.
///
/// Unreachable from source with no diagnostic to name: [`fill`] builds an
/// object or a list only where the walk takes one, and both read the same
/// contract. `key` is the field the walk was
/// reading, and `None` for the document itself.
fn misread(contract: Contract<'_>, key: Option<&str>) -> Fault {
    let place = key.map_or_else(|| "document".to_owned(), |key| format!("`{key}` field"));
    Fault::fatal(format!(
        "internal error: `{}`'s {place} was read in a form its wire type does not take",
        contract.name()
    ))
}

/// The contract the `index`th field of `contract` fills field by field, or
/// `None` where [`build`] reads its value instead.
///
/// `None` where the field names no class, where the class wrote [`DECODE`],
/// and where a class carries no field list. In each of those the walk takes
/// the value as it arrived: it hands it to the member, or it reports the fault
/// it reports for an array.
///
/// # Safety
///
/// As [`decode_as`]'s, for the descriptor the field names.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn filled<'a>(contract: Contract<'a>, index: usize) -> Option<Contract<'a>> {
    let class = contract.class_at(index)?;
    #[expect(unsafe_code, reason = "the descriptor `nvs-codegen` resolved is live")]
    let nested = unsafe { Contract::new(class, contract.shape_at(index)) }.over(contract.reading);
    let walked = !nested.writes_decoder() && (nested.is_shape() || !nested.fields().is_empty());
    walked.then_some(nested)
}

/// Where [`fill`] puts the next value the reader gives, and how it reads it.
#[derive(Clone, Copy)]
enum Target<'a> {
    /// An object `contract` fills, built at its closing brace. Any other
    /// value is [`build`]'s, with the contract's lists.
    Fill(Contract<'a>),
    /// A JSON list whose elements are each read against `element`, or each
    /// filled as an object of `contract` where `element` is `None`. Any other
    /// value is [`build`]'s, with the contract's lists.
    FillList {
        /// The contract whose field this list is, or whose objects it lists.
        contract: Contract<'a>,
        /// That field's index. Every label at every depth is read through it.
        index: usize,
        /// The element each position is read against.
        element: Option<&'a nvs_runtime::CodecElement>,
    },
    /// A value [`build`] reads, noting each JSON list in `lists`.
    Value {
        /// Where the lists are noted, and `None` for a value no field takes.
        lists: Option<&'a Lists>,
        /// Whether the value is a scalar field's own. There an integer
        /// literal outside `int` is a number the field judges, and not a
        /// refusal (§ *The refusals*).
        field: bool,
    },
}

impl<'a> Target<'a> {
    /// The target for a value of wire type `ty`: the `index`th field of
    /// `contract`, or a link of that field's element chain.
    fn typed(
        contract: Contract<'a>,
        index: usize,
        ty: CodecTy,
        element: Option<&'a nvs_runtime::CodecElement>,
    ) -> Self {
        match ty {
            CodecTy::Class | CodecTy::Shape => {
                #[expect(
                    unsafe_code,
                    reason = "every descriptor under a decode is the caller's or one \
                              `nvs-codegen` resolved out of the same class table"
                )]
                let nested = unsafe { filled(contract, index) };
                if let Some(nested) = nested {
                    return Self::Fill(nested);
                }
            }
            CodecTy::List => {
                if let Some(element) = element
                    && matches!(element.terminal(), CodecTy::Class | CodecTy::Shape)
                {
                    return Self::FillList {
                        contract,
                        index,
                        element: Some(element),
                    };
                }
            }
            _ => {}
        }
        Self::Value {
            lists: lists_of(contract),
            field: matches!(
                ty,
                CodecTy::Bool
                    | CodecTy::Int
                    | CodecTy::Uint
                    | CodecTy::Float
                    | CodecTy::Decimal
                    | CodecTy::Str
                    | CodecTy::Bytes
                    | CodecTy::ValueText
                    | CodecTy::Enum
            ),
        }
    }

    /// Where a value [`build`] reads here notes its lists.
    fn lists(self) -> Option<&'a Lists> {
        match self {
            Self::Fill(contract) | Self::FillList { contract, .. } => lists_of(contract),
            Self::Value { lists, .. } => lists,
        }
    }
}

/// The lists a read against `contract` notes: its [`Reading::Wire`]'s.
const fn lists_of<'a>(contract: Contract<'a>) -> Option<&'a Lists> {
    match contract.reading {
        Reading::Wire(lists) => Some(lists),
        Reading::Values => None,
    }
}

/// The value a scalar field reads from `number`. An integer literal outside
/// `int` is a `uint` up to `u64::MAX`, and its nearest `float` past that, so
/// [`scalar`] converts it for a `float` field, takes it for a `uint` field
/// that fits, and reports it as every other field's issue.
fn field_number(number: reader::Number) -> Value {
    match number {
        reader::Number::Int(value) => Value::int(value),
        reader::Number::Uint(value) => Value::uint(value),
        reader::Number::Float(value) => Value::float(value),
        reader::Number::Big { nearest, .. } => Value::float(nearest),
    }
}

/// One container [`fill`] has open.
enum Filling<'a> {
    /// An object `contract` fills, whose slots start at `base` on the
    /// decode's slot stack.
    Object {
        /// The class or shape the object fills.
        contract: Contract<'a>,
        /// Where its slots start.
        base: usize,
        /// Where the value after the last key goes.
        next: Next,
        /// The declared field the next key's search starts at: the one after
        /// the field matched last, so a document in declared order costs one
        /// compare per key.
        from: usize,
        /// The keys the contract does not declare, kept only to refuse a
        /// repeat, and made only once the first one appears.
        undeclared: Option<std::collections::HashSet<Box<str>>>,
    },
    /// A JSON list whose elements nest an object a contract fills.
    List {
        /// The contract whose field this list is, or whose objects it lists.
        contract: Contract<'a>,
        /// That field's index.
        index: usize,
        /// The element each position is read against, and `None` for an
        /// `array<T>` document.
        element: Option<&'a nvs_runtime::CodecElement>,
        /// What each element read.
        items: Vec<Found<'a>>,
    },
}

/// Where an open object's next value goes.
enum Next {
    /// Nowhere yet: the reader gives a key first.
    Key,
    /// The slot of the `n`th declared field.
    Field(usize),
    /// Nowhere: the key is not declared. The value is read in full, so every
    /// check on it is made, and then released.
    Undeclared(Box<str>),
}

/// Why [`fill`] stopped.
enum Halt {
    /// The text did not read: its syntax, its depth, a value it refuses, the
    /// request's memory limit or its deadline.
    Read(reader::Error),
    /// A build raised this fault, and the read stopped there. [`decode_as`]
    /// returns it.
    Built(Fault),
}

impl From<reader::Error> for Halt {
    fn from(why: reader::Error) -> Self {
        Self::Read(why)
    }
}

impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(why) => why.fmt(f),
            Self::Built(_) => f.write_str(BUILD_FAULT),
        }
    }
}

/// Whether the request can afford one more element in `items`, and the
/// vector's growth when it is full. The ask is in front of the push, and is
/// never zero.
fn affords_push<T>(items: &Vec<T>) -> bool {
    let grow = if items.len() == items.capacity() {
        items.capacity().max(4).saturating_mul(size_of::<T>())
    } else {
        0
    };
    nvs_runtime::budget::affords(size_of::<T>().saturating_add(grow))
}

/// The bytes the next insert into `set` allocates for the set itself: `0`
/// while it has room, and otherwise its whole new table
/// ([`nvs_runtime::budget::table_growth`]).
fn set_growth<T>(set: &std::collections::HashSet<T>) -> usize {
    nvs_runtime::budget::table_growth(set.len(), set.capacity(), size_of::<T>())
}

/// How many open levels [`Levels`] holds inline before it allocates.
const LEVELS_INLINE: usize = 4;

/// The containers a decode loop has open, innermost last, the first
/// [`LEVELS_INLINE`] held inline.
///
/// A request body seldom nests deeper than that, so its decode allocates
/// nothing for its open levels. Each level past them goes on `spill`.
/// [`build`] keeps an [`Open`] per level here, and [`fill`] a [`Filling`].
///
/// **What it spends:** [`LEVELS_INLINE`] levels on the decoding call's own
/// stack, and one on the heap per open level past them, freed with the call.
struct Levels<T> {
    /// The outermost open levels. The first `len` of them are `Some`.
    inline: [Option<T>; LEVELS_INLINE],
    /// How many levels are open, inline and spilled.
    len: usize,
    /// Every open level past the inline ones, innermost last.
    spill: Vec<T>,
}

impl<T> Levels<T> {
    /// No level open.
    const fn new() -> Self {
        Self {
            inline: [const { None }; LEVELS_INLINE],
            len: 0,
            spill: Vec::new(),
        }
    }

    /// The innermost open level.
    fn last(&self) -> Option<&T> {
        match self.len {
            0 => None,
            len if len > LEVELS_INLINE => self.spill.last(),
            len => self.inline[len - 1].as_ref(),
        }
    }

    /// The innermost open level, to change.
    fn last_mut(&mut self) -> Option<&mut T> {
        match self.len {
            0 => None,
            len if len > LEVELS_INLINE => self.spill.last_mut(),
            len => self.inline[len - 1].as_mut(),
        }
    }

    /// Closes the innermost open level, and returns it.
    fn pop(&mut self) -> Option<T> {
        let len = self.len.checked_sub(1)?;
        self.len = len;
        if len >= LEVELS_INLINE {
            self.spill.pop()
        } else {
            self.inline[len].take()
        }
    }

    /// Whether the request can afford one more open level. The ask is in
    /// front of the push, and is never zero.
    fn affords_push(&self) -> bool {
        if self.len < LEVELS_INLINE {
            nvs_runtime::budget::affords(size_of::<T>())
        } else {
            affords_push(&self.spill)
        }
    }

    /// Opens `level` inside the innermost open level.
    fn push(&mut self, level: T) {
        if self.len < LEVELS_INLINE {
            self.inline[self.len] = Some(level);
        } else {
            self.spill.push(level);
        }
        self.len += 1;
    }

    /// Every open level, outermost first.
    fn iter(&self) -> impl Iterator<Item = &T> {
        self.inline.iter().flatten().chain(&self.spill)
    }
}

/// Reads the one value `reader` gives next against `root`: `decodeAs`'s one
/// pass, on the caller's own stack at any depth.
///
/// A loop over the reader's events, which checks the grammar and the depth.
/// `frames` keeps the objects and lists a contract fills that are not closed
/// yet, and each growth is asked from the request's budget first. An object
/// is built at its closing brace ([`build_object`]), so a constructor runs on
/// the stack the call came in on. A value no contract fills is [`build`]'s.
/// A declared key is matched on its borrowed bytes, from the field after the
/// one matched last ([`declared`]), and only a key no field declares is
/// validated as text, since it is kept. Each value counts one
/// step of `deadline`'s poll. Every check [`build`] makes still applies, with
/// the same message, and a repeated key is refused once its value is read.
///
/// **What it spends:** one [`Filling`] per open level a contract fills, the
/// outermost few inline and the rest on the heap ([`Levels`]), and one boxed key
/// per undeclared key. Both are freed with the call.
/// On an error, dropping `frames` frees every list read so far, and the
/// slots stay on the builder until it drops.
fn fill<'a, S: reader::Source>(
    reader: &mut reader::Reader<S>,
    root: Target<'a>,
    builder: &mut Builder<'a>,
    deadline: Option<&Deadline>,
) -> Result<Found<'a>, Halt> {
    use reader::{Code, Event, Keyed};
    let mut frames = Levels::new();
    loop {
        let event = match reader.next_keyed()? {
            Some(Keyed::Event(event)) => event,
            Some(Keyed::Key(key)) => {
                let Some(Filling::Object {
                    contract,
                    next,
                    from,
                    ..
                }) = frames.last_mut()
                else {
                    // Unreachable: the reader gives a key only inside an
                    // object, and an object a contract does not fill is
                    // `build`'s.
                    return Err(reader.refuse(Code::KeyMustBeAString).into());
                };
                let bytes = key.bytes();
                if !nvs_runtime::budget::affords(size_of::<Value>().saturating_add(bytes.len())) {
                    // A key that is not text is refused first, as it is when
                    // a key is validated as it is read.
                    key.text()?;
                    return Err(reader.refuse(Code::OverMemory).into());
                }
                *next = match declared(contract.fields(), *from, bytes) {
                    Some(index) => {
                        *from = index + 1;
                        Next::Field(index)
                    }
                    None => Next::Undeclared(key.text()?.into()),
                };
                continue;
            }
            None => {
                // Unreachable: the reader refuses a text that ends inside a value.
                return Err(reader.refuse(Code::EofWhileParsingValue).into());
            }
        };
        let found = match event {
            Event::Key(_) => {
                // Unreachable: `next_keyed` gives a key as `Keyed::Key`.
                return Err(reader.refuse(Code::KeyMustBeAString).into());
            }
            Event::EndObject => {
                let Some(Filling::Object { contract, base, .. }) = frames.pop() else {
                    // Unreachable: the reader closes only what it opened.
                    return Err(reader.refuse(Code::TrailingCharacters).into());
                };
                build_object(builder, contract, base).map_err(|fault| {
                    fault.map_or_else(|| Halt::Read(reader.refuse(Code::OverMemory)), Halt::Built)
                })?
            }
            Event::EndArray => {
                let Some(Filling::List { items, .. }) = frames.pop() else {
                    // Unreachable: the reader closes only what it opened.
                    return Err(reader.refuse(Code::TrailingCharacters).into());
                };
                Found::List(items)
            }
            value => {
                if stopped(deadline) {
                    return Err(reader.refuse(Code::Stopped).into());
                }
                let target = match frames.last() {
                    None => root,
                    Some(Filling::Object { contract, next, .. }) => match next {
                        Next::Field(index) => {
                            let field = &contract.fields()[*index];
                            Target::typed(*contract, *index, field.ty, field.element.as_ref())
                        }
                        Next::Undeclared(_) => Target::Value {
                            lists: None,
                            field: false,
                        },
                        // Unreachable: the reader gives a member's key before
                        // its value.
                        Next::Key => return Err(reader.refuse(Code::KeyMustBeAString).into()),
                    },
                    Some(Filling::List {
                        contract,
                        index,
                        element,
                        ..
                    }) => match element {
                        None => Target::Fill(*contract),
                        Some(element) => {
                            Target::typed(*contract, *index, element.ty, element.element.as_deref())
                        }
                    },
                };
                match (target, value) {
                    (Target::Fill(contract), Event::StartObject) => {
                        // The object's slots go on the decode's stack, after
                        // its parent's.
                        let Some(base) = builder.open(contract.fields().len()) else {
                            return Err(reader.refuse(Code::OverMemory).into());
                        };
                        if !frames.affords_push() {
                            return Err(reader.refuse(Code::OverMemory).into());
                        }
                        frames.push(Filling::Object {
                            contract,
                            base,
                            next: Next::Key,
                            from: 0,
                            undeclared: None,
                        });
                        continue;
                    }
                    (
                        Target::FillList {
                            contract,
                            index,
                            element,
                        },
                        Event::StartArray,
                    ) => {
                        if !frames.affords_push() {
                            return Err(reader.refuse(Code::OverMemory).into());
                        }
                        frames.push(Filling::List {
                            contract,
                            index,
                            element,
                            items: Vec::new(),
                        });
                        continue;
                    }
                    (target, Event::StartArray | Event::StartObject) => {
                        let list = matches!(value, Event::StartArray);
                        Found::Value(build_open(reader, list, target.lists(), deadline)?)
                    }
                    (Target::Value { field: true, .. }, Event::Number(number)) => {
                        Found::Value(field_number(number))
                    }
                    (_, scalar) => {
                        Found::Value(scalar_of(scalar).map_err(|code| reader.refuse(code))?)
                    }
                }
            }
        };
        let Some(top) = frames.last_mut() else {
            return Ok(found);
        };
        match top {
            Filling::List { items, .. } => {
                // On the refusal, dropping `found` releases what it read.
                if !affords_push(items) {
                    return Err(reader.refuse(Code::OverMemory).into());
                }
                items.push(found);
            }
            Filling::Object {
                contract,
                base,
                next,
                undeclared,
                ..
            } => match std::mem::replace(next, Next::Key) {
                Next::Field(index) => {
                    // Each object has one slot per field. On the refusal,
                    // dropping `found` releases what it read.
                    if fill_slot(&mut builder.slots[*base + index], found) {
                        let key = contract.fields()[index].key.as_str();
                        return Err(reader.refuse(Code::repeated(key)).into());
                    }
                }
                Next::Undeclared(key) => {
                    // No field takes it. Its lists were not noted, because
                    // `Lists` is keyed by address and this release frees that
                    // address for an array the read builds later.
                    drop(found);
                    let seen = undeclared.get_or_insert_with(std::collections::HashSet::new);
                    if seen.contains(&key) {
                        return Err(reader.refuse(Code::repeated(&key)).into());
                    }
                    // The entry, and the set's growth when it is full, are
                    // asked for in front of the insert that allocates them.
                    if !nvs_runtime::budget::affords(
                        size_of::<Box<str>>()
                            .saturating_add(key.len())
                            .saturating_add(set_growth(seen)),
                    ) {
                        return Err(reader.refuse(Code::OverMemory).into());
                    }
                    seen.insert(key);
                }
                // Unreachable: the reader gives a member's key before its
                // value. Dropping `found` releases it.
                Next::Key => return Err(reader.refuse(Code::KeyMustBeAString).into()),
            },
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The keys [`declared`] has compared on this thread, for the test that
    /// holds a document in declared order to one compare per key.
    static KEYS_COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The index of the field of `fields` whose key is `key`, compared as bytes.
///
/// The search starts at `from` and wraps, so a document that keeps the
/// declared order costs one compare per key. A class has few fields, so no
/// table is built. Two fields never share a key, so the start does not change
/// which field matches.
fn declared(fields: &[nvs_runtime::CodecField], from: usize, key: &[u8]) -> Option<usize> {
    let count = fields.len();
    let from = if from >= count { 0 } else { from };
    (from..count).chain(0..from).find(|&index| {
        #[cfg(test)]
        KEYS_COMPARED.with(|compared| compared.set(compared.get() + 1));
        fields[index].key.as_bytes() == key
    })
}

#[cfg(test)]
thread_local! {
    /// The constructors [`constructor_of`] has looked up on this thread, for
    /// the test that holds a whole decode to one lookup per class.
    static CONSTRUCTORS_FOUND: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The constructor of `class`, which [`nvs_runtime::construct_found`] runs.
///
/// # Safety
///
/// As [`decode_as`]'s.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn constructor_of(
    class: *const nvs_runtime::ClassDesc,
) -> Result<nvs_runtime::Constructor, Fault> {
    #[cfg(test)]
    CONSTRUCTORS_FOUND.with(|found| found.set(found.get() + 1));
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    unsafe {
        nvs_runtime::constructor_of(class)
    }
}

/// Writes `found` into `slot`, or returns `true` where the slot is filled
/// already, which is a key written twice. On `true`, `found` is released.
fn fill_slot<'a>(slot: &mut Option<Found<'a>>, found: Found<'a>) -> bool {
    if slot.is_some() {
        return true;
    }
    *slot = Some(found);
    false
}

/// The decode's state [`fill`] builds with: the context and the slot stack.
///
/// One per typed decode.
///
/// **What it spends:** the slot stack, `size_of::<Option<Found>>()` per field
/// of the objects open on it at once, the arrays [`Builder::close`] keeps, and
/// its [`Spares`]. All are freed when the decode returns.
struct Builder<'a> {
    /// The context a constructor runs with. [`decode_as`] takes it back
    /// once the read has ended.
    ctx: &'a mut nvs_runtime::Ctx,
    /// The field values of every object the read is inside,
    /// each object's slots after its parent's, one per field.
    slots: Vec<Option<Found<'a>>>,
    /// Each array a closed object's slots held. They live until the decode
    /// returns, because [`Lists`] knows a JSON list by its address, and a freed
    /// address may be given to an array the read builds later.
    kept: Vec<Found<'a>>,
    /// Each class's constructor and the argument vectors, reused from object
    /// to object.
    spares: Spares,
}

/// What [`Halt::Built`] prints. [`decode_as`] returns the fault itself, so no
/// program sees it.
///
/// A fault a build raised stops the read, so it wins over a parse error later
/// in the text, and constructors run in document order: of two that throw,
/// the first in the document is the one thrown. A constructor may also run
/// before a later part of the document fails to parse. Every instance built
/// is then freed, and the `ParseError` and its message are the ones a
/// tree-first decode would give.
const BUILD_FAULT: &str = "the decode stopped at a fault its build raised";

impl<'a> Builder<'a> {
    /// A builder over `ctx`, with an empty slot stack.
    const fn new(ctx: &'a mut nvs_runtime::Ctx) -> Self {
        Self {
            ctx,
            slots: Vec::new(),
            kept: Vec::new(),
            spares: Spares::new(),
        }
    }

    /// Pushes `count` empty slots, and returns where they start. `None` where
    /// the request cannot afford them. The ask is in front of the push, and is
    /// never zero.
    fn open(&mut self, count: usize) -> Option<usize> {
        let base = self.slots.len();
        let wanted = base.saturating_add(count);
        let grow = if wanted > self.slots.capacity() {
            wanted
                .max(self.slots.capacity().saturating_mul(2))
                .max(4)
                .saturating_mul(size_of::<Option<Found<'_>>>())
        } else {
            0
        };
        let ask = size_of::<Option<Found<'_>>>()
            .saturating_mul(count.max(1))
            .saturating_add(grow);
        if !nvs_runtime::budget::affords(ask) {
            return None;
        }
        self.slots.resize_with(wanted, || None);
        Some(base)
    }

    /// Pops the slots from `base` on. A value that is an array, there or in a
    /// list a slot holds, moves to [`Builder::kept`], and every other value is
    /// released. `false` where the request cannot afford the place an array
    /// needs.
    ///
    /// Every contract keeps its arrays, even one with no property that
    /// declares an array: a mistyped document puts a generic array in any
    /// slot, by writing `[1]` or `{}` for an `int`. Freeing it here would free
    /// its address for a later array, which [`Lists`] would then call a JSON
    /// list, so a later issue could name "a list" where the document had an
    /// object.
    fn close(&mut self, base: usize) -> bool {
        let Self { slots, kept, .. } = self;
        slots
            .drain(base..)
            .flatten()
            .all(|found| keep_arrays(kept, found))
    }
}

/// Moves `found` to `kept` where it is an array, and each array in it where
/// it is a list. Every other value is released. `false` where the request
/// cannot afford the place an array needs.
///
/// A list nests only as deep as its field's declared element chain, so the
/// recursion's depth is the program's and never the document's.
fn keep_arrays<'a>(kept: &mut Vec<Found<'a>>, mut found: Found<'a>) -> bool {
    if let Found::List(items) = &mut found {
        return std::mem::take(items)
            .into_iter()
            .all(|item| keep_arrays(kept, item));
    }
    if !matches!(&found, Found::Value(value) if value.array_ptr().is_some()) {
        return true;
    }
    if !affords_push(kept) {
        return false;
    }
    kept.push(found);
    true
}

/// Builds the object whose field values are on the slot stack from `base` on,
/// at its closing brace, and pops its slots.
///
/// The build is [`decode_fields`], so every check and every message is the
/// walk's. A field that nests an object or a list of them already holds what
/// its own closing brace built, and [`taken`] takes it from there. Its issues
/// are kept in a [`Found::Failed`], so the enclosing object reports them in the
/// walk's order.
///
/// # Errors
///
/// The fault a build raised, or `None` where the request cannot afford the
/// place an array needs.
fn build_object<'a>(
    builder: &mut Builder<'a>,
    contract: Contract<'a>,
    base: usize,
) -> Result<Found<'a>, Option<Fault>> {
    // [`decode_each`]'s check, in front of each object: an instance is several
    // allocations that ask nothing, so this stops the read at the crossing.
    // Two thread-local reads per object.
    if nvs_runtime::budget::over_ceiling() || nvs_runtime::budget::refused() {
        return Err(Some(builder.ctx.memory_breach().unwrap_or_else(|| {
            // no case can reach this: the read's own ask or the budget's
            // breach names the memory limit first.
            // `a_typed_decode_past_the_memory_limit_reports_the_limit` asserts it.
            Fault::fatal("the decoded document does not fit in the request's memory limit")
        })));
    }
    let open = &builder.slots[base..];
    #[expect(
        unsafe_code,
        reason = "the slots are not pushed, popped or written until `decode_fields` \
                  returns, and nothing it returns borrows them: a value it keeps has a \
                  reference of its own, and an issue borrows its key from the contract"
    )]
    let source: &'a [Option<Found<'a>>] =
        unsafe { std::slice::from_raw_parts(open.as_ptr(), open.len()) };
    #[expect(
        unsafe_code,
        reason = "the descriptor is the caller's or one `nvs-codegen` resolved out of the \
                  same class table, and the slots live across the call"
    )]
    let outcome = unsafe {
        decode_fields(
            builder.ctx,
            &mut builder.spares,
            contract,
            Object::Slots(source),
        )
    };
    let found = match outcome {
        Ok(value) => Found::Built(value),
        Err(DecodeFailure::Issues(issues)) => Found::Failed(issues),
        Err(DecodeFailure::Fault(fault)) => return Err(Some(fault)),
    };
    if !builder.close(base) {
        return Err(None);
    }
    Ok(found)
}

/// Reads one whole document against `contract`, refusing anything after it,
/// on the caller's own stack.
///
/// `list` reads an `array<T>` document, whose elements are each an object of
/// `contract`. The contract's reading is [`Reading::Wire`], and its lists are
/// where the read notes each JSON list [`build`] builds.
fn read_against<'a>(
    text: &str,
    max: u32,
    contract: Contract<'a>,
    list: bool,
    builder: &mut Builder<'a>,
    deadline: Option<&Deadline>,
) -> Result<Found<'a>, Halt> {
    let mut reader = reader::Reader::new(reader::Text(text.as_bytes()), max);
    let root = if list {
        Target::FillList {
            contract,
            index: 0,
            element: None,
        }
    } else {
        Target::Fill(contract)
    };
    let found = fill(&mut reader, root, builder, deadline)?;
    // The reader gives `None` only at the text's end, and refuses anything
    // but whitespace after the document. On an error, `found` drops here and
    // releases everything it read.
    reader.next()?;
    Ok(found)
}

/// The field list one decode walks and the class it fills: a class's own
/// derived codec, or the wire contract an inline shape was written as at the
/// call site.
///
/// One type rather than two decoders, because the two agree everywhere the
/// document is concerned — `rule:types/shape-type`'s structural type is the
/// same field list a `#[Json\Derive]` class carries, read off the type instead
/// of off a declaration. Three questions have two answers, and every one of
/// them is a caller of this:
///
/// * **Where the fields come from.** A shape class is keyed on its field names
///   alone, so `{ n: int }` and `{ n: string }` are one
///   [`nvs_runtime::ClassDesc`] and the per-field wire types live beside it in
///   a [`nvs_runtime::ShapeCodec`].
/// * **How the object is built** — [`build_shape`] against
///   [`nvs_runtime::construct`].
/// * **What an absent optional key and a `?T` mean** — [`decode_field`].
#[derive(Clone, Copy)]
struct Contract<'a> {
    /// The class an instance is made of, kept as the pointer the two builders
    /// take rather than only as the reference below.
    class: *const nvs_runtime::ClassDesc,
    /// That same descriptor, dereferenced once for every message and every
    /// field-count question under this walk.
    desc: &'a nvs_runtime::ClassDesc,
    /// The wire contract, where a call site wrote an inline shape — and `None`
    /// where it wrote a class name, which is the one bit everything above
    /// branches on.
    shape: Option<&'a nvs_runtime::ShapeCodec>,
    /// What the values under this walk are: [`scalar`]'s question, and
    /// whether an array is a JSON list ([`Contract::object_of`]).
    reading: Reading<'a>,
}

/// What the values one walk is handed already are — the second axis
/// [`Contract`] carries, and the only one [`scalar`] reads.
///
/// A JSON document arrives *typed*: `1` is a number and `"1"` is a string,
/// because the wire spelled them apart, so a `"1"` reaching an `int` field is
/// a document that disagrees with the class it claims to be. A form, a query
/// string and an array a program built arrive as whatever is in them — every
/// value of a query string is text, and a field declaring `int` is asking for
/// `rule:types/conversion`'s `string → int` row rather than for a wire type
/// that was never there.
///
/// So the two doors differ in one place and share everything else: the field
/// list, the presence column, the nesting, and — the reason this is one walk
/// rather than two — the issue list a failure arrives as, which is what a
/// program catches. Nothing new enters the conversion table for either;
/// [`Values`] applies the rows `nvs_runtime::to_int` and its two siblings
/// already answer for `$mixed as int`.
///
/// [`Values`]: Reading::Values
#[derive(Clone, Copy)]
pub(crate) enum Reading<'a> {
    /// A JSON document's own types, matched exactly — `Core\Json::decodeAs`
    /// and `Core\Request::jsonAs`. It carries the arrays the parse built from
    /// a JSON list, so a list never decodes where an object is expected.
    Wire(&'a Lists),
    /// Loose values converted per field by `rule:types/conversion`'s table —
    /// `Core\Arr::shapeAs` and the request wrappers over it.
    Values,
}

impl<'a> Contract<'a> {
    /// The contract for `class`, read against `shape` where the call site wrote
    /// an inline shape rather than a class name.
    ///
    /// # Safety
    ///
    /// As [`decode_as`]'s: `class` must be live, and `shape` where it is
    /// `Some`. `nvs-codegen` defines the two beside each other and the compiled
    /// unit owns both for its life.
    #[expect(
        unsafe_code,
        reason = "the caller owes the liveness of two addresses no signature can express"
    )]
    unsafe fn new(
        class: *const nvs_runtime::ClassDesc,
        shape: Option<*const nvs_runtime::ShapeCodec>,
    ) -> Self {
        #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
        let desc = unsafe { &*class };
        #[expect(unsafe_code, reason = "the caller guarantees the contract is live")]
        let shape = shape.map(|codec| unsafe { &*codec });
        Self {
            class,
            desc,
            shape,
            reading: Reading::Values,
        }
    }

    /// The same contract over values of `reading`.
    ///
    /// Set here rather than in [`Contract::new`] because [`check_codec`] asks
    /// only what the *declaration* says, and a parameter it never reads on the
    /// call every door already makes would be one more thing to get right for
    /// nothing.
    const fn over(self, reading: Reading<'a>) -> Self {
        Self {
            class: self.class,
            desc: self.desc,
            shape: self.shape,
            reading,
        }
    }

    /// `value`'s array, where it is one a class decodes from. Under
    /// [`Reading::Wire`] an array the document wrote as a JSON list is not:
    /// `[1]` and `{"0": 1}` have the same entries, and only the second is an
    /// object.
    fn object_of(&self, value: Value) -> Option<*mut nvs_runtime::ArrayHeader> {
        match self.reading {
            Reading::Wire(lists) if lists.holds(value) => None,
            _ => value.array_ptr(),
        }
    }

    /// `value`'s array, where it is one a list decodes from. Under
    /// [`Reading::Wire`] that is an array the document wrote as a JSON list,
    /// and never a JSON object.
    fn list_of(&self, value: Value) -> Option<*mut nvs_runtime::ArrayHeader> {
        match self.reading {
            Reading::Wire(lists) if !lists.holds(value) => None,
            _ => value.array_ptr(),
        }
    }

    /// What `value` is, for an issue's "found" half: [`describe`], with an
    /// array named as the JSON list or the JSON object the document wrote
    /// where the reading knows which.
    fn describe(&self, value: Value) -> &'static str {
        match self.reading {
            Reading::Wire(lists) if value.array_ptr().is_some() => {
                if lists.holds(value) {
                    "a list"
                } else {
                    "an object"
                }
            }
            _ => describe(value),
        }
    }

    /// Every field this decode walks, in the order the class lays its slots
    /// out.
    fn fields(&self) -> &'a [nvs_runtime::CodecField] {
        match self.shape {
            Some(codec) => codec.fields(),
            None => self.desc.codec(),
        }
    }

    /// The descriptor the `index`th field decodes into, or `None` where that
    /// field names no class — [`nvs_runtime::ClassDesc::codec_class`] and
    /// [`nvs_runtime::ShapeCodec::class`] being one question asked of two
    /// tables.
    fn class_at(&self, index: usize) -> Option<*const nvs_runtime::ClassDesc> {
        match self.shape {
            Some(codec) => codec.class(index),
            None => self.desc.codec_class(index),
        }
    }

    /// The contract the `index`th field decodes against, or `None` where that
    /// field names no inline shape — [`Self::class_at`]'s question asked of the
    /// same two tables for the second pointer a `CodecTy::Shape` needs, which
    /// `nvs_runtime::CodecTy::Shape`'s own docs say why it needs.
    fn shape_at(&self, index: usize) -> Option<*const nvs_runtime::ShapeCodec> {
        match self.shape {
            Some(codec) => codec.shape(index),
            None => self.desc.codec_shape(index),
        }
    }

    /// How many positions the walk fills: a shape's own field count, since it
    /// writes slots, and a derived class's declared constructor arity.
    fn arity(&self) -> usize {
        match self.shape {
            Some(codec) => codec.fields().len(),
            None => self.desc.ctor_arity(),
        }
    }

    /// The class's rendered name, which is what a message names — `$shape{n}`
    /// for a shape, since that label is the only name it has.
    fn name(&self) -> &'a str {
        self.desc.name()
    }

    /// The descriptor an instance is made of.
    const fn class(&self) -> *const nvs_runtime::ClassDesc {
        self.class
    }

    /// Whether an inline shape's contract is what this walks.
    const fn is_shape(&self) -> bool {
        self.shape.is_some()
    }

    /// Whether the class wrote [`DECODE`] itself, which is the door a decode
    /// takes instead of the field list —
    /// `rule:core-classes/derive-generates-what-is-missing`'s "only the half
    /// the class does not write", read at the one place the two doors part.
    ///
    /// Asked of a class only: an inline shape is a wire contract and has no
    /// declaration a member could have been written on. Asked of the *whole*
    /// chain, [`nvs_runtime::ClassDesc::method`] answering with the nearest
    /// ancestor's body where the class declares no override, so a class
    /// inheriting the member is decoded through it and builds itself —
    /// `call_static_on` fills the called class, which is what `static` means
    /// in the return the member declares.
    fn writes_decoder(&self) -> bool {
        self.shape.is_none() && self.desc.method(DECODE).is_some()
    }
}

/// The questions `class` answers about itself before a document is read, for
/// `member`.
///
/// Split out of [`decode_as`] because a caller that reads the document itself
/// still owes them, and owes them in this order: `Core\Request::jsonAs` asks
/// here before it claims the request body, so a class that could never have
/// been built refuses without spending a reading on it.
///
/// A class that wrote [`DECODE`] itself answers none of them: that member is
/// the decoder, so there is no field list under this call to have questions
/// about, and [`hand_written`] is where the value goes instead.
///
/// # Safety
///
/// As [`decode_as`]'s.
///
/// # Errors
///
/// `LogicError` where `class` carries no codec at all — neither a derived field
/// list nor a written [`DECODE`] — which is a defect in the program.
/// `nvs_types::derive`'s `check_json_sites` says the same thing as `E0821`
/// while compiling, so what is left here is the backstop for a descriptor built
/// by hand, which no call site named.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(crate) unsafe fn check_codec(
    class: *const nvs_runtime::ClassDesc,
    shape: Option<*const nvs_runtime::ShapeCodec>,
    member: &str,
) -> Result<(), Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor and the contract are live"
    )]
    let contract = unsafe { Contract::new(class, shape) };
    if contract.writes_decoder() {
        return Ok(());
    }
    let fields = contract.fields();
    // Asked of a class only. An inline shape *is* a wire contract — there is no
    // declaration it could have opted in on and nothing for this to send the
    // reader to write, which is why the message names the two spellings a
    // declaration has.
    if fields.is_empty() && !contract.is_shape() {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{member}(): `{}` has no JSON codec — a class participates by \
                 carrying `#[Json\\Derive]` or by writing `{DECODE}` itself",
                contract.name()
            ),
        ));
    }
    // Checked before the document is even read: an undecoded field is a
    // declared type `rule:core-classes/derive-property-list`'s reachable test
    // already refused, not something the input did, so it is an engine fault
    // rather than an issue in a list a program shows a user.
    if let Some(field) = fields.iter().find(|field| {
        undecoded(field.ty)
            || field
                .element
                .as_ref()
                .is_some_and(|element| element.any(undecoded))
    }) {
        // Unreachable from source: `E0756` refuses the class first.
        return Err(Fault::fatal(format!(
            "internal error: {member}(): the type of `{}`'s `{}` property has no JSON form. \
             The compiler should have rejected this class, so this is a bug in Novis",
            contract.name(),
            field.key
        )));
    }
    Ok(())
}

/// Whether a wire type is one no JSON document can carry — written once so
/// [`decode_as`]'s pre-check and [`decode_field`]'s own arm cannot come to hold
/// different rosters.
///
/// Neither is reachable from a program `nvs_types::derive` accepted: an
/// `Opaque` is a declared type its reachable test refuses outright, and a
/// `bytes` is on the roster for completeness, `rule:types/bytes` giving it no
/// JSON spelling at all. So both are a backstop against a descriptor built by
/// hand rather than a decoder this crate still owes.
const fn undecoded(ty: CodecTy) -> bool {
    matches!(ty, CodecTy::Opaque | CodecTy::Bytes)
}

/// The decoding half of `Core\Json\Codec` —
/// `static fromJson(mixed $value): static`. `nvs_types::derive` owns the
/// spelling as the half a `#[Json\Derive]` generates where the class does not
/// write it, and `E0757` refuses an attribute on a class that wrote both.
const DECODE: &str = "fromJson";

/// The other door out of [`decode_object`]: the value handed to the [`DECODE`]
/// the class wrote itself, and whatever that member built is the instance.
///
/// **The value goes over as it arrived.** The member is declared over `mixed`,
/// so a document this door reads is not required to be a JSON object the way a
/// field walk's is — what a `"1.2"` or a `[1, 2]` means to the class is the
/// class's own business. The reference is borrowed rather than owned:
/// [`nvs_runtime::call_static_on`] retains every argument it passes, so the
/// callee's reference is its own and the reader that owns this one still
/// releases it.
///
/// # Safety
///
/// As [`decode_as`]'s, and `value` must be a reference this frame's caller
/// keeps alive across the call.
///
/// # Errors
///
/// [`Fault::Pending`] where the member itself threw, and a fatal where the
/// descriptor answered [`DECODE`] at [`Contract::writes_decoder`] and not at
/// the call, which is one method table read two ways.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn hand_written(
    ctx: &mut nvs_runtime::Ctx,
    contract: Contract<'_>,
    value: Value,
    member: &str,
) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller vouched for the descriptor, and the value is a \
                  reference that caller holds across this call"
    )]
    let (desc, called) = unsafe {
        let desc = &*contract.class();
        takes_a_document(desc, member)?;
        let called = nvs_runtime::call_static_on(ctx, contract.class(), DECODE, &[value])?;
        (desc, called)
    };
    if let Some(built) = called {
        return crate::instance::built_as(built, desc, DECODE);
    }
    // Unreachable from source with no diagnostic to name: `None` is the answer
    // for a class with no such method, and [`Contract::writes_decoder`] read
    // that same method table one condition earlier to reach this door at all.
    Err(Fault::fatal(format!(
        "internal error: `{}` answers `{DECODE}` where `{member}` asked its class table and \
         not where it called",
        contract.name()
    )))
}

/// Checks that the [`DECODE`] of `desc` declares its parameter `mixed`.
///
/// The document comes from outside. `mixed` is the one type whose text the
/// checker keeps `tainted`, so a `string` parameter would give the member that
/// text as plain (`rule:core-classes/derive-generates-what-is-missing`).
///
/// # Errors
///
/// A `LogicError` that names the method and `member`.
fn takes_a_document(desc: &ClassDesc, member: &str) -> Result<(), Fault> {
    let Some(written) = desc
        .method_row(DECODE)
        .and_then(|row| row.param_types.first())
    else {
        return Ok(());
    };
    if matches!(written.as_str(), "mixed" | "tainted mixed") {
        return Ok(());
    }
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "`{member}` calls `{}::{DECODE}`, whose parameter must be `mixed`. It is `{written}`",
            desc.name()
        ),
    ))
}

/// One instance of `class` out of a document already read into arrays — or,
/// for `list`, one per element of it.
///
/// The door for a caller that holds the document's values already.
/// `Core\Arr::shapeAs` and the request wrappers over it are handed arrays a
/// program or a form built. [`decode_as`] and [`read_as`] read their text
/// against the class itself ([`fill`]), and come here only for a class that
/// wrote [`DECODE`], whose member is handed the document as it arrived. The
/// caller owes [`check_codec`] first.
///
/// `document` is transferred: this releases it whichever branch ran and whether
/// or not it failed.
///
/// `reading` is what the values in it already are — [`Reading`] owns the one
/// place the two answers differ, and every door but `Core\Arr::shapeAs` and
/// its wrappers is a [`Reading::Wire`] one.
///
/// # Safety
///
/// As [`decode_as`]'s. The caller also owns one reference to `document` and
/// gives it away: this releases it on every path, and the caller never does.
/// Another owner may have a reference of its own, as the program has to the
/// array it gives `Core\Arr::shapeAs`.
///
/// # Errors
///
/// `ParseError` where the document is not the shape `class` decodes from, or
/// its fields are not what the class declared.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(crate) unsafe fn hydrate(
    ctx: &mut nvs_runtime::Ctx,
    class: *const nvs_runtime::ClassDesc,
    shape: Option<*const nvs_runtime::ShapeCodec>,
    document: Value,
    list: bool,
    reading: Reading<'_>,
    member: &str,
) -> Result<Value, Fault> {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor and the contract are live"
    )]
    let contract = unsafe { Contract::new(class, shape) }.over(reading);
    #[expect(
        unsafe_code,
        reason = "the same live descriptor the caller vouched for, and this frame \
                  keeps its reference to `document` until the release below: \
                  nothing between the two returns early"
    )]
    let decoded = unsafe {
        let mut spares = Spares::new();
        if list {
            decode_each(ctx, &mut spares, contract, Seen::Value(document), member)
        } else {
            decode_object(
                ctx,
                &mut spares,
                contract,
                Seen::Value(document),
                None,
                member,
            )
        }
    };
    // Released here whichever branch ran and whether or not it failed: every
    // value either half kept out of the document was retained on its way past,
    // so this frees exactly what nothing else holds.
    #[expect(
        unsafe_code,
        reason = "this frame owns the one reference the caller gave it, and \
                  releases it here alone"
    )]
    drop(unsafe { OwnedValue::from_raw(document) });
    decoded
}

// ============================================================================
// The `secret` values of a recorded body
// ============================================================================

/// What replaces a `secret` value in a recorded JSON body: the JSON string `"[redacted]"`.
pub(crate) const REDACTED_JSON: &[u8] = b"\"[redacted]\"";

/// What replaces a `secret` value in a recorded urlencoded form: `[redacted]`, percent-encoded.
pub(crate) const REDACTED_FORM: &[u8] = b"%5Bredacted%5D";

use nvs_runtime::spool::SECRETS_MAX;

/// How deep [`secret_spans`] walks a document. A deeper one is withheld whole.
const SECRET_DEPTH: u32 = 128;

/// The byte ranges of `text` whose values land in a `secret` property when `class` decodes it,
/// for `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`.
///
/// `None` where they cannot be found and `class` can reach a `secret` property, and the caller
/// then withholds the whole body: `text` is `None` because the body is not UTF-8 or was not read
/// whole, it is not one JSON document, it nests deeper than [`SECRET_DEPTH`], it reaches a class
/// that writes its own decoder, or it has more than [`SECRETS_MAX`] such values.
///
/// The walk follows the document and the field list together, as the decoder does, and it runs
/// whether or not the decode succeeds, since the bytes are recorded either way. A value under a
/// key written twice is replaced both times. **What it spends:** one read of the document, and
/// one [`Walked`] per open level the walk reads against a contract, at most [`SECRET_DEPTH`],
/// freed with the call. The ranges take at most 128 KiB. Only a body the spool records is read, which is `development`.
///
/// # Safety
///
/// As [`decode_as`]'s: `class` must be live, and `shape` where it is `Some`.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(crate) unsafe fn secret_spans(
    class: *const nvs_runtime::ClassDesc,
    shape: Option<*const nvs_runtime::ShapeCodec>,
    text: Option<&str>,
) -> Option<Vec<std::ops::Range<usize>>> {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor and the contract are live"
    )]
    let contract = unsafe { Contract::new(class, shape) };
    let found = text.and_then(|text| {
        if text.trim().is_empty() {
            return Some(Vec::new());
        }
        secret_values(contract, text)
    });
    found.or_else(|| (!reaches_secret(contract)).then(Vec::new))
}

/// The byte ranges of the urlencoded `form` whose values land in a `secret` property when
/// `formFieldsAs` reads it as `class`, or `queryParametersAs` a query string, under the `{name}` option `name`. [`secret_spans`]'s twin for a
/// form, and `None` for the same reason.
///
/// A multipart body passes no `form`, and neither does a form that is not UTF-8 or was not read
/// whole: its values are not found here, so it is `None` where `class` can reach a `secret`
/// property at all. It is `None` too for a form with more than [`SECRETS_MAX`] such values, or
/// with a name whose decoded copy the memory limit refuses.
///
/// # Safety
///
/// As [`secret_spans`]'.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
pub(crate) unsafe fn secret_form_spans(
    class: *const nvs_runtime::ClassDesc,
    shape: Option<*const nvs_runtime::ShapeCodec>,
    form: Option<&str>,
    name: Option<&[u8]>,
    list: bool,
) -> Option<Vec<std::ops::Range<usize>>> {
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the descriptor and the contract are live"
    )]
    let contract = unsafe { Contract::new(class, shape) };
    let Some(form) = form else {
        return (!reaches_secret(contract)).then(Vec::new);
    };
    let mut spans = Vec::new();
    for (span, written) in crate::uri::form_pairs(form) {
        let decoded = crate::uri::decoded_name(written)?;
        let mut steps = crate::uri::name_steps(&decoded).peekable();
        if let Some(name) = name
            && steps.next() != Some(Some(name))
        {
            continue;
        }
        if list {
            skip_indexes(&mut steps);
        }
        if lands_secret(contract, steps) {
            add_secret(&mut spans, span)?;
        }
    }
    Some(spans)
}

/// Adds `span` to `spans`, or gives `None` where they are [`SECRETS_MAX`] already.
fn add_secret(spans: &mut Vec<std::ops::Range<usize>>, span: std::ops::Range<usize>) -> Option<()> {
    (spans.len() < SECRETS_MAX).then(|| spans.push(span))
}

/// One container [`secret_values`] reads against a contract.
#[derive(Clone, Copy)]
struct Walked<'a> {
    /// The contract an object is read against, or each element of a list.
    contract: Contract<'a>,
    /// Whether the document wrote a list.
    list: bool,
}

/// Where [`secret_values`] puts the next value the reader starts.
#[derive(Clone, Copy)]
enum Lands<'a> {
    /// Read against this contract.
    In(Contract<'a>),
    /// A `secret` property takes it, so its bytes are a span.
    Secret,
    /// Nothing reads it.
    Nowhere,
}

/// [`secret_spans`]' walk over the document `text`, read against `contract`, in one loop over
/// [`reader::Reader`]'s events. `None` where `text` is not one document, nests deeper than
/// [`SECRET_DEPTH`], reaches a class that writes its own decoder and can reach a `secret`
/// property, or has more than [`SECRETS_MAX`] values of one.
fn secret_values(contract: Contract<'_>, text: &str) -> Option<Vec<std::ops::Range<usize>>> {
    use reader::Event;
    let mut reader = reader::Reader::new(reader::Text(text.as_bytes()), SECRET_DEPTH + 1);
    let mut spans = Vec::new();
    let mut open: Vec<Walked<'_>> = Vec::new();
    let mut lands = Lands::In(contract);
    while let Some(event) = reader.next().ok()? {
        match event {
            Event::Key(key) => {
                let object = open.last()?.contract;
                lands = Lands::Nowhere;
                for (index, field) in object.fields().iter().enumerate() {
                    if field.key != key {
                        continue;
                    }
                    if object.desc.field_is_secret(field.slot) {
                        lands = Lands::Secret;
                        break;
                    }
                    if let (Lands::Nowhere, Some(nested)) = (lands, nested(object, index)) {
                        lands = Lands::In(nested);
                    }
                }
                continue;
            }
            Event::EndArray | Event::EndObject => {
                open.pop();
            }
            Event::StartArray | Event::StartObject => {
                let list = event == Event::StartArray;
                match lands {
                    Lands::In(contract) if list || !contract.writes_decoder() => {
                        open.push(Walked { contract, list });
                    }
                    Lands::In(contract) if reaches_secret(contract) => return None,
                    Lands::In(_) | Lands::Nowhere => skip_value(&mut reader)?,
                    Lands::Secret => {
                        let start = reader.start();
                        skip_value(&mut reader)?;
                        add_secret(&mut spans, start..reader.end())?;
                    }
                }
            }
            Event::Null | Event::Bool(_) | Event::Number(_) | Event::Str(_) => {
                if let Lands::Secret = lands {
                    add_secret(&mut spans, reader.start()..reader.end())?;
                }
            }
        }
        // The next value is a list's next element, or waits for its key.
        lands = match open.last() {
            Some(walked) if walked.list => Lands::In(walked.contract),
            _ => Lands::Nowhere,
        };
    }
    Some(spans)
}

/// Reads the rest of the container whose start `reader` gave last, to its end.
fn skip_value<S: reader::Source>(reader: &mut reader::Reader<S>) -> Option<()> {
    use reader::Event;
    let mut depth = 1_usize;
    while depth > 0 {
        match reader.next().ok()?? {
            Event::StartArray | Event::StartObject => depth += 1,
            Event::EndArray | Event::EndObject => depth -= 1,
            _ => {}
        }
    }
    Some(())
}

/// Whether the value a form parameter's `steps` place lands in a `secret` property of
/// `contract`, or inside a class that writes its own decoder and can reach one.
fn lands_secret<'s>(
    mut contract: Contract<'_>,
    mut steps: std::iter::Peekable<impl Iterator<Item = Option<&'s [u8]>>>,
) -> bool {
    loop {
        if contract.writes_decoder() {
            return reaches_secret(contract);
        }
        let Some(Some(key)) = steps.next() else {
            return false;
        };
        let fields = contract.fields();
        let Some(index) = fields.iter().position(|field| field.key.as_bytes() == key) else {
            return false;
        };
        if contract.desc.field_is_secret(fields[index].slot) {
            return true;
        }
        let Some(next) = nested(contract, index) else {
            return false;
        };
        if fields[index].ty == CodecTy::List {
            skip_indexes(&mut steps);
        }
        contract = next;
    }
}

/// Skips the steps that index a list: `[]` and a number.
fn skip_indexes<'s>(steps: &mut std::iter::Peekable<impl Iterator<Item = Option<&'s [u8]>>>) {
    while steps
        .next_if(|step| {
            step.is_none_or(|key| !key.is_empty() && key.iter().all(u8::is_ascii_digit))
        })
        .is_some()
    {}
}

/// Whether `contract`, or a class or shape its fields reach, has a `secret` property.
fn reaches_secret(contract: Contract<'_>) -> bool {
    let mut seen = Vec::new();
    let mut ahead = vec![contract];
    while let Some(contract) = ahead.pop() {
        let at = (contract.class(), contract.shape.map(std::ptr::from_ref));
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        if contract.desc.has_secret_field() {
            return true;
        }
        ahead.extend((0..contract.fields().len()).filter_map(|index| nested(contract, index)));
    }
    false
}

/// The contract the `index`th field of `contract` is read against, where it names a class or a
/// shape.
fn nested<'a>(contract: Contract<'a>, index: usize) -> Option<Contract<'a>> {
    let class = contract.class_at(index)?;
    #[expect(
        unsafe_code,
        reason = "the descriptor and the shape's contract that `nvs-codegen` resolved \
                  for this field are the compiled unit's, live as the outer ones are"
    )]
    Some(unsafe { Contract::new(class, contract.shape_at(index)) })
}

/// `rule:core-classes/derive-property-list`'s decode run once per element: a JSON array in, one instance of
/// `class` per element out, in the document's own order.
///
/// An element that is not an object, or a field that does not match, refuses
/// the **whole** list rather than the element — a partial `array<T>` would be
/// a shorter list than the document held, which is a lie no caller can see.
///
/// **The refusal stops at the first bad element**, so the issue list is one
/// element's fields with that element's position on each path. `rule:core-classes/derive-reports-every-field`
/// accumulates *within* an object because a class's field count is a bound the
/// program wrote; a list's length is a bound the document wrote, and a decode
/// of untrusted input that reported an issue per element would do work in
/// proportion to what an attacker sent.
///
/// # Safety
///
/// As [`decode_as`]'s, and `document` must be a reference this frame's caller
/// keeps alive across the call.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_each<'a>(
    ctx: &mut nvs_runtime::Ctx,
    spares: &mut Spares,
    contract: Contract<'a>,
    document: Seen<'a>,
    member: &str,
) -> Result<Value, Fault> {
    let refusal = || {
        let message = format!(
            "{member}(): an `array<{}>` decodes from a JSON array",
            contract.name()
        );
        crate::issue::parse_error("", message)
    };
    let source = match document {
        Seen::List(items) => Sequence::Read(items),
        Seen::Value(found) => match contract.list_of(found) {
            Some(ptr) => Sequence::Array {
                found,
                items: crate::arr::borrowed(ptr),
            },
            None => return Err(refusal()),
        },
        Seen::Built(_) | Seen::Failed(_) => {
            return Err(misread(contract, None));
        }
    };
    // Sized once, so the list is never copied into a doubled backing. The
    // allocation asks the request's budget, as every growth of an array does.
    let mut decoded = NvsArray::with_capacity(source.count());
    for index in 0..source.count() {
        // Each instance is several allocations that ask nothing, and a list
        // of them reaches no poll, so this stops the walk at the crossing
        // rather than one whole list later. Two thread-local reads per row.
        // The breach is read before `decoded` is freed, so it names the
        // reading the request reached.
        if nvs_runtime::budget::over_ceiling() || nvs_runtime::budget::refused() {
            return Err(ctx.memory_breach().unwrap_or_else(|| {
                Fault::fatal(format!(
                    "{member}: the decoded list does not fit in the request's memory limit"
                ))
            }));
        }
        // A position that is not there is an object arriving at a list
        // decode: `{"a": 1}` has a count of one and no index 0. A wire decode
        // has already refused every JSON object above, and this test is what
        // tells an array a program built from a list.
        let element = source.at(index).ok_or_else(refusal)?;
        // Dropping `decoded` on the way out releases every instance already
        // built, which is what the early return owes.
        #[expect(
            unsafe_code,
            reason = "the same live descriptor, and the document's own element"
        )]
        let value = unsafe { decode_object(ctx, spares, contract, element, Some(index), member)? };
        decoded.append(value);
    }
    Ok(Value::array(decoded))
}

/// `rule:core-classes/derive-reports-every-field`'s decode of one
/// object: every field read into a local, **every** failure accumulated, and
/// the constructor run only if none was.
///
/// `at` is the element's position when this object came out of a list, and is
/// the whole of what a list adds to `rule:core-classes/derive-reports-every-field`'s issue paths — `2.name` rather than
/// `name`.
///
/// # Safety
///
/// As [`decode_as`]'s, and `document` must be a reference this frame's caller
/// keeps alive across the call.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_object<'a>(
    ctx: &mut nvs_runtime::Ctx,
    spares: &mut Spares,
    contract: Contract<'a>,
    document: Seen<'a>,
    at: Option<usize>,
    member: &str,
) -> Result<Value, Fault> {
    // `rule:core-classes/derive-generates-what-is-missing`'s written half,
    // asked before the object test below because that test is the field walk's
    // question: [`DECODE`] takes a `mixed`, and a list decode reaches here once
    // per element, so each element goes over on its own.
    if contract.writes_decoder() {
        let Seen::Value(document) = document else {
            return Err(misread(contract, None));
        };
        #[expect(
            unsafe_code,
            reason = "the same live descriptor, and the caller's own reference \
                      to the value"
        )]
        return unsafe { hand_written(ctx, contract, document, member) };
    }
    // An object the parse already built is taken as it is, issues and all.
    #[expect(
        unsafe_code,
        reason = "the same live descriptor, and a borrow of the document's own object"
    )]
    let outcome = match taken(document) {
        Some(outcome) => outcome,
        None => unsafe { decode_document(ctx, spares, contract, document, at, member)? },
    };
    match outcome {
        Ok(value) => Ok(value),
        Err(DecodeFailure::Fault(fault)) => Err(fault),
        Err(DecodeFailure::Issues(issues)) => {
            let count = if issues.last().is_some_and(|issue| issue.more) {
                format!("more than {MAX_ISSUES}")
            } else {
                issues.len().to_string()
            };
            // Each path is rendered once, here, with the list position this
            // object came from as its outermost segment. The document chooses
            // how deep a path is, so the texts are asked for first: each path
            // as it is rendered, and the error's own copy of it and of the
            // message.
            let issues: Vec<Issue<'_>> = match at {
                Some(index) => issues
                    .into_iter()
                    .map(|issue| issue.under(Segment::At(index)))
                    .collect(),
                None => issues,
            };
            let texts = issues.iter().fold(0_usize, |sum, issue| {
                sum.saturating_add(issue.rendered_len().saturating_mul(2))
                    .saturating_add(issue.message.len())
                    .saturating_add(size_of::<(String, String)>())
            });
            nvs_runtime::affordable(Some(texts), member)?;
            let rendered: Vec<(String, String)> = issues
                .into_iter()
                .map(|issue| (issue.render(), issue.message))
                .collect();
            Err(crate::issue::parse_errors(
                format!(
                    "{member}(): {count} value(s) of `{}` did not match",
                    contract.name()
                ),
                rendered
                    .iter()
                    .map(|(path, message)| (path.as_str(), message.as_str())),
            ))
        }
    }
}

/// [`decode_object`]'s build of an object the parse did not build: the
/// object found, and its fields decoded. The outer `Err` is a fault that ends
/// the decode, and the inner result is [`decode_fields`]'s.
///
/// # Safety
///
/// As [`decode_object`]'s.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_document<'a>(
    ctx: &mut nvs_runtime::Ctx,
    spares: &mut Spares,
    contract: Contract<'a>,
    document: Seen<'a>,
    at: Option<usize>,
    member: &str,
) -> Result<Result<Value, DecodeFailure<'a>>, Fault> {
    let found = match document {
        Seen::Value(document) => contract
            .object_of(document)
            .map(|ptr| Object::Array(crate::arr::borrowed(ptr))),
        Seen::List(_) | Seen::Built(_) | Seen::Failed(_) => {
            return Err(misread(contract, None));
        }
    };
    let Some(source) = found else {
        let message = match at {
            None => format!(
                "{member}(): a `{}` decodes from a JSON object",
                contract.name()
            ),
            Some(index) => format!(
                "{member}(): element {index} is not a JSON object, and a `{}` \
                 decodes from one",
                contract.name()
            ),
        };
        let path = at.map(|index| index.to_string()).unwrap_or_default();
        return Err(crate::issue::parse_error(&path, message));
    };

    #[expect(
        unsafe_code,
        reason = "the same live descriptor, and a borrow of the document's own object"
    )]
    Ok(unsafe { decode_fields(ctx, spares, contract, source) })
}

/// How one field, or one whole nested object, failed.
///
/// The two are not the same failure: `rule:core-classes/derive-reports-every-field` **accumulates** issues
/// across an object's fields, so a nested object's issues have to travel back
/// up and join the enclosing object's list rather than throwing where they were
/// found — while a [`Fault`] is the decoder admitting a gap of its own and ends
/// the decode wherever it happens.
enum DecodeFailure<'a> {
    /// `rule:core-classes/derive-reports-every-field` issues, each with its
    /// path relative to the value that failed.
    Issues(Vec<Issue<'a>>),
    /// A fault that ends the whole decode — an engine gap, never the
    /// document's doing.
    Fault(Fault),
}

/// One step of an issue's path: a field's wire key, or a list position.
#[derive(Clone, Copy)]
enum Segment<'a> {
    /// A field's key, borrowed from the contract the frame reads against.
    Key(&'a str),
    /// A position in a list.
    At(usize),
}

/// One `rule:core-classes/derive-reports-every-field` issue on its way up the
/// walk.
///
/// `path` is innermost first and relative to the value whose outcome carries
/// the issue: a field's own failure has an empty path, and each frame it passes
/// on the way up pushes the segment that frame reached it through
/// ([`Fields::place`], [`Positions::receive`]). So an issue at depth d costs d
/// pushes, every key is borrowed from the contract rather than copied, and no
/// frame holds a path of its own. [`decode_object`] renders each path once.
#[derive(Clone)]
struct Issue<'a> {
    /// The segments, innermost first.
    path: Vec<Segment<'a>>,
    /// What failed.
    message: String,
    /// This is the last line of a list [`gather`] ended: it says more issues
    /// follow, and its path is always the root's.
    more: bool,
}

/// The most issues one typed decode lists. A list of a million bad elements
/// would otherwise hold a million issues, each a path and a message, which a
/// body of a few megabytes buys. The 65th ends the list, so a decode holds at
/// most `MAX_ISSUES` issues and one closing line per frame it is in.
const MAX_ISSUES: usize = 64;

/// What [`gather`] did with the issues it was given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gathered {
    /// Every issue was kept, and the frame reads on.
    Open,
    /// The list is full or the budget refused an issue: the frame stops
    /// reading and gives its issues to its caller.
    Ended,
}

/// Adds `more` to `issues`, up to [`MAX_ISSUES`].
///
/// Each issue is asked from the request's budget before it is kept. A refusal
/// has already recorded the breach, so the list ends there with nothing more
/// allocated, and the request's next poll ends it. The first issue past the
/// bound, or a closing line a nested frame already wrote, ends the list with
/// one closing line of its own.
fn gather<'a>(issues: &mut Vec<Issue<'a>>, more: impl IntoIterator<Item = Issue<'a>>) -> Gathered {
    for issue in more {
        if issue.more || issues.len() >= MAX_ISSUES {
            if !nvs_runtime::budget::affords(size_of::<Issue<'_>>().saturating_mul(2)) {
                return Gathered::Ended;
            }
            issues.push(Issue::more());
            return Gathered::Ended;
        }
        let ask = size_of::<Issue<'_>>()
            .saturating_add(issue.message.len())
            .saturating_add(issue.path.len().saturating_mul(size_of::<Segment<'_>>()));
        if !nvs_runtime::budget::affords(ask) {
            return Gathered::Ended;
        }
        issues.push(issue);
    }
    Gathered::Open
}

impl<'a> Issue<'a> {
    /// An issue about the value itself, with an empty path.
    const fn here(message: String) -> Self {
        Self {
            path: Vec::new(),
            message,
            more: false,
        }
    }

    /// The line that ends a list [`gather`] stopped at [`MAX_ISSUES`].
    fn more() -> Self {
        Self {
            path: Vec::new(),
            message: format!(
                "More values did not match. Only the first {MAX_ISSUES} problems are listed."
            ),
            more: true,
        }
    }

    /// The same issue, one segment further out. The closing line keeps the
    /// root's path.
    fn under(mut self, segment: Segment<'a>) -> Self {
        if !self.more {
            self.path.push(segment);
        }
        self
    }

    /// The bytes of [`Self::render`]'s path: each segment, and a dot between two.
    fn rendered_len(&self) -> usize {
        let segments = self.path.iter().fold(0_usize, |sum, segment| {
            sum.saturating_add(match segment {
                Segment::Key(key) => key.len(),
                Segment::At(index) => index.checked_ilog10().map_or(1, |tens| tens as usize + 1),
            })
        });
        segments.saturating_add(self.path.len().saturating_sub(1))
    }

    /// The dotted path `rule:core-classes/derive-reports-every-field` names:
    /// `name` at the top, `2.name` inside a list's third element and
    /// `2.address.city` inside that element's nested `address`. An issue about
    /// the root itself renders as `""`.
    fn render(&self) -> String {
        use std::fmt::Write as _;
        let mut path = String::with_capacity(self.rendered_len());
        for (step, segment) in self.path.iter().rev().enumerate() {
            if step > 0 {
                path.push('.');
            }
            match segment {
                Segment::Key(key) => path.push_str(key),
                Segment::At(index) => {
                    let _ = write!(path, "{index}");
                }
            }
        }
        path
    }
}

/// One object's fields decoded into the positions that fill them, and the
/// instance built — `rule:core-classes/derive-reports-every-field`'s
/// accumulate-then-construct, over an object whose JSON shape a caller has
/// already checked.
///
/// A position is a constructor parameter under a class contract and a field
/// slot under a shape's, which is the whole of what [`build_shape`] is for: the
/// accumulation is one vector either way, and only the last statement knows
/// which door it goes out of.
///
/// Each issue's path is relative to this object, as [`Issue`] says.
///
/// The objects and lists nested under this one are built by [`walk`], on
/// frames it keeps on the heap, so this call takes the same native stack
/// however deep the document is.
///
/// # Safety
///
/// As [`decode_as`]'s, and `source` must be a borrow the caller keeps alive
/// across the call.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_fields<'a>(
    ctx: &mut nvs_runtime::Ctx,
    spares: &mut Spares,
    contract: Contract<'a>,
    source: Object<'a>,
) -> Result<Value, DecodeFailure<'a>> {
    #[expect(
        unsafe_code,
        reason = "the caller's descriptor, and a borrow the caller keeps alive"
    )]
    unsafe {
        walk(ctx, spares, Build::Fields(Fields::new(contract, source)))
    }
}

/// What one step of [`walk`] gives: a frame for a nested object or list to
/// step into, or the finished value of the object, list or field it read.
enum Step<'a> {
    /// A nested object or list, whose value the frame that pushed it waits for.
    Enter(Build<'a>),
    /// The value, or how it failed.
    Done(Result<Value, DecodeFailure<'a>>),
}

/// One frame of [`walk`]: an object or a list the document nests, part read.
enum Build<'a> {
    /// An object, read against a class's or a shape's field list.
    Fields(Fields<'a>),
    /// An array, read against a list field's element.
    Positions(Positions<'a>),
}

// What § *The walk carries its own stack* says one level of the build walk
// costs, kept true.
const _: () = assert!(std::mem::size_of::<Build<'static>>() <= 128);

/// The build walk: [`decode_fields`]'s object and every object and list nested
/// under it, built on a `Vec` of frames rather than on native ones — the
/// encoder's own shape, which § *The walk carries its own stack* describes.
///
/// Each turn resumes the innermost frame, handing it the value of the child it
/// stepped into, if there was one. The frame then reads fields or positions
/// until one nests, and pushes the frame for it, or until it has read them
/// all, and is popped with its value. So an object's constructor runs once
/// every field is a value, in the same order the native recursion ran them, and
/// this function's native stack is one turn deep at any depth. The parse's
/// `maximumDepth` is what bounds how many frames a JSON document pushes.
///
/// A [`DecodeFailure::Fault`] passes up through every frame unchanged, and each
/// frame popped on the way releases what it had built.
///
/// # Safety
///
/// As [`decode_fields`]'s, for the root frame's descriptor and its borrow.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn walk<'a>(
    ctx: &mut nvs_runtime::Ctx,
    spares: &mut Spares,
    root: Build<'a>,
) -> Result<Value, DecodeFailure<'a>> {
    // The innermost frame is held apart from its ancestors, so the root
    // finishing is the one way out of the loop.
    let mut ancestors: Vec<Build<'a>> = Vec::new();
    let mut top = root;
    let mut finished = None;
    loop {
        #[expect(
            unsafe_code,
            reason = "every frame's descriptor is the caller's or one `nvs-codegen` \
                      resolved out of the same class table, and every borrow is of \
                      the document the caller keeps alive"
        )]
        let step = unsafe {
            match &mut top {
                Build::Fields(fields) => fields.resume(ctx, spares, finished.take()),
                Build::Positions(positions) => positions.resume(ctx, finished.take()),
            }
        };
        match step {
            Step::Enter(frame) => ancestors.push(std::mem::replace(&mut top, frame)),
            // Replacing `top` drops the finished frame, which releases
            // whatever it still owns.
            Step::Done(outcome) => match ancestors.pop() {
                Some(parent) => {
                    top = parent;
                    finished = Some(outcome);
                }
                None => return outcome,
            },
        }
    }
}

/// One object [`walk`] is inside: the fields read so far, in the positions
/// they fill, and the issues they raised.
struct Fields<'a> {
    /// The class or shape the object builds.
    contract: Contract<'a>,
    /// The document's object. It is borrowed, because the caller of the walk
    /// keeps the whole document alive across it.
    source: Object<'a>,
    /// The index of the next field to read.
    next: usize,
    /// One owned reference per position filled, and `null` in the others,
    /// after the receiver's place. Empty until the first resume takes a
    /// vector from [`Spares`].
    args: Vec<Value>,
    /// Which positions a field has filled.
    filled: Filled,
    /// `rule:core-classes/derive-reports-every-field`'s accumulation, each
    /// path relative to this object.
    issues: Vec<Issue<'a>>,
}

impl Drop for Fields<'_> {
    // A frame popped by a fault or by its issues still owns every value it
    // read, and a finished one has handed them all over already.
    fn drop(&mut self) {
        release_all(&self.args);
    }
}

impl<'a> Fields<'a> {
    /// A frame for `source`, with no field read yet.
    fn new(contract: Contract<'a>, source: Object<'a>) -> Self {
        let arity = contract.arity();
        Self {
            contract,
            source,
            next: 0,
            args: Vec::new(),
            filled: Filled::new(arity),
            issues: Vec::new(),
        }
    }

    /// Reads fields until one nests or none is left — `finished` being the
    /// value of the nested field this frame stepped into last.
    ///
    /// # Safety
    ///
    /// As [`walk`]'s.
    #[expect(
        unsafe_code,
        reason = "the caller owes the liveness of a descriptor no signature can express"
    )]
    unsafe fn resume(
        &mut self,
        ctx: &mut nvs_runtime::Ctx,
        spares: &mut Spares,
        finished: Option<Result<Value, DecodeFailure<'a>>>,
    ) -> Step<'a> {
        if self.args.is_empty() {
            // The receiver's place first, so the constructor takes this
            // vector as its slots and no second one is built.
            self.args = spares.args(self.contract.arity().saturating_add(1));
        }
        if let Some(outcome) = finished {
            // The child is the field read last. Its presence was answered
            // before the step into it, so what comes back is a conversion.
            let index = self.next.saturating_sub(1);
            if let Err(fault) = self.place(index, nullable(self.contract, index, outcome)) {
                return Step::Done(Err(fault));
            }
        }
        while self.next < self.contract.fields().len() {
            let index = self.next;
            self.next += 1;
            #[expect(
                unsafe_code,
                reason = "the descriptor is the caller's, and a nested field's is one \
                          `nvs-codegen` resolved out of the same class table. The \
                          walk's caller keeps the document that `source` borrows"
            )]
            let step = unsafe { decode_field(ctx, self.contract, index, &self.source) };
            match step {
                Step::Enter(frame) => return Step::Enter(frame),
                Step::Done(outcome) => {
                    if let Err(fault) = self.place(index, outcome) {
                        return Step::Done(Err(fault));
                    }
                }
            }
        }
        #[expect(unsafe_code, reason = "the same live descriptor")]
        Step::Done(unsafe { self.finish(ctx, spares) })
    }

    /// The `index`th field's value written into the position it fills, or its
    /// issues added to this object's. The error ends this object's read: a
    /// [`DecodeFailure::Fault`] ends the walk, and [`DecodeFailure::Issues`] is
    /// this object's list, which [`gather`] ended.
    fn place(
        &mut self,
        index: usize,
        outcome: Result<Value, DecodeFailure<'a>>,
    ) -> Result<(), DecodeFailure<'a>> {
        let contract = self.contract;
        let field = &contract.fields()[index];
        match outcome {
            Ok(value) => match field
                .param
                .filter(|at| at.saturating_add(1) < self.args.len())
            {
                Some(at) => {
                    self.args[at.saturating_add(1)] = value;
                    self.filled.set(at);
                    Ok(())
                }
                None => {
                    #[expect(
                        unsafe_code,
                        reason = "this frame owns one reference to this value, and the \
                                  argument vector that should take it has no room"
                    )]
                    drop(unsafe { OwnedValue::from_raw(value) });
                    // Unreachable from source with no diagnostic to name:
                    // `field.param` and the arity are two readings of one
                    // contract, both written while compiling the call site or
                    // the class, so a field naming a position it does not have
                    // is a generated table disagreeing with itself rather than
                    // anything a program can write.
                    Err(DecodeFailure::Fault(Fault::fatal(format!(
                        "internal error: `{}`'s `{}` field names position {:?} of {}",
                        contract.name(),
                        field.key,
                        field.param,
                        self.args.len().saturating_sub(1)
                    ))))
                }
            },
            // `rule:core-classes/derive-reports-every-field`'s accumulation, and
            // the one place a field's issues join this object's: each path is
            // relative to the field's value, so the field's key is its next
            // segment out.
            Err(DecodeFailure::Issues(nested)) => {
                let key = Segment::Key(field.key.as_str());
                match gather(
                    &mut self.issues,
                    nested.into_iter().map(|issue| issue.under(key)),
                ) {
                    Gathered::Open => Ok(()),
                    // The list is full: the object reads no more fields.
                    Gathered::Ended => Err(DecodeFailure::Issues(std::mem::take(&mut self.issues))),
                }
            }
            Err(fault @ DecodeFailure::Fault(_)) => Err(fault),
        }
    }

    /// The instance, built once every field has been read.
    ///
    /// # Safety
    ///
    /// As [`walk`]'s.
    #[expect(
        unsafe_code,
        reason = "the caller owes the liveness of a descriptor no signature can express"
    )]
    unsafe fn finish(
        &mut self,
        ctx: &mut nvs_runtime::Ctx,
        spares: &mut Spares,
    ) -> Result<Value, DecodeFailure<'a>> {
        if !self.issues.is_empty() {
            return Err(DecodeFailure::Issues(std::mem::take(&mut self.issues)));
        }
        // `rule:core-classes/derive-property-list`'s skipped field is the one shape
        // that leaves a position unfilled: a field the contract carries took its
        // own default above, and a property `skip: true` removed from the contract
        // leaves a parameter no field names, so there is no field here to read a
        // constant off. `nvs_types::derive`'s `check_json_sites` refuses a call
        // naming such a class while compiling, so this is unreachable from source
        // — `E0820` gets there first — and is the backstop for a descriptor built
        // by hand. Loud rather than passing `null`, which would be
        // right for `?T $x = null` and silently wrong for everything else. A shape
        // reaches this with every position filled, an absent optional key included:
        // what fills that one is the never-written marker.
        if let Some(index) = self.filled.first_unset(self.contract.arity()) {
            return Err(DecodeFailure::Fault(Fault::fatal(format!(
                "Core\\Json::decodeAs(): `{}`'s constructor parameter {index} is not a codec \
                 property, which `E0820` refuses at the call that names such a class",
                self.contract.name()
            ))));
        }
        if self.contract.is_shape() {
            let mut args = std::mem::take(&mut self.args);
            #[expect(
                unsafe_code,
                reason = "the same live descriptor, and every value is one this frame \
                          owns and hands over"
            )]
            let built = unsafe { build_shape(self.contract, &mut args, 1) };
            spares.give(args);
            return built;
        }
        // `rule:errors/on-limit`'s soft address, compared before each
        // constructor. The walk itself takes no native frame per level, but a
        // constructor is compiled code on the task's stack, so a decode entered
        // with little stack left throws here, where it can still be caught.
        if nvs_runtime::stack_pointer() < ctx.stack_bounds().0 {
            return Err(DecodeFailure::Fault(Fault::thrown_as(
                ThrownClass::Recursion,
                "the call stack is too deep",
            )));
        }
        let mut args = std::mem::take(&mut self.args);
        #[expect(unsafe_code, reason = "the same live descriptor")]
        let constructor = match unsafe { spares.constructor(self.contract.class()) } {
            Ok(constructor) => constructor,
            Err(fault) => {
                release_all(&args);
                return Err(DecodeFailure::Fault(fault));
            }
        };
        #[expect(
            unsafe_code,
            reason = "the same live descriptor and its constructor, and every argument \
                      is one this frame owns and hands over. `resume` made the vector \
                      one place longer than the constructor has parameters, and the \
                      receiver's place owns nothing"
        )]
        let built = unsafe {
            nvs_runtime::construct_found(ctx, self.contract.class(), constructor, &mut args)
        };
        // The constructor took every reference the vector held, so it goes
        // back empty for the next object.
        spares.give(args);
        built.map_err(DecodeFailure::Fault)
    }
}

/// What one decode reuses from object to object: each class's constructor,
/// found once, and the argument vectors of the objects already built.
///
/// One per decode, so a list of n objects of one class looks its constructor
/// up once and builds its argument vector once.
///
/// **What it spends:** one pair per class the decode builds, and one vector per
/// object open at once, each one place longer than its class's constructor has
/// parameters. The first [`LEVELS_INLINE`] pairs and spare vectors are held
/// inline ([`Levels`]), so a decode of a few classes allocates only the
/// vectors themselves. All are freed with the decode.
struct Spares {
    /// Each class the decode has built, with its constructor.
    constructors: Levels<(*const nvs_runtime::ClassDesc, nvs_runtime::Constructor)>,
    /// Argument vectors given back empty.
    args: Levels<Vec<Value>>,
}

impl Spares {
    /// Nothing found and nothing given back yet.
    const fn new() -> Self {
        Self {
            constructors: Levels::new(),
            args: Levels::new(),
        }
    }

    /// The constructor of `class`, looked up on the first object of that class.
    ///
    /// # Safety
    ///
    /// As [`decode_as`]'s.
    #[expect(
        unsafe_code,
        reason = "the caller owes the liveness of a descriptor no signature can express"
    )]
    unsafe fn constructor(
        &mut self,
        class: *const nvs_runtime::ClassDesc,
    ) -> Result<nvs_runtime::Constructor, Fault> {
        if let Some((_, found)) = self
            .constructors
            .iter()
            .find(|(known, _)| std::ptr::eq(*known, class))
        {
            return Ok(*found);
        }
        #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
        let found = unsafe { constructor_of(class) }?;
        self.constructors.push((class, found));
        Ok(found)
    }

    /// A vector of `len` `null`s, reused where one was given back.
    fn args(&mut self, len: usize) -> Vec<Value> {
        let mut args = self.args.pop().unwrap_or_default();
        // `Vec::resize` would grow an empty vector to four places at least,
        // and a class of fewer parameters needs only its own.
        args.reserve_exact(len.saturating_sub(args.len()));
        args.resize(len, Value::null());
        args
    }

    /// Keeps `args` for the next object. Its values are no longer this
    /// decode's to release.
    fn give(&mut self, mut args: Vec<Value>) {
        args.clear();
        self.args.push(args);
    }
}

/// Which constructor positions an object's fields have filled: one bit each
/// for a class of up to 64, and a vector only for a class with more.
enum Filled {
    /// Bit `n` is position `n`.
    Few(u64),
    /// One flag per position.
    Many(Vec<bool>),
}

impl Filled {
    /// No position filled, of `arity`.
    fn new(arity: usize) -> Self {
        if arity <= 64 {
            Self::Few(0)
        } else {
            Self::Many(vec![false; arity])
        }
    }

    /// Notes position `at` as filled. `at` is below the arity.
    fn set(&mut self, at: usize) {
        match self {
            Self::Few(bits) => {
                *bits |= 1_u64
                    .checked_shl(u32::try_from(at).unwrap_or(u32::MAX))
                    .unwrap_or(0)
            }
            Self::Many(flags) => {
                if let Some(flag) = flags.get_mut(at) {
                    *flag = true;
                }
            }
        }
    }

    /// The first of `arity` positions not filled, or `None` where every one is.
    fn first_unset(&self, arity: usize) -> Option<usize> {
        match self {
            Self::Few(bits) => {
                let all = u32::try_from(arity)
                    .ok()
                    .and_then(|arity| 1_u64.checked_shl(arity))
                    .map_or(u64::MAX, |past| past - 1);
                let missing = !*bits & all;
                (missing != 0).then(|| missing.trailing_zeros() as usize)
            }
            Self::Many(flags) => flags.iter().take(arity).position(|done| !done),
        }
    }
}

/// One array [`walk`] is inside, read against a list field's `element`: the
/// values built so far and the issues the positions raised.
struct Positions<'a> {
    /// The contract whose field this list is.
    contract: Contract<'a>,
    /// That field's index, which every label at every depth is read through.
    index: usize,
    /// The link of the field's element chain this array is read against.
    element: &'a nvs_runtime::CodecElement,
    /// The field's enum roster, where `element` is an enum.
    cases: Option<&'a EnumCases>,
    /// The array, borrowed as [`Fields::source`] is.
    source: Sequence<'a>,
    /// The next position to read.
    next: usize,
    /// The values built so far. Dropping it releases every one.
    decoded: NvsArray,
    /// Every bad position's issues, as [`Fields::issues`] are, each path
    /// relative to this array.
    issues: Vec<Issue<'a>>,
}

impl<'a> Positions<'a> {
    /// Reads positions until one nests or none is left — `finished` being the
    /// value of the nested position this frame stepped into last.
    ///
    /// # Safety
    ///
    /// As [`walk`]'s.
    #[expect(
        unsafe_code,
        reason = "the caller owes the liveness of a descriptor no signature can express"
    )]
    unsafe fn resume(
        &mut self,
        ctx: &mut nvs_runtime::Ctx,
        finished: Option<Result<Value, DecodeFailure<'a>>>,
    ) -> Step<'a> {
        if let Some(outcome) = finished
            && let Err(fault) = self.receive(outcome)
        {
            return Step::Done(Err(fault));
        }
        let contract = self.contract;
        let field = &contract.fields()[self.index];
        while self.next < self.source.count() {
            let at = self.next;
            self.next += 1;
            // A JSON object reads back as one `NvsArray` too, so a position that
            // is not there is `{"a": 1}` arriving where a list was declared —
            // `decode_each` tells the two apart the same way.
            let Some(item) = self.source.at(at) else {
                return Step::Done(Err(DecodeFailure::Issues(vec![Issue::here(format!(
                    "expected an array, found {}",
                    self.source.describe(contract)
                ))])));
            };
            // `array<?T>`'s element keeps a `null` as it is. Where the element
            // is not nullable, a `null` goes on below and is one issue under
            // its position, as any other wrong value is.
            if self.element.nullable
                && let Seen::Value(value) = item
                && value.tag() == Some(Tag::Null)
            {
                self.decoded.append(Value::null());
                continue;
            }
            // A nested object at a position, whichever of the two kinds it is: a
            // declared class and an inline shape are one walk over two tables, and
            // [`decode_element`] reads both out of the field's own index. Its
            // issues come back relative to the element, and [`Self::receive`]
            // adds the position.
            let nested = match self.element.ty {
                CodecTy::Class | CodecTy::Shape =>
                {
                    #[expect(
                        unsafe_code,
                        reason = "the element descriptor `nvs-codegen` resolved out of the \
                                  owner's own class table, and `item` is borrowed from the \
                                  document that the walk's caller keeps"
                    )]
                    Some(unsafe { decode_element(ctx, contract, self.index, item) })
                }
                CodecTy::List => Some(match self.element.element.as_deref() {
                    Some(inner) => decode_positions(contract, self.index, inner, item),
                    // Unreachable from source, as [`decode_list`]'s own missing
                    // element is: `nvs_types::derive` writes a `List` and the link
                    // under it in one expression.
                    None => Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
                        "internal error: `{}`'s `{}` field nests a list with no element wire type",
                        contract.name(),
                        field.key
                    ))))),
                }),
                _ => None,
            };
            match nested {
                Some(Step::Enter(frame)) => return Step::Enter(frame),
                Some(Step::Done(outcome)) => {
                    if let Err(fault) = self.receive(outcome) {
                        return Step::Done(Err(fault));
                    }
                }
                None => {
                    // The read builds a nested object or list only at a
                    // position whose element is one, so this is the document's
                    // own value.
                    let Seen::Value(item) = item else {
                        return Step::Done(Err(DecodeFailure::Fault(misread(
                            contract,
                            Some(&field.key),
                        ))));
                    };
                    #[expect(
                        unsafe_code,
                        reason = "the document owns this element for the length of the walk"
                    )]
                    let converted = unsafe {
                        scalar(
                            self.element.ty,
                            field.class.as_deref(),
                            self.cases,
                            item,
                            contract.reading,
                        )
                    };
                    // As [`decode_field`]'s tail: [`scalar`] answered with a
                    // reference of its own, and the document is released before
                    // the constructor runs.
                    let issue = match converted {
                        Some(value) => match outside(field, value) {
                            None => {
                                self.decoded.append(value);
                                None
                            }
                            Some(miss) => Some(Issue::here(miss)),
                        },
                        None => Some(Issue::here(format!(
                            "expected {}, found {}",
                            wanted_for(self.element.ty, field.class.as_deref()),
                            contract.describe(item)
                        ))),
                    };
                    if let Some(issue) = issue
                        && gather(&mut self.issues, [issue.under(Segment::At(at))])
                            == Gathered::Ended
                    {
                        return Step::Done(Err(DecodeFailure::Issues(std::mem::take(
                            &mut self.issues,
                        ))));
                    }
                }
            }
        }
        if !self.issues.is_empty() {
            return Step::Done(Err(DecodeFailure::Issues(std::mem::take(&mut self.issues))));
        }
        Step::Done(Ok(Value::array(std::mem::replace(
            &mut self.decoded,
            NvsArray::new(),
        ))))
    }

    /// A nested position's value appended, or its issues added to this
    /// array's under that position. The nested position is the one read last.
    /// The error ends this array's read: a [`DecodeFailure::Fault`] ends the
    /// walk, and [`DecodeFailure::Issues`] is this array's list, which
    /// [`gather`] ended.
    fn receive(
        &mut self,
        outcome: Result<Value, DecodeFailure<'a>>,
    ) -> Result<(), DecodeFailure<'a>> {
        match outcome {
            Ok(value) => self.decoded.append(value),
            Err(DecodeFailure::Issues(nested)) => {
                let at = Segment::At(self.next.saturating_sub(1));
                if gather(
                    &mut self.issues,
                    nested.into_iter().map(|issue| issue.under(at)),
                ) == Gathered::Ended
                {
                    return Err(DecodeFailure::Issues(std::mem::take(&mut self.issues)));
                }
            }
            Err(fault @ DecodeFailure::Fault(_)) => return Err(fault),
        }
        Ok(())
    }
}

/// One shape's decoded fields written into a fresh instance of its class — the
/// half a derived class gets by running its own constructor.
///
/// A shape class declares none: `rule:types/anonymous-object` gives an anonymous
/// object no constructor to write, so the class `nvs-ir` synthesizes lays its
/// slots out in the shape's sorted field-name order and every writer fills them
/// one at a time. That order is why a shape's
/// [`nvs_runtime::CodecField::param`] and `slot` are the same number, and why
/// [`decode_fields`] can accumulate into one vector for both doors.
///
/// `values` is transferred: every reference in it is written into the object or
/// released. Its first `skip` places are not positions: [`Fields`] keeps the
/// receiver's place there.
///
/// # Safety
///
/// As [`decode_as`]'s.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn build_shape<'a>(
    contract: Contract<'a>,
    values: &mut [Value],
    skip: usize,
) -> Result<Value, DecodeFailure<'a>> {
    #[expect(unsafe_code, reason = "the caller guarantees the descriptor is live")]
    let object = unsafe { NvsObj::new(contract.class()) };
    let values = values.get_mut(skip..).unwrap_or_default();
    for field in contract.fields() {
        // A shape class's slots are the sorted field names its contract was
        // built from, so a slot past the end is `nvs-ir`'s two halves
        // disagreeing about one written shape. Checked here rather than left
        // to `nvs_runtime::NvsObj::set_field`, whose answer is a panic and so
        // costs the process rather than the request. Unreachable from source,
        // with no diagnostic to name.
        let at = field.param.filter(|at| *at < values.len());
        let Some(at) = at.filter(|_| field.slot < object.field_count()) else {
            release_all(values);
            return Err(DecodeFailure::Fault(Fault::fatal(format!(
                "internal error: `{}`'s `{}` field names position {:?} and slot {} of {}",
                contract.name(),
                field.key,
                field.param,
                field.slot,
                object.field_count()
            ))));
        };
        // Left `null` behind so the release above frees each value exactly
        // once, whichever field a later failure stops at.
        let value = std::mem::replace(&mut values[at], Value::null());
        object.set_field(field.slot, value);
    }
    Ok(Value::object(object))
}

/// The `index`th field of `contract`, taken over, or how it failed.
///
/// `rule:core-api/required-optional-and-nullable`'s table, and which of its
/// rows are answered here is the one place the two contracts part.
///
/// A **class** gets every row a program can write. An absent key is that rule's
/// first column alone — `nvs_runtime::CodecField::required` carries it down
/// from the declaration — and an absent *optional* key is filled from
/// `nvs_runtime::CodecField::default`, the constant beside it, which is the
/// constructor parameter's own default carried here because this decoder is not
/// the call site that would otherwise emit it. The row left out is
/// `?T $x = null`, which no program can write: a written `= null` parameter
/// default is refused while checking (`nvs_types::defaults`).
///
/// A **shape** has no constructor and therefore no default to be missing, so
/// both columns are answered rather than deferred:
///
/// * **An absent optional key** answers the never-written marker
///   ([`nvs_runtime::Value::unset`]), which is the storage state
///   `rule:types/shape-type`'s "an absent key is that same rule's checked,
///   catchable throw" is read back out of. Writing `null` would instead make
///   `{ a?: int }` and `{ a: ?int }` — two types that intern apart — hold the same
///   thing.
/// * **A `?T` field is `expr as ?T`**, which answers `null` exactly where
///   `as T` would throw (`rule:expressions/nullable-conversion`), so a value
///   the wire type refuses is that `null` rather than an issue. Only the
///   *conversion* is answered that way: presence is the other column, kept
///   independent of the type, so a required `?T` whose key is missing still
///   fails.
///
/// Takes the contract and a position rather than the
/// [`nvs_runtime::CodecField`] alone because a nested field's class is
/// [`Contract::class_at`]'s answer, indexed the same way — the field itself
/// carries the label and never the descriptor.
///
/// # Safety
///
/// As [`decode_as`]'s, for the contract's own descriptor and for the nested one
/// it hands out. The caller keeps the document `source` borrows until the
/// call, and any frame it returns, is over.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_field<'a>(
    ctx: &mut nvs_runtime::Ctx,
    contract: Contract<'a>,
    index: usize,
    source: &Object<'a>,
) -> Step<'a> {
    let field = &contract.fields()[index];
    let issue = |why: String| Step::Done(Err(DecodeFailure::Issues(vec![Issue::here(why)])));
    let Some(found) = source.field(index, &field.key) else {
        // `nvs_runtime::CodecField::required` is what tells the two absences
        // apart, and this is the presence column alone: a required field fails
        // whatever its type admits.
        if field.required {
            return issue("required field missing".to_owned());
        }
        // An optional key is filled by the declaration that made it optional —
        // the constructor parameter's default, evaluated while compiling and
        // carried onto the field because this decoder is not a call site.
        if let Some(default) = &field.default {
            return Step::Done(Ok(default.materialize()));
        }
        if contract.is_shape() {
            return Step::Done(Ok(Value::unset()));
        }
        // A class field is optional exactly when its parameter declares a
        // default, and this is reached when that default arrived as no
        // constant: a position a `skip: true` left with no field to carry a
        // constant on, or a descriptor built by hand
        // rather than by `nvs_types::derive`.
        return issue(
            "optional field missing, and its constructor parameter carries no constant \
             to fill it with"
                .to_owned(),
        );
    };
    #[expect(
        unsafe_code,
        reason = "the contract's descriptor is the caller's, and a nested field's \
                  is one `nvs-codegen` resolved out of the same class table. The \
                  caller keeps the document that `found` is borrowed from"
    )]
    let converted = unsafe { convert_field(ctx, contract, index, found) };
    match converted {
        Step::Done(outcome) => Step::Done(nullable(contract, index, outcome)),
        // A nested object or list: [`Fields::resume`] applies [`nullable`] to
        // its value when [`walk`] hands it back.
        enter @ Step::Enter(_) => enter,
    }
}

/// The `as ?T` [`decode_field`] describes, applied to the outcome of the
/// `index`th field's conversion — a nested object's issue list included, since
/// what failed is the whole conversion and `as ?T` has one answer for that. A
/// `Fault` is the decoder admitting a gap of its own and is never a
/// conversion's answer, so it passes through untouched.
fn nullable<'a>(
    contract: Contract<'_>,
    index: usize,
    outcome: Result<Value, DecodeFailure<'a>>,
) -> Result<Value, DecodeFailure<'a>> {
    match outcome {
        Err(DecodeFailure::Issues(_))
            if contract.is_shape() && contract.fields()[index].nullable =>
        {
            Ok(Value::null())
        }
        outcome => outcome,
    }
}

/// The `index`th field's value converted, for a key the document carries —
/// [`decode_field`]'s second half.
///
/// Split from it so that the presence column is answered once, above, and every
/// path a *conversion* can fail on comes back through one place — which is what
/// lets a shape's `?T` field answer `null` without also swallowing an absent
/// key.
///
/// # Safety
///
/// As [`decode_field`]'s.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn convert_field<'a>(
    ctx: &mut nvs_runtime::Ctx,
    contract: Contract<'a>,
    index: usize,
    found: Seen<'a>,
) -> Step<'a> {
    let field = &contract.fields()[index];
    let issue = |why: String| Step::Done(Err(DecodeFailure::Issues(vec![Issue::here(why)])));
    if let Seen::Value(value) = found
        && value.tag() == Some(Tag::Null)
    {
        // `mixed` holds `null` as it holds any other JSON value, so its field
        // takes `null` without being written `?mixed`.
        if field.nullable || matches!(field.ty, CodecTy::Mixed) {
            return Step::Done(Ok(Value::null()));
        }
        return issue("null is not permitted".to_owned());
    }
    // The read builds a nested object or list only for the two arms that
    // return first below, so every scalar arm has the document's own value.
    let held = match found {
        Seen::Value(value) => Some(value),
        Seen::List(_) | Seen::Built(_) | Seen::Failed(_) => None,
    };
    let wrong_form = || {
        Step::Done(Err(DecodeFailure::Fault(misread(
            contract,
            Some(&field.key),
        ))))
    };
    let converted = match field.ty {
        // `rule:core-classes/derive-property-list`'s nested class and its inline
        // shape, both decoded by running a field list over this key's object —
        // which is why `rule:core-classes/derive-reports-every-field`'s paths are dotted in the first place. What differs
        // is only where that list is read from, which [`Contract`] answers.
        CodecTy::Class | CodecTy::Shape => {
            #[expect(
                unsafe_code,
                reason = "`nvs-codegen` resolved the descriptor and the shape's \
                          contract out of the unit the outer ones came from, so they \
                          live as long, and the caller keeps what `found` borrows"
            )]
            return unsafe { decode_nested(ctx, contract, index, found) };
        }
        // `rule:core-classes/derive-property-list`'s list field, decoded one element at a time under a
        // path this key extends — the second nesting `rule:core-classes/derive-reports-every-field`'s dotted path covers.
        CodecTy::List => return decode_list(contract, index, found),
        CodecTy::Mixed
        | CodecTy::Bool
        | CodecTy::Int
        | CodecTy::Uint
        | CodecTy::Float
        | CodecTy::Str
        | CodecTy::Decimal
        | CodecTy::ValueText => {
            let Some(found) = held else {
                return wrong_form();
            };
            #[expect(
                unsafe_code,
                reason = "the document owns this value for the length of this call"
            )]
            unsafe {
                scalar(
                    field.ty,
                    field.class.as_deref(),
                    None,
                    found,
                    contract.reading,
                )
            }
        }
        // `rule:core-classes/derive-property-list`'s enum field: the roster travels with the field and the
        // decode is a membership test over it, so this is a scalar with one
        // more thing in hand rather than a nesting of its own.
        CodecTy::Enum => {
            let cases = match cases_of(contract, field) {
                Ok(cases) => cases,
                Err(fault) => return Step::Done(Err(fault)),
            };
            let Some(found) = held else {
                return wrong_form();
            };
            #[expect(
                unsafe_code,
                reason = "the document owns this value for the length of this call"
            )]
            unsafe {
                scalar(field.ty, None, Some(cases), found, contract.reading)
            }
        }
        // Met only through a *nested* class, whose own fields [`decode_as`]'s
        // pre-check never saw — and unreachable from source even there: an
        // [`undecoded`] wire type is a declaration
        // `rule:core-classes/derive-property-list`'s reachable test refuses at
        // `E0756`, so it is an engine fault wherever it is met and never an
        // issue in a list a program shows a user.
        CodecTy::Opaque | CodecTy::Bytes => {
            return Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
                "internal error: Core\\Json::decodeAs(): the type of `{}`'s `{}` property has no \
                 JSON form. The compiler should have rejected this class, so this is a bug in Novis",
                contract.name(),
                field.key
            )))));
        }
    };
    let Some(value) = converted else {
        let Some(found) = held else {
            return wrong_form();
        };
        return issue(format!(
            "expected {}, found {}",
            wanted_for(field.ty, field.class.as_deref()),
            contract.describe(found)
        ));
    };
    // `rule:types/single-value-types`'s set of allowed values: the base type
    // is read, and then the value must be one of the set.
    if let Some(miss) = outside(field, value) {
        return issue(miss);
    }
    // [`scalar`] answered with a reference of its own, which is what the
    // object being built needs: the document is released before the
    // constructor runs.
    Step::Done(Ok(value))
}

/// The issue for `value` when `field` carries a set of allowed values and
/// `value` is not one of them, or `None` when it is (or there is no set).
///
/// On a miss the value is released here, because [`scalar`] handed over a
/// reference of its own and nothing else will hold it.
pub(crate) fn outside(field: &nvs_runtime::CodecField, value: Value) -> Option<String> {
    let allowed = field.allowed.as_ref()?;
    if allowed.admits(value) {
        return None;
    }
    let miss = allowed.miss(value);
    #[expect(
        unsafe_code,
        reason = "the value is the one reference `scalar` handed over, and the \
                  field it was read for no longer takes it"
    )]
    drop(unsafe { OwnedValue::from_raw(value) });
    Some(miss)
}

/// One field of a nested class decoded — `rule:core-classes/derive-property-list`'s "another class that
/// itself has a codec", run over the object this key holds.
///
/// The class is the compiler's answer and never the document's: the descriptor
/// comes out of [`Contract::class_at`], which `nvs-codegen` resolved from the
/// declared type. A decoder that read a class name out of the JSON would let
/// untrusted input choose which constructor runs.
///
/// What it nests into is a class's contract or an inline shape's, which are one
/// walk over two tables: a shape field's descriptor is the class an anonymous object of
/// those same field names builds, and the per-field wire types that label cannot
/// carry come from the [`nvs_runtime::ShapeCodec`] beside it
/// ([`Contract::shape_at`]).
///
/// # Safety
///
/// As [`decode_as`]'s, for the contract's own descriptor and for the one it
/// names at `index`. The caller keeps the document `found` is borrowed from.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_nested<'a>(
    ctx: &mut nvs_runtime::Ctx,
    contract: Contract<'a>,
    index: usize,
    found: Seen<'a>,
) -> Step<'a> {
    let field = &contract.fields()[index];
    let wrong_form = || {
        Step::Done(Err(DecodeFailure::Fault(misread(
            contract,
            Some(&field.key),
        ))))
    };
    let Some(class) = contract.class_at(index) else {
        // Unreachable from source: `nvs_types::derive` refused a field type
        // with no codec at the declaration, so a label with no descriptor is
        // `nvs-codegen`'s join disagreeing with the class table it built.
        return Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
            "internal error: `{}`'s `{}` field decodes into `{}`, which this unit's class \
             table has no descriptor for",
            contract.name(),
            field.key,
            field.class.as_deref().unwrap_or("<unnamed>")
        )))));
    };
    #[expect(
        unsafe_code,
        reason = "the descriptor and the shape's contract `nvs-codegen` resolved for \
                  this field are live"
    )]
    // The reading carries down: what the values are is a property of the door
    // the whole call came through, not of how deep the field sits.
    let nested = unsafe { Contract::new(class, contract.shape_at(index)) }.over(contract.reading);
    // A document is a tree, so the written half is a door at every level of it
    // and not only at the one the call site named: a field typed as a class
    // that wrote [`DECODE`] hands that member the value this key holds, whole.
    if nested.writes_decoder() {
        let Seen::Value(found) = found else {
            return wrong_form();
        };
        #[expect(
            unsafe_code,
            reason = "the resolved descriptor, and the document's own value"
        )]
        return Step::Done(
            unsafe { hand_written(ctx, nested, found, "Core\\Json::decodeAs") }
                .map_err(DecodeFailure::Fault),
        );
    }
    // Asked of a class only, on [`check_codec`]'s terms: an inline shape *is* a
    // wire contract, and `{}` is an empty one rather than a missing one. A
    // field typed as a class that took neither door is unreachable from source
    // — `E0756` refuses that declaration — so this is the backstop for a
    // descriptor built by hand.
    if nested.fields().is_empty() && !nested.is_shape() {
        return Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
            "Core\\Json::decodeAs(): `{}`'s `{}` field decodes into `{}`, which carries no \
             `#[Json\\Derive]` and declares no `{DECODE}`",
            contract.name(),
            field.key,
            nested.name()
        )))));
    }
    if let Some(outcome) = taken(found) {
        return Step::Done(outcome);
    }
    let found = match found {
        Seen::Value(found) => found,
        Seen::List(_) | Seen::Built(_) | Seen::Failed(_) => return wrong_form(),
    };
    let Some(ptr) = contract.object_of(found) else {
        return Step::Done(Err(DecodeFailure::Issues(vec![Issue::here(format!(
            "expected an object for `{}`, found {}",
            nested.name(),
            contract.describe(found)
        ))])));
    };
    Step::Enter(Build::Fields(Fields::new(
        nested,
        Object::Array(crate::arr::borrowed(ptr)),
    )))
}

/// One value read as a scalar wire type, or `None` when it is not one and
/// `reading` gives no row that makes it one.
///
/// Split out of [`decode_field`] because [`decode_list`] asks the same
/// question of every element, and a list whose elements converted by their own
/// rules would be a second answer to "what is an `int` here".
///
/// A [`CodecTy::Class`], a [`CodecTy::List`] and every [`undecoded`] wire type
/// are not scalars this reads and answer `None`; each has a caller that handles
/// it before reaching here.
///
/// `class` is [`nvs_runtime::CodecField::class`], and is read only for a
/// [`CodecTy::ValueText`], whose class picks its [`VALUE_TEXT`] row.
///
/// `cases` is [`nvs_runtime::CodecField::cases`], and is read only for a
/// [`CodecTy::Enum`] — the one wire type whose accepted values are a property
/// of the field rather than of the type. Both callers resolve it before
/// asking, so a `None` here is an already-diagnosed program and refuses.
///
/// **The answer is an owned reference.** A pass-through arm retains the
/// document's own value on the way out and a converting arm hands over the one
/// it built, so a caller adds the value to what it is assembling and never
/// asks which happened — which it could not answer anyway once
/// [`Reading::Values`]'s `→ string` row builds a string where the strict read
/// would have refused outright.
///
/// # Safety
///
/// `found` must be a reference the caller keeps alive across the call, since a
/// pass-through arm takes a second one to it.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of the value it borrowed from the document"
)]
unsafe fn scalar(
    ty: CodecTy,
    class: Option<&str>,
    cases: Option<&EnumCases>,
    found: Value,
    reading: Reading<'_>,
) -> Option<Value> {
    let coerce = matches!(reading, Reading::Values);
    let kept = match ty {
        // A `mixed` field is exactly as checked as `mixed` ever is (`rule:core-classes/derive-property-list`), so whatever the document held is the value.
        CodecTy::Mixed => Some(found),
        // No row of `rule:types/conversion` lands on `bool` — PHP's truthy
        // table is a *condition*'s answer and not a conversion's — so both
        // readings want the value to be one already. A `"1"` from a checkbox
        // is therefore a failed field and not a `true`, which is the whole
        // point of the table being closed.
        CodecTy::Bool => found.as_bool().map(Value::bool),
        CodecTy::Int if coerce => nvs_runtime::to_int(found).map(Value::int),
        CodecTy::Int => found.as_int().map(Value::int),
        CodecTy::Uint if coerce => nvs_runtime::to_uint(found).map(Value::uint),
        // A literal past `i64::MAX` arrives as a `uint` (`field_number`).
        CodecTy::Uint => found
            .as_uint()
            .or_else(|| found.as_int().and_then(|number| u64::try_from(number).ok()))
            .map(Value::uint),
        CodecTy::Float if coerce => nvs_runtime::to_float(found).map(Value::float),
        // A JSON `1` reaching a `float` field widens, which is the one place
        // Novis does that — `rule:types/conversion` has no int-to-float widening in the
        // language, but a wire format has one number type and refusing an
        // unfractional literal would make `1.0` and `1` different documents.
        // A literal past `i64::MAX` arrives as a `uint`, or as its nearest
        // `float`, which is infinite past `f64::MAX` and then the field's
        // issue (`field_number`).
        CodecTy::Float => found
            .as_float()
            .filter(|number| number.is_finite())
            .or_else(|| found.as_int().map(|number| number as f64))
            .or_else(|| found.as_uint().map(|number| number as f64))
            .map(Value::float),
        // `rule:types/conversion`'s "anything → `string`: total for scalars",
        // which is the one converting row that allocates. An array or an
        // object is not a scalar and needs `Stringable`, so both refuse here
        // rather than reaching for a method a value read out of a form has no
        // business having.
        CodecTy::Str if coerce && found.tag() != Some(Tag::Str) => {
            return nvs_runtime::value_to_string(found).ok();
        }
        CodecTy::Str => (found.tag() == Some(Tag::Str)).then_some(found),
        // A case is its backing integer under the enum tag
        // (`rule:enums/representation`), so a decode reads the integer, tests
        // it against the declared cases, and writes the tag. An integer
        // outside the roster is a bad document rather than a case this build
        // forgot.
        CodecTy::Enum => {
            let cases = cases?;
            // The backing value first and the membership test after, which is
            // `rule:types/conversion`'s "backing type / `mixed` → `EnumName`"
            // read in the order it is written. Under `Values` the backing
            // value is `"2"` as often as `2`, so the row that reaches it is
            // the same one an `int` field's is. Either reading takes a `uint`
            // as it is, which is how a `uint`-backed case that already is one
            // reaches `Core\Arr::shapeAs`.
            let number = match found.as_uint() {
                Some(number) => i128::from(number),
                None if coerce => i128::from(nvs_runtime::to_int(found)?),
                None => i128::from(found.as_int()?),
            };
            if cases.values.binary_search(&number).is_err() {
                return None;
            }
            // The tag a written `Role::Admin` carries, so a decoded case is
            // the same value and passes every reader that checks the tag: a
            // callable's enum parameter, `is`, a condition.
            return if cases.unsigned {
                u64::try_from(number).ok().map(Value::enum_uint)
            } else {
                i64::try_from(number).ok().map(Value::enum_int)
            };
        }
        // `rule:types/decimal`'s exactness is why the wire form is a **string**:
        // JSON has one number type, and a document's number is an `f64` by the
        // time this sees it, so a `decimal` spelled as a number could not be
        // read back as the value that was written. [`Encodable`] writes the
        // same spelling, so the two halves are one round trip. A `Values`
        // reading wants a string too — a form field is text — and a value that
        // already is a `decimal` passes through, which is the only way
        // `Core\Arr::shapeAs` meets one here at all.
        CodecTy::Decimal => match found.tag() {
            Some(Tag::Decimal) => Some(found),
            Some(Tag::Str) => found
                .as_text()
                .and_then(nvs_runtime::Decimal::parse)
                .map(Value::decimal),
            _ => None,
        },
        // A [`VALUE_TEXT`] class's wire form is its text, read by its row's
        // `read`, the reader its own class uses. The instance it builds owns
        // the one reference it was made with, so that arm returns rather than
        // reaching the retain below. An instance of the class the caller
        // already holds is a pass-through, which is the only way
        // `Core\Arr::shapeAs` meets the type.
        CodecTy::ValueText => {
            let row = value_text(class)?;
            match found.tag() {
                Some(Tag::Object) if crate::instance::is_instance(found, row.class) => Some(found),
                Some(Tag::Str) => return found.as_text().and_then(row.read),
                _ => None,
            }
        }
        CodecTy::Class | CodecTy::Shape | CodecTy::List | CodecTy::Opaque | CodecTy::Bytes => None,
    }?;
    // Every arm reaching here either passed the document's own value through
    // or built an unrefcounted scalar, and retaining the second is a no-op.
    // The two arms that allocate return
    // above, holding the one reference they made.
    #[expect(
        unsafe_code,
        reason = "the caller guarantees the document owns this value for the \
                  length of the call, so a second reference to it is sound"
    )]
    let kept = unsafe { OwnedValue::retained(kept) };
    Some(kept.into_raw())
}

/// The enum roster `field` carries, or the engine fault a missing one is.
///
/// Unreachable from source: `nvs_types::derive` writes the roster beside the
/// [`CodecTy::Enum`] in one expression, so an enum field without one is that
/// erasure disagreeing with itself — the same shape [`decode_list`] gives a
/// list with no element wire type.
fn cases_of<'a>(
    contract: Contract<'_>,
    field: &'a nvs_runtime::CodecField,
) -> Result<&'a EnumCases, DecodeFailure<'a>> {
    // Unreachable from source, as the doc comment above says: the roster is
    // written beside the `CodecTy::Enum` in one expression.
    field.cases.as_ref().ok_or_else(|| {
        DecodeFailure::Fault(Fault::fatal(format!(
            "internal error: `{}`'s `{}` field is an enum with no case roster",
            contract.name(),
            field.key
        )))
    })
}

/// One `array<T>` field decoded — `rule:core-classes/derive-property-list`'s list field, every position
/// read through [`nvs_runtime::CodecField::element`] and **every** bad one
/// accumulated, so a list reports like an object rather than at its first
/// failure.
///
/// The element's issue path is the field's own path with the position appended
/// — `tags.3`, which is `rule:core-classes/derive-reports-every-field`'s own example — and an element that is a class, a
/// shape or a list of either nests once further, `authors.1.name` and
/// `grid.2.0`.
fn decode_list<'a>(contract: Contract<'a>, index: usize, found: Seen<'a>) -> Step<'a> {
    let field = &contract.fields()[index];
    let Some(element) = field.element.as_ref() else {
        // Unreachable from source: `nvs_types::derive` writes the element
        // beside the `List` in one expression, so a list with no element is
        // that erasure disagreeing with itself.
        return Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
            "internal error: `{}`'s `{}` field is a list with no element wire type",
            contract.name(),
            field.key
        )))));
    };
    decode_positions(contract, index, element, found)
}

/// The frame for one array's positions, read against `element` —
/// [`decode_list`]'s body, split out so that a nested `array<array<T>>` is
/// this same frame one link further down the chain rather than a second
/// reading of what a list is. [`Positions::resume`] reads the positions.
///
/// The labels stay on the *field* at every depth
/// ([`nvs_runtime::CodecElement`]), so a class element four lists deep resolves
/// through the same [`Contract::class_at`] the outermost one does: what each
/// frame carries is the chain, and what it does not carry is a second
/// resolution.
fn decode_positions<'a>(
    contract: Contract<'a>,
    index: usize,
    element: &'a nvs_runtime::CodecElement,
    found: Seen<'a>,
) -> Step<'a> {
    let field = &contract.fields()[index];
    let source = match found {
        Seen::List(items) => Sequence::Read(items),
        Seen::Value(found) => {
            let Some(ptr) = contract.list_of(found) else {
                return Step::Done(Err(DecodeFailure::Issues(vec![Issue::here(format!(
                    "expected an array, found {}",
                    contract.describe(found)
                ))])));
            };
            Sequence::Array {
                found,
                items: crate::arr::borrowed(ptr),
            }
        }
        Seen::Built(_) | Seen::Failed(_) => {
            return Step::Done(Err(DecodeFailure::Fault(misread(
                contract,
                Some(&field.key),
            ))));
        }
    };
    // Resolved once rather than per position: an element's roster is the
    // field's own, as its class label is.
    let cases = if element.ty == CodecTy::Enum {
        match cases_of(contract, field) {
            Ok(cases) => Some(cases),
            Err(fault) => return Step::Done(Err(fault)),
        }
    } else {
        None
    };
    Step::Enter(Build::Positions(Positions {
        contract,
        index,
        element,
        cases,
        source,
        next: 0,
        decoded: NvsArray::new(),
        issues: Vec::new(),
    }))
}

/// One element of a list whose element type is another derived class or an
/// inline shape, decoded — [`decode_nested`] for a position
/// rather than a key.
///
/// Both pointers are read at the *field's* index, because a list field carries
/// its terminal element's labels rather than its own
/// ([`nvs_runtime::CodecElement`]): the two halves of
/// [`nvs_runtime::CodecField::class`] meet here, and a shape element's
/// contract joins them from [`nvs_runtime::CodecField::shape`] on the same
/// terms.
///
/// # Safety
///
/// As [`decode_as`]'s, for the contract's own descriptor and for the one it
/// names at `index`. The caller keeps the document `item` is borrowed from.
#[expect(
    unsafe_code,
    reason = "the caller owes the liveness of a descriptor no signature can express"
)]
unsafe fn decode_element<'a>(
    ctx: &mut nvs_runtime::Ctx,
    contract: Contract<'a>,
    index: usize,
    item: Seen<'a>,
) -> Step<'a> {
    let field = &contract.fields()[index];
    let wrong_form = || {
        Step::Done(Err(DecodeFailure::Fault(misread(
            contract,
            Some(&field.key),
        ))))
    };
    let Some(class) = contract.class_at(index) else {
        // Unreachable from source, as [`decode_nested`]'s twin: the element
        // type was refused at the declaration if it had no codec, so a label
        // with no descriptor is `nvs-codegen`'s join disagreeing with the
        // class table it built.
        return Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
            "internal error: `{}`'s `{}` field holds `{}`, which this unit's class table \
             has no descriptor for",
            contract.name(),
            field.key,
            field.class.as_deref().unwrap_or("<unnamed>")
        )))));
    };
    #[expect(
        unsafe_code,
        reason = "the descriptor and the shape's contract `nvs-codegen` resolved for \
                  this element are live"
    )]
    // [`decode_nested`]'s reason, for a list's element class — and its second
    // pointer too, since an element is an inline shape as readily as a field
    // is and the contract holding that shape's field types is resolved beside
    // the class at the same index.
    let element = unsafe { Contract::new(class, contract.shape_at(index)) }.over(contract.reading);
    // [`decode_nested`]'s written half too, for a list's element class: the
    // member is handed one element at a time, as the enclosing walk hands it
    // one key's value.
    if element.writes_decoder() {
        let Seen::Value(item) = item else {
            return wrong_form();
        };
        #[expect(
            unsafe_code,
            reason = "the resolved descriptor, and the document's own element"
        )]
        return Step::Done(
            unsafe { hand_written(ctx, element, item, "Core\\Json::decodeAs") }
                .map_err(DecodeFailure::Fault),
        );
    }
    // [`decode_nested`]'s judgement too: an element class that took neither
    // door is unreachable from source, `E0756` refusing that declaration, so
    // this is the backstop for a descriptor built by hand.
    if element.fields().is_empty() && !element.is_shape() {
        return Step::Done(Err(DecodeFailure::Fault(Fault::fatal(format!(
            "Core\\Json::decodeAs(): `{}`'s `{}` field holds `{}`, which carries no \
             `#[Json\\Derive]` and declares no `{DECODE}`",
            contract.name(),
            field.key,
            element.name()
        )))));
    }
    if let Some(outcome) = taken(item) {
        return Step::Done(outcome);
    }
    let item = match item {
        Seen::Value(item) => item,
        Seen::List(_) | Seen::Built(_) | Seen::Failed(_) => return wrong_form(),
    };
    let Some(ptr) = contract.object_of(item) else {
        return Step::Done(Err(DecodeFailure::Issues(vec![Issue::here(format!(
            "expected an object for `{}`, found {}",
            element.name(),
            contract.describe(item)
        ))])));
    };
    Step::Enter(Build::Fields(Fields::new(
        element,
        Object::Array(crate::arr::borrowed(ptr)),
    )))
}

/// One `Core` value type that crosses a document as text — a row of this
/// module's § *A value type crosses as text*.
struct ValueText {
    /// The class, which says whether a value is one and names its row.
    class: &'static CoreClass,
    /// The text the encoder writes, or `None` where the value has none.
    write: fn(Value) -> Option<String>,
    /// The value a document's text names, or `None` where it names none.
    read: fn(&str) -> Option<Value>,
    /// What an issue message says the field needs.
    wanted: &'static str,
    /// Why the encoder refuses a value [`Self::write`] has no text for.
    unwritable: &'static str,
}

/// Every class that crosses as text, in [`VALUE_TEXT`]'s order. The checker's
/// `nvs_types::derive::JSON_TEXT_CLASSES` is the same list, and that crate's
/// test holds the two to it.
pub const VALUE_TEXT_NAMES: [&str; 7] = [
    crate::time::DATE_NAME,
    crate::time::TIME_OF_DAY_NAME,
    crate::time::INSTANT_NAME,
    crate::time::DATETIME_NAME,
    crate::time::DURATION_NAME,
    crate::time::ZONE_NAME,
    crate::uuid::NAME,
];

/// The writer and the reader of each class of [`VALUE_TEXT_NAMES`], in its
/// order. A `static`, so each class reference has one address.
static VALUE_TEXT: [ValueText; 7] = [
    ValueText {
        class: &crate::time::DATE,
        write: crate::time::route_iso,
        read: crate::time::date_from_iso,
        wanted: "a date as a string such as 2026-01-05",
        unwritable: "a `Core\\Time\\Date` holds a day no calendar has",
    },
    ValueText {
        class: &crate::time::TIME_OF_DAY,
        write: crate::time::route_iso,
        read: crate::time::time_of_day_from_iso,
        wanted: "a time of day as a string such as 08:30:00",
        unwritable: "a `Core\\Time\\TimeOfDay` holds a time no clock has",
    },
    ValueText {
        class: &crate::time::INSTANT,
        write: crate::time::route_iso,
        read: crate::time::instant_from_iso,
        wanted: "an instant as an RFC 3339 string",
        unwritable: "a `Core\\Time\\Instant` holds a second and a nanosecond that are \
                     no point on the timeline",
    },
    ValueText {
        class: &crate::time::DATETIME,
        write: crate::time::route_iso,
        read: crate::time::datetime_from_iso,
        wanted: "a date and time as a string with its zone, such as \
                 2026-01-05T08:30:00+01:00[Europe/Vienna]",
        unwritable: "a `Core\\Time\\DateTime` holds a zone the zone database does not have",
    },
    ValueText {
        class: &crate::time::DURATION,
        write: crate::time::duration_text,
        read: crate::time::duration_from_text,
        wanted: "a duration as a string such as 1h30m",
        unwritable: "a negative `Core\\Time\\Duration` has no text that \
                     `Core\\Time\\Duration::parse` reads",
    },
    ValueText {
        class: &crate::time::ZONE,
        write: crate::time::zone_text,
        read: crate::time::zone_from_text,
        wanted: "a time zone as a string such as Europe/Vienna",
        unwritable: "a `Core\\Time\\Zone` holds no zone id",
    },
    ValueText {
        class: &crate::uuid::CLASS,
        write: crate::uuid::text,
        read: crate::uuid::of_text,
        wanted: "a UUID as a string",
        unwritable: "a `Core\\Uuid` holds slots that are not sixteen octets",
    },
];

/// The [`VALUE_TEXT`] row of the class `label` names, or `None` where it names
/// none of them.
fn value_text(label: Option<&str>) -> Option<&'static ValueText> {
    let label = label?;
    VALUE_TEXT.iter().find(|row| row.class.name == label)
}

/// What a field of wire type `ty` and class label `class` is called in an
/// issue message: [`wanted`], with a [`CodecTy::ValueText`] named by its row.
fn wanted_for(ty: CodecTy, class: Option<&str>) -> &'static str {
    match ty {
        CodecTy::ValueText => value_text(class).map_or(wanted(ty), |row| row.wanted),
        _ => wanted(ty),
    }
}

/// What a [`CodecTy`] is called in an issue message — the Novis type name, since
/// that is what the reader has in front of them in the class declaration.
const fn wanted(ty: CodecTy) -> &'static str {
    match ty {
        CodecTy::Bool => "bool",
        CodecTy::Int => "int",
        CodecTy::Uint => "uint",
        CodecTy::Float => "float",
        CodecTy::Str => "string",
        CodecTy::Mixed => "mixed",
        // The two entries that name their wire form rather than only the
        // declared type, because for both of them the document's own spelling is
        // the thing the reader has to change: `rule:types/decimal` is exact and
        // JSON's number is not, and a `Core` value type crosses as text JSON
        // has no type for at all. [`scalar`]'s own arms own why each is what it
        // is. [`wanted_for`] names a value type by its row, and this is the
        // name for a field whose label names no row.
        CodecTy::Decimal => "a decimal as a JSON string",
        CodecTy::ValueText => "a value written as a string",
        // Named for the roster's sake: an [`undecoded`] wire type faults before
        // a document is read, so no issue message reaches for one of these.
        CodecTy::Bytes => "bytes",
        // Never reached through a field: `decode_nested` names the class
        // itself, which is what the reader wrote. Here for the roster.
        CodecTy::Class => "an object",
        // Never reached for [`CodecTy::Class`]'s reason exactly: `decode_nested`
        // names the shape's own label, which is the nearest thing a shape has to
        // what the reader wrote.
        CodecTy::Shape => "an object",
        // Likewise: `decode_list` reports the array itself, and an element is
        // named by its own wire type.
        CodecTy::List => "an array",
        // The enum's own name never reaches the runtime — `CodecTy::Enum`'s
        // docs say why — so the message names the shape rather than the type,
        // and the issue's path names the field the declaration is written on.
        CodecTy::Enum => "a declared enum case",
        CodecTy::Opaque => "a decodable type",
    }
}

/// What the document actually held there, named the way JSON names it.
const fn describe(value: Value) -> &'static str {
    match value.tag() {
        Some(Tag::Null) => "null",
        Some(Tag::Bool) => "a boolean",
        Some(Tag::Int | Tag::Uint | Tag::Float) => "a number",
        Some(Tag::Str) => "a string",
        Some(Tag::Array) => "an object or array",
        Some(Tag::Class) => "a class",
        _ => "an unrepresentable value",
    }
}

/// Releases every value in `values` — what a decode that is about to throw
/// owes for the fields it had already decoded.
fn release_all(values: &[Value]) {
    for value in values {
        #[expect(
            unsafe_code,
            reason = "each entry is a value with no count, or a reference this \
                      decode owns and gave to nobody else. The caller does not \
                      read the entries again"
        )]
        drop(unsafe { OwnedValue::from_raw(*value) });
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Json::isValid(string $json): bool` — replacing `json_validate`.
    ///
    /// Answers exactly what [`nvs_core_json_decode`] would accept at the
    /// default depth, with no value built; this module's § *`isValid` reads
    /// and builds nothing* owns what that costs.
    fn nvs_core_json_is_valid(ctx, args: [1]) {
        let text = text_of(&args[0], "isValid")?;
        let member = "Core\\Json::isValid";
        let deadline = deadline_of(ctx);
        let read = validate(text, DEFAULT_MAX_DEPTH_U32, Some(&deadline));
        deadline_finished(&deadline, ctx, member)?;
        match read {
            Ok(()) => Ok(Value::bool(true)),
            // A document past the memory limit is not answered `false`: the
            // request stops at the limit, as `decode` does.
            // no case can reach this: the budget recorded the breach first,
            // so the program sees the memory limit's own message and never
            // this one. `is_valid_past_the_memory_limit_stops_the_request`
            // asserts it instead.
            Err(why) if ctx.memory_breach().is_some() => {
                Err(Fault::fatal(format!("{member}(): {why}")))
            }
            Err(_) => Ok(Value::bool(false)),
        }
    }
}

/// [`DEFAULT_MAX_DEPTH`] as the counter's own width.
#[expect(
    clippy::cast_possible_truncation,
    reason = "DEFAULT_MAX_DEPTH is a small constant; `the_default_depth_is_below_the_ceiling` \
              pins it under DEPTH_CEILING"
)]
pub(crate) const DEFAULT_MAX_DEPTH_U32: u32 = DEFAULT_MAX_DEPTH as u32;

/// The depth a document [`stored`] wrote is read back at: [`DEPTH_CEILING`], the depth the
/// encoder refuses past. A store that read at [`DEFAULT_MAX_DEPTH`] would keep a document
/// 513 to 1024 levels deep and then fail to read it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "DEPTH_CEILING is a small constant, and a `const` assertion above pins it under `u32::MAX`"
)]
pub(crate) const STORED_MAX_DEPTH_U32: u32 = DEPTH_CEILING as u32;

/// One `string` argument, as text.
///
/// One failure, the wrong tag: the tag [`Value::as_text`] checks is itself
/// `rule:types/bytes`'s UTF-8 guarantee, so there is no encoding outcome left to report.
/// `crate::str`'s own `text` states why re-deriving it would be an O(n) pass
/// per argument.
fn text_of<'a>(value: &'a Value, member: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "Core\\Json::{member} expected {:?}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

mod each;
mod pieces;
pub(crate) mod reader;

/// The two walks' entry points, for `crate::io`'s case that writes
/// `encodeEach`'s pieces through `Core\IO::writeStream` and reads them back.
#[cfg(test)]
pub(crate) use {each::nvs_core_json_decode_each, pieces::nvs_core_json_encode_each};

#[cfg(test)]
pub(crate) mod tests {
    use nvs_runtime::{ClassDesc, ClassTable, CodecField};

    use super::*;

    /// Decodes `text` at a depth cap of `max`, with the error as its text. The
    /// caller releases the value it gives.
    fn decoded(text: &str, max: u32) -> Result<Value, String> {
        read(text, max).map_err(|why| why.to_string())
    }

    /// A parse's poll reads the deadline on the 256th value and not before,
    /// and once it has found it passed, every later value is `true`.
    #[test]
    fn a_deadline_poll_reads_once_per_batch_and_stays_stopped() {
        let ctx = nvs_runtime::Ctx::buffered();
        let deadline = deadline_of(&ctx);
        ctx.expire_deadline();
        let batch = nvs_runtime::DEADLINE_POLL_BATCH;
        assert!(
            (1..batch).all(|_| !deadline.stopped()),
            "a value before the 256th read the word"
        );
        assert!(deadline.stopped(), "the 256th value did not read the word");
        assert!(
            (0..batch * 2).all(|_| deadline.stopped()),
            "a value after the stop was not stopped"
        );
        drop(deadline.take());
        assert!(
            (0..batch).all(|_| !deadline.stopped()),
            "a poll that has ended stopped a value"
        );
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper`: every member that
    /// walks a caller-sized document polls the deadline. Under an expired
    /// deadline, `decode`, `isValid`, `decodeAs` and `encode` are the
    /// deadline's FATAL, and under one that has not passed they are not.
    // covers: Core\Json::decode
    #[test]
    #[cfg_attr(
        miri,
        ignore = "walks thousands of values per member, which Miri runs for minutes"
    )]
    fn every_walk_stops_at_an_expired_deadline() {
        let count = nvs_runtime::DEADLINE_POLL_BATCH * 4;
        let numbers = format!("[{}0]", "0,".repeat(count));
        let objects = format!("[{}{{\"a\":1}}]", "{\"a\":1},".repeat(count));
        let (class, shape) = int_shape(&["a"]);
        let max = Value::uint(DEFAULT_MAX_DEPTH);
        let stopped = |result: &Result<Value, i32>, member: &str| {
            assert_eq!(result.as_ref().err(), Some(&nvs_runtime::FATAL), "{member}");
        };
        for expired in [false, true] {
            let mut ctx = nvs_runtime::Ctx::buffered();
            if expired {
                ctx.expire_deadline();
            }
            let text = Value::text(&numbers);
            let decode = nvs_runtime::call(nvs_core_json_decode::HELPER, &mut ctx, &[text, max]);
            let valid = nvs_runtime::call(nvs_core_json_is_valid::HELPER, &mut ctx, &[text]);
            let value = read(&numbers, DEFAULT_MAX_DEPTH_U32).expect("the list parses");
            let args = [value, Value::bool(false), Value::bool(false)];
            let encode = nvs_runtime::call(nvs_core_json_encode::HELPER, &mut ctx, &args);
            #[expect(
                unsafe_code,
                reason = "`int_shape` keeps its table, so both addresses outlive \
                          every object decoded against them"
            )]
            let decode_as = unsafe {
                decode_as(
                    &mut ctx,
                    class,
                    Some(shape),
                    &objects,
                    DEFAULT_MAX_DEPTH_U32,
                    true,
                    "Core\\Json::decodeAs",
                )
            };
            if expired {
                stopped(&decode, "Core\\Json::decode");
                stopped(&valid, "Core\\Json::isValid");
                stopped(&encode, "Core\\Json::encode");
                assert!(
                    matches!(decode_as, Err(Fault::Fatal(_))),
                    "Core\\Json::decodeAs"
                );
            } else {
                assert!(decode.is_ok(), "Core\\Json::decode");
                assert_eq!(valid.map(|valid| valid.as_bool()), Ok(Some(true)));
                assert!(encode.is_ok(), "Core\\Json::encode");
                assert!(decode_as.is_ok(), "Core\\Json::decodeAs");
            }
            for made in [decode, encode].into_iter().flatten() {
                release_all(&[made]);
            }
            if let Ok(made) = decode_as {
                release_all(&[made]);
            }
            release_all(&[text, value]);
        }
    }

    /// A key written twice in one object throws and names the key, at any
    /// depth, and the same key in two different objects is not a repeat.
    // covers: Core\Json::decode
    #[test]
    fn a_repeated_key_is_refused_and_named() {
        let why = decoded(r#"{"a":1,"a":2}"#, DEFAULT_MAX_DEPTH_U32).expect_err("a repeat");
        assert!(
            why.contains(r#"the key "a" appears twice in one object"#),
            "{why}"
        );
        let why = decoded(r#"{"x":[{"id":1,"id":1}]}"#, DEFAULT_MAX_DEPTH_U32)
            .expect_err("a repeat with the same value, one level down");
        assert!(why.contains(r#"the key "id" appears twice"#), "{why}");
        let value = decoded(r#"{"a":1,"b":{"a":2}}"#, DEFAULT_MAX_DEPTH_U32)
            .expect("one `a` in each object");
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// A long repeated key is named by its first bytes alone, escaped, so the
    /// message stays short and a control character in the key arrives as
    /// `\n` and not as a line break.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the document is longer than an in-place parse, and the spare stack's guard page needs `mprotect`, which Miri does not emulate"
    )]
    fn a_long_json_key_is_quoted_escaped_and_short() {
        let key = format!("k\\n{}", "é".repeat(1 << 16));
        let document = format!(r#"{{"{key}":1,"{key}":2}}"#);
        let why = decoded(&document, DEFAULT_MAX_DEPTH_U32).expect_err("a repeat");
        assert!(
            why.len() < 512,
            "the message holds the whole key: {} bytes",
            why.len()
        );
        assert!(why.contains(r#"the key "k\néé"#), "{why}");
        assert!(why.contains(r#"é…" appears twice in one object"#), "{why}");
        assert!(
            !why.contains('\n'),
            "the key's line break reached the message raw"
        );
    }

    /// An issue's segments are pushed innermost first and render outermost
    /// first, joined with dots, and an issue about the root renders empty.
    #[test]
    fn an_issue_path_renders_its_segments_outermost_first() {
        let issue = Issue::here("expected int, found string".to_owned())
            .under(Segment::Key("city"))
            .under(Segment::Key("address"))
            .under(Segment::At(2));
        assert_eq!(issue.render(), "2.address.city");
        assert_eq!(issue.rendered_len(), "2.address.city".len());
        assert_eq!(issue.message, "expected int, found string");
        let grid = Issue::here(String::new())
            .under(Segment::At(0))
            .under(Segment::At(2))
            .under(Segment::Key("grid"));
        assert_eq!(grid.render(), "grid.2.0");
        assert_eq!(Issue::here(String::new()).render(), "");
        for index in [0, 9, 10, 99, 100, usize::MAX] {
            let issue = Issue::here(String::new()).under(Segment::At(index));
            assert_eq!(issue.rendered_len(), issue.render().len());
        }
    }

    /// `levels` arrays in JSON text, the innermost holding `1`.
    fn nested_text(levels: usize) -> String {
        format!("{}1{}", "[".repeat(levels), "]".repeat(levels))
    }

    /// Decodes `text` at the ceiling on a thread whose own stack is `stack`
    /// bytes, releasing the value inside that thread: a refcount is a
    /// per-thread fact.
    fn decoded_on_a_thread(text: String, stack: usize) -> Result<(), String> {
        let max = u32::try_from(DEPTH_CEILING).expect("the ceiling fits a u32");
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || {
                let value = decoded(&text, max)?;
                #[expect(unsafe_code, reason = "this thread holds the only reference")]
                drop(unsafe { OwnedValue::from_raw(value) });
                Ok(())
            })
            .expect("a test thread is spawnable")
            .join()
            .expect("the decoding thread does not panic")
    }

    /// The deepest document a call may ask for decodes on the debug profile,
    /// whose frames are the fattest, on a thread with a 64 KiB stack. [`read`]
    /// is a loop, so the native stack it takes does not grow with the depth.
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn a_document_at_the_ceiling_decodes_whatever_stack_the_caller_has() {
        let levels = usize::try_from(DEPTH_CEILING).expect("the ceiling fits a usize") - 1;
        decoded_on_a_thread(nested_text(levels), 64 << 10).expect("the ceiling is decodable");
    }

    /// A class `Node` whose one field, keyed `""`, nests another `Node`:
    /// directly, or through a list of them where `through_a_list`. The key is
    /// empty so a text nests as many levels per byte as a class can.
    ///
    /// Kept for [`holder_class`]'s reason. The parse builds each `Node` at
    /// its closing brace, so its constructor is [`drops_its_argument`].
    fn self_nesting_class(through_a_list: bool) -> *const ClassDesc {
        self_nesting_class_under("", through_a_list)
    }

    /// [`self_nesting_class`] with its field keyed `key`.
    fn self_nesting_class_under(key: &str, through_a_list: bool) -> *const ClassDesc {
        let field = CodecField {
            key: key.to_owned(),
            slot: 0,
            param: Some(0),
            ty: if through_a_list {
                CodecTy::List
            } else {
                CodecTy::Class
            },
            element: through_a_list.then(|| nvs_runtime::CodecElement::leaf(CodecTy::Class)),
            class: Some("Node".to_owned()),
            cases: None,
            allowed: None,
            shape: None,
            nullable: true,
            required: true,
            default: None,
        };
        let mut table = ClassTable::new();
        let id = table.define("Node", &[""], &[]);
        let desc = table.desc(id);
        table.set_codec(id, vec![field], 1, vec![desc], vec![std::ptr::null()]);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![nvs_runtime::MethodRow {
                    name: nvs_runtime::CONSTRUCTOR.into(),
                    code: (drops_its_argument as *const ()).cast::<u8>(),
                    arity: 1,
                    param_tags: 0,
                    param_names: vec![String::new()].into(),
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
        let table = kept(table);
        table.desc(id)
    }

    /// A constructor in the shape `nvs-codegen` emits one, which keeps
    /// nothing: it releases the receiver and its one argument, as an emitted
    /// epilogue releases the parameters it owns. So an instance never holds
    /// the one inside it, and a chain nested to the ceiling frees one level at
    /// a time.
    #[expect(unsafe_code, reason = "as `answers_a_number`'s")]
    unsafe extern "C" fn drops_its_argument(
        _ctx: *mut nvs_runtime::Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        #[expect(
            unsafe_code,
            reason = "`construct` passes the receiver and one argument, both live and each \
                      a reference this callee owns, and a writable out-pointer"
        )]
        unsafe {
            drop(OwnedValue::from_raw(*args));
            drop(OwnedValue::from_raw(*args.add(1)));
            *out = Value::null();
        }
        nvs_runtime::OK
    }

    /// Parses `text` against [`self_nesting_class`] at the ceiling, on a
    /// thread whose own stack is `stack` bytes. What it built is dropped
    /// inside that thread, because a refcount is a per-thread fact.
    fn read_against_on_a_thread(
        through_a_list: bool,
        text: String,
        stack: usize,
    ) -> Result<(), String> {
        let max = u32::try_from(DEPTH_CEILING).expect("the ceiling fits a u32");
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || {
                let class = self_nesting_class(through_a_list);
                let lists = Lists::default();
                #[expect(
                    unsafe_code,
                    reason = "`self_nesting_class` keeps its table, so the descriptor \
                              outlives the parse"
                )]
                let contract = unsafe { Contract::new(class, None) }.over(Reading::Wire(&lists));
                let mut ctx = nvs_runtime::Ctx::buffered();
                let mut builder = Builder::new(&mut ctx);
                read_against(&text, max, contract, false, &mut builder, None)
                    .map(drop)
                    .map_err(|why| why.to_string())
            })
            .expect("a test thread is spawnable")
            .join()
            .expect("the parsing thread does not panic")
    }

    /// [`a_document_at_the_ceiling_decodes_whatever_stack_the_caller_has`]
    /// for [`read_against`]: a class nested in itself to the ceiling, directly
    /// and through a list, is read and built, and its tree drops, on a thread
    /// of 64 KiB. The read is a loop on the caller's own stack, so no level
    /// takes a native frame.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a read and a build of two documents at the ceiling, which is minutes under \
                  Miri, and the ceiling is a constant"
    )]
    fn a_typed_decode_reads_its_deepest_document_on_a_small_stack() {
        let levels = usize::try_from(DEPTH_CEILING).expect("the ceiling fits a usize") - 1;
        let direct = format!(r#"{}null{}"#, r#"{"":"#.repeat(levels), "}".repeat(levels));
        // Each unit is an object and a list, two levels, so one more object
        // makes the count odd.
        let units = levels / 2;
        let listed = format!(
            r#"{}{{"":null}}{}"#,
            r#"{"":["#.repeat(units),
            "]}".repeat(units)
        );
        for (through_a_list, text) in [(false, direct), (true, listed)] {
            read_against_on_a_thread(through_a_list, text, 64 << 10)
                .expect("the ceiling is decodable");
        }
    }

    /// A shape of one `int` field per key, at the key's index. `keys` is
    /// sorted, because a shape's slots are in its field names' order.
    ///
    /// Kept for [`holder_class`]'s reason.
    fn int_shape(keys: &[&str]) -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        let fields: Vec<_> = keys.iter().map(|key| (*key, CodecTy::Int)).collect();
        typed_shape(&fields)
    }

    /// [`int_shape`] with a wire type per key.
    fn typed_shape(
        fields: &[(&str, CodecTy)],
    ) -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        let keys: Vec<&str> = fields.iter().map(|(key, _)| *key).collect();
        let keys = &keys[..];
        let fields = fields
            .iter()
            .enumerate()
            .map(|(at, (key, ty))| CodecField {
                key: (*key).to_owned(),
                slot: at,
                param: Some(at),
                ty: *ty,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: false,
                required: true,
                default: None,
            })
            .collect();
        let mut table = ClassTable::new();
        let id = table.define("$shape{ints}", keys, &[]);
        let shape = table.define_shape_codec(
            fields,
            vec![std::ptr::null(); keys.len()],
            vec![std::ptr::null(); keys.len()],
        );
        let table = kept(table);
        (table.desc(id), shape)
    }

    /// Reads `text` against an `int` shape of `keys`, as one object or as a
    /// list of them, and gives each object's fields in slot order, or the
    /// error's message. Also gives how many keys were validated as text and
    /// how many compares the key search made.
    fn read_ints(
        keys: &[&str],
        list: bool,
        text: &str,
    ) -> (Result<Vec<Vec<i64>>, String>, usize, usize) {
        let (class, shape) = int_shape(keys);
        let lists = Lists::default();
        #[expect(
            unsafe_code,
            reason = "`int_shape` keeps its table, so both addresses outlive the read"
        )]
        let contract = unsafe { Contract::new(class, Some(shape)) }.over(Reading::Wire(&lists));
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut builder = Builder::new(&mut ctx);
        let validated = reader::KEYS_VALIDATED.with(std::cell::Cell::get);
        let compared = KEYS_COMPARED.with(std::cell::Cell::get);
        let found = read_against(
            text,
            DEFAULT_MAX_DEPTH_U32,
            contract,
            list,
            &mut builder,
            None,
        );
        let validated = reader::KEYS_VALIDATED.with(std::cell::Cell::get) - validated;
        let compared = KEYS_COMPARED.with(std::cell::Cell::get) - compared;
        let ints = |found: &Found<'_>| -> Result<Vec<i64>, String> {
            match found {
                Found::Built(value) => {
                    let ptr = value.obj_ptr().expect("a built shape is an object");
                    #[expect(
                        unsafe_code,
                        reason = "`found` owns a reference to a live allocation, and the \
                                  rebuilt handle is never dropped"
                    )]
                    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
                    Ok((0..keys.len())
                        .map(|slot| object.field(slot).as_int().expect("every field is an int"))
                        .collect())
                }
                Found::Failed(issues) => Err(issues
                    .iter()
                    .map(|issue| format!("{}: {}", issue.render(), issue.message))
                    .collect::<Vec<_>>()
                    .join("; ")),
                _ => panic!("{text} holds objects"),
            }
        };
        let read = match &found {
            Err(why) => Err(why.to_string()),
            Ok(Found::List(items)) => items.iter().map(ints).collect(),
            Ok(object) => ints(object).map(|fields| vec![fields]),
        };
        (read, validated, compared)
    }

    /// A key a field declares is compared with the field's key as bytes and
    /// is never validated as text, even when it is written with an escape.
    /// Only a key no field declares is validated, once, since it is kept.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_declared_key_is_matched_on_its_bytes() {
        let keys = ["a", "b", "c"];
        let (read, validated, _) = read_ints(&keys, false, r#"{"a":1,"b":2,"c":3}"#);
        assert_eq!(read, Ok(vec![vec![1, 2, 3]]));
        assert_eq!(validated, 0, "no declared key is validated");

        let escaped = "{\"a\":1,\"\\u0062\":2,\"c\":3}";
        assert!(escaped.contains("\\u0062"), "the escape is in the text");
        let (read, validated, _) = read_ints(&keys, false, escaped);
        assert_eq!(read, Ok(vec![vec![1, 2, 3]]));
        assert_eq!(
            validated, 0,
            "a declared key with an escape is not validated"
        );

        let (read, validated, _) = read_ints(&keys, false, r#"{"a":1,"zz":9,"b":2,"c":3}"#);
        assert_eq!(read, Ok(vec![vec![1, 2, 3]]));
        assert_eq!(validated, 1, "the undeclared key is validated once");
    }

    /// A document whose keys keep the declared order costs one compare per
    /// key, in one object and in every object of a list.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_document_in_declared_order_costs_one_compare_per_key() {
        let keys = ["a", "b", "c", "d"];
        let (read, _, compared) = read_ints(&keys, false, r#"{"a":1,"b":2,"c":3,"d":4}"#);
        assert_eq!(read, Ok(vec![vec![1, 2, 3, 4]]));
        assert_eq!(compared, 4);

        let objects = 25;
        let text = format!(
            "[{}]",
            vec![r#"{"a":1,"b":2,"c":3,"d":4}"#; objects].join(",")
        );
        let (read, _, compared) = read_ints(&keys, true, &text);
        assert_eq!(read, Ok(vec![vec![1, 2, 3, 4]; objects]));
        assert_eq!(compared, 4 * objects);
    }

    /// Keys out of the declared order still fill their fields, a key written
    /// twice is refused and named whether a field declares it or not, and a
    /// key no field declares is read and left out.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_key_out_of_order_or_repeated_is_matched_as_before() {
        let keys = ["a", "b", "c"];
        for text in [
            r#"{"c":3,"a":1,"b":2}"#,
            r#"{"b":2,"c":3,"a":1}"#,
            r#"{"c":3,"b":2,"a":1}"#,
            r#"{"x":[1,{"y":2}],"c":3,"b":2,"z":null,"a":1}"#,
        ] {
            let (read, _, _) = read_ints(&keys, false, text);
            assert_eq!(read, Ok(vec![vec![1, 2, 3]]), "{text}");
        }

        for (text, key) in [
            (r#"{"a":1,"b":2,"a":1,"c":3}"#, "a"),
            (r#"{"c":3,"a":1,"b":2,"c":3}"#, "c"),
            (r#"{"a":1,"x":0,"b":2,"x":0,"c":3}"#, "x"),
        ] {
            let (read, _, _) = read_ints(&keys, false, text);
            let why = read.expect_err(text);
            let named = format!(r#"the key "{key}" appears twice in one object"#);
            assert!(why.contains(&named), "{text}: {why}");
        }

        let (read, _, _) = read_ints(&keys, false, r#"{"a":1,"b":2}"#);
        let why = read.expect_err("a missing key is an issue");
        assert!(why.contains('c'), "{why} names `c`");
    }

    /// An integer literal outside `int` under a typed field follows the field:
    /// a `float` field converts it, a `uint` field takes it up to `u64::MAX`,
    /// and any other field reports it as its own issue. A key no field
    /// declares reads it as `decode` does, which throws.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_typed_integer_too_large_for_its_field_is_that_fields_issue() {
        let (class, shape) = typed_shape(&[
            ("f", CodecTy::Float),
            ("i", CodecTy::Int),
            ("u", CodecTy::Uint),
        ]);
        let lists = Lists::default();
        #[expect(
            unsafe_code,
            reason = "`typed_shape` keeps its table, so both addresses outlive the read"
        )]
        let contract = unsafe { Contract::new(class, Some(shape)) }.over(Reading::Wire(&lists));
        // The `f` and `u` an instance was built with, or each issue's path
        // and message.
        type Read = Result<(f64, u64), Vec<(String, String)>>;
        let read = |text: &str| -> Result<Read, String> {
            let mut ctx = nvs_runtime::Ctx::buffered();
            let mut builder = Builder::new(&mut ctx);
            let found = read_against(
                text,
                DEFAULT_MAX_DEPTH_U32,
                contract,
                false,
                &mut builder,
                None,
            )
            .map_err(|why| why.to_string())?;
            Ok(match &found {
                Found::Built(value) => {
                    let ptr = value.obj_ptr().expect("a built shape is an object");
                    #[expect(
                        unsafe_code,
                        reason = "`found` owns a reference to a live allocation, and the \
                                  rebuilt handle is never dropped"
                    )]
                    let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
                    let float = object.field(0).as_float().expect("`f` is a float");
                    let uint = object.field(2).as_uint().expect("`u` is a uint");
                    Ok((float, uint))
                }
                Found::Failed(issues) => Err(issues
                    .iter()
                    .map(|issue| (issue.render(), issue.message.clone()))
                    .collect()),
                _ => panic!("{text} is an object"),
            })
        };
        let past_u64 = "18446744073709551616";
        let long = "9".repeat(400);

        let fitted = read(&format!(
            r#"{{"f":{past_u64},"i":1,"u":18446744073709551615}}"#
        ));
        assert_eq!(fitted, Ok(Ok((18_446_744_073_709_551_616.0, u64::MAX))));

        for (text, key, wanted) in [
            (
                r#"{"f":1,"i":9223372036854775808,"u":1}"#.to_owned(),
                "i",
                "int",
            ),
            (format!(r#"{{"f":1,"i":1,"u":{past_u64}}}"#), "u", "uint"),
            (format!(r#"{{"f":{long},"i":1,"u":1}}"#), "f", "float"),
            (format!(r#"{{"f":1,"i":-{long},"u":1}}"#), "i", "int"),
        ] {
            let issues = read(&text).expect("the document reads").expect_err(&text);
            assert_eq!(
                issues,
                [(key.to_owned(), format!("expected {wanted}, found a number"))],
                "{text}"
            );
        }

        let why = read(&format!(r#"{{"f":1,"i":1,"u":1,"x":{past_u64}}}"#))
            .expect_err("an undeclared key reads as `decode` does");
        assert!(why.contains("is too large for `int`"), "{why}");
    }

    /// `decodeAs` reads an object the shape fills into its slots, and builds
    /// no array and no key string for it.
    ///
    /// The bound is the field count. A read into an array makes at least one
    /// allocation per key, for the key's string, and the generic read of the
    /// same text is asserted to reach it. The read into slots makes a fixed
    /// few: the slots, the walk's two vectors and the instance.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_decode_as_builds_no_array_for_the_object_it_fills() {
        let keys = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let (class, shape) = int_shape(&keys);
        let document = format!(
            "{{{}}}",
            keys.iter()
                .enumerate()
                .map(|(at, key)| format!("\"{key}\":{at}"))
                .collect::<Vec<_>>()
                .join(",")
        );
        let mut ctx = nvs_runtime::Ctx::buffered();

        let lists = Lists::default();
        let before = nvs_runtime::budget::allocations();
        let generic =
            read_marked(&document, DEFAULT_MAX_DEPTH_U32, &lists).expect("the document parses");
        let by_array = nvs_runtime::budget::allocations() - before;
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(generic) });
        assert!(by_array >= keys.len(), "the generic read made {by_array}");

        let before = nvs_runtime::budget::allocations();
        #[expect(
            unsafe_code,
            reason = "`int_shape` keeps its table, so both addresses outlive \
                      every object decoded against them"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                &document,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        let by_slots = nvs_runtime::budget::allocations() - before;
        let Ok(value) = decoded else {
            panic!("every field is an `int`");
        };
        assert!(by_slots < keys.len(), "the read into slots made {by_slots}");

        let ptr = value
            .obj_ptr()
            .expect("a decoded shape is always an object");
        #[expect(
            unsafe_code,
            reason = "the value owns a reference to a live allocation, and the \
                      rebuilt handle is never dropped, so nothing is released twice"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        for (at, key) in keys.iter().enumerate() {
            assert_eq!(object.field(at).as_int(), i64::try_from(at).ok(), "{key}");
        }
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// A constructor that keeps nothing, for a class of three parameters: it
    /// releases the receiver and each argument, as an emitted epilogue does.
    #[expect(unsafe_code, reason = "as `answers_a_number`'s")]
    unsafe extern "C" fn drops_three(
        _ctx: *mut nvs_runtime::Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        #[expect(
            unsafe_code,
            reason = "`construct_found` passes the receiver and three arguments, all \
                      live and each a reference this callee owns, and a writable out-pointer"
        )]
        unsafe {
            for at in 0..4 {
                drop(OwnedValue::from_raw(*args.add(at)));
            }
            *out = Value::null();
        }
        nvs_runtime::OK
    }

    /// A class `Row` of two `string` properties and one `int`, whose
    /// constructor is [`drops_three`]. [`kept`] for [`holder_class`]'s reason.
    fn row_class() -> *const ClassDesc {
        let field = |key: &str, at: usize, ty| CodecField {
            key: key.to_owned(),
            slot: at,
            param: Some(at),
            ty,
            element: None,
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        };
        let mut table = ClassTable::new();
        let id = table.define("Row", &["a", "b", "c"], &[]);
        table.set_codec(
            id,
            vec![
                field("a", 0, CodecTy::Str),
                field("b", 1, CodecTy::Str),
                field("c", 2, CodecTy::Int),
            ],
            3,
            vec![std::ptr::null(); 3],
            vec![std::ptr::null(); 3],
        );
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(
                id,
                vec![nvs_runtime::MethodRow {
                    name: nvs_runtime::CONSTRUCTOR.into(),
                    code: (drops_three as *const ()).cast::<u8>(),
                    arity: 3,
                    param_tags: 0,
                    param_names: vec!["a".to_owned(), "b".to_owned(), "c".to_owned()].into(),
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
        let table = kept(table);
        table.desc(id)
    }

    /// A list of `count` [`row_class`] objects, each with the same values.
    fn rows(count: usize) -> String {
        let row = r#"{"a":"first","b":"second","c":3}"#;
        format!("[{}]", vec![row; count].join(","))
    }

    /// Decodes `text` as an `array<Row>`, releases what it gave, and returns
    /// how many allocations the decode made.
    fn row_allocations(class: *const ClassDesc, text: &str) -> usize {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let before = nvs_runtime::budget::allocations();
        #[expect(
            unsafe_code,
            reason = "`row_class` keeps its table, so the descriptor outlives the decode"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                None,
                text,
                DEFAULT_MAX_DEPTH_U32,
                true,
                r"Core\Json::decodeAs",
            )
        };
        let made = nvs_runtime::budget::allocations() - before;
        let Ok(value) = decoded else {
            panic!("every row matches its class");
        };
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
        made
    }

    /// The count law: a list of n objects of one class with s string
    /// properties allocates n × (1 + s) times, plus a number that does not grow
    /// with n. Each object is the instance, whose storage is inline behind its
    /// header, and its strings. Nothing per object is spent on the decode's own
    /// bookkeeping.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_typed_decode_allocates_the_object_its_storage_and_its_strings() {
        let class = row_class();
        let small = row_allocations(class, &rows(10));
        let large = row_allocations(class, &rows(100));
        let strings = 2;
        // The list of rows doubles its backing as it grows, so the two reads
        // differ by a few growths that are not per object.
        let per_object = (large - small) / 90;
        assert_eq!(
            per_object,
            1 + strings,
            "100 rows made {large} allocations and 10 made {small}"
        );
    }

    /// A list of many objects of one class looks its constructor up once.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_constructor_is_found_once_for_a_whole_decode() {
        let class = row_class();
        let before = CONSTRUCTORS_FOUND.with(std::cell::Cell::get);
        row_allocations(class, &rows(50));
        let found = CONSTRUCTORS_FOUND.with(std::cell::Cell::get) - before;
        assert_eq!(found, 1, "50 rows looked the constructor up {found} times");
    }

    /// A shape over every wire type the fuzz below writes, in sorted key
    /// order as a shape's slots are: `meta` nests `{n: int}`, `l` is a list of
    /// `int`, `n` is `?int` and `o` is optional. Kept for [`holder_class`]'s
    /// reason.
    fn every_type_shape() -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        let field = |key: &str, at: usize, ty| CodecField {
            key: key.to_owned(),
            slot: at,
            param: Some(at),
            ty,
            element: None,
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        };
        let mut table = ClassTable::new();
        let inner_id = table.define("$shape{n}", &["n"], &[]);
        let inner = table.define_shape_codec(
            vec![field("n", 0, CodecTy::Int)],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let keys = ["b", "f", "i", "l", "m", "meta", "n", "o", "s"];
        let fields = vec![
            field("b", 0, CodecTy::Bool),
            field("f", 1, CodecTy::Float),
            field("i", 2, CodecTy::Int),
            CodecField {
                element: Some(nvs_runtime::CodecElement::leaf(CodecTy::Int)),
                ..field("l", 3, CodecTy::List)
            },
            field("m", 4, CodecTy::Mixed),
            CodecField {
                class: Some("$shape{n}".to_owned()),
                shape: Some("$codec{n:Int}".to_owned()),
                ..field("meta", 5, CodecTy::Shape)
            },
            CodecField {
                nullable: true,
                ..field("n", 6, CodecTy::Int)
            },
            CodecField {
                required: false,
                ..field("o", 7, CodecTy::Str)
            },
            field("s", 8, CodecTy::Str),
        ];
        let id = table.define("$shape{every}", &keys, &[]);
        let inner_desc = table.desc(inner_id);
        let mut classes = vec![std::ptr::null(); keys.len()];
        let mut shapes = vec![std::ptr::null(); keys.len()];
        classes[5] = inner_desc;
        shapes[5] = inner;
        let shape = table.define_shape_codec(fields, classes, shapes);
        let table = kept(table);
        (table.desc(id), shape)
    }

    /// One object of [`every_type_shape`], drawn from `next`: each key may be
    /// missing, `null`, of the wrong type or right, an undeclared key may be
    /// added, and the order may be reversed.
    fn drawn_object(next: &mut impl FnMut(usize) -> usize) -> String {
        let right = |key: &str, pick: usize| -> String {
            match key {
                "b" => ["true", "false"][pick % 2].to_owned(),
                "f" => ["1.5", "-2", "0.25e3"][pick % 3].to_owned(),
                "i" => ["7", "-12", "9007199254740993"][pick % 3].to_owned(),
                "l" => ["[]", "[1,2,3]", "[4]"][pick % 3].to_owned(),
                "m" => ["1", "\"x\"", "[1,{\"y\":2}]", "{\"z\":null}"][pick % 4].to_owned(),
                "meta" => ["{\"n\":1}", "{\"n\":2,\"extra\":true}"][pick % 2].to_owned(),
                "n" => ["5", "-1"][pick % 2].to_owned(),
                _ => ["\"text\"", "\"caf\\u00e9\"", "\"\""][pick % 3].to_owned(),
            }
        };
        let wrong = [
            "\"w\"",
            "7",
            "true",
            "[1,\"a\"]",
            "{\"n\":\"x\"}",
            "{}",
            "2.5",
            "[]",
        ];
        let keys = ["b", "f", "i", "l", "m", "meta", "n", "o", "s"];
        let mut members: Vec<String> = Vec::new();
        for key in keys {
            let value = match next(10) {
                0 => continue,
                1 => "null".to_owned(),
                2 | 3 => wrong[next(wrong.len())].to_owned(),
                _ => right(key, next(4)),
            };
            members.push(format!("\"{key}\":{value}"));
        }
        if next(4) == 0 {
            members.insert(next(members.len() + 1), "\"undeclared\":[1,2]".to_owned());
        }
        if next(2) == 0 {
            members.reverse();
        }
        format!("{{{}}}", members.join(","))
    }

    /// What one decode gave, as text two decodes can be compared on: the
    /// value written as JSON, or the fault's class, message and slots.
    fn shown(ctx: &mut nvs_runtime::Ctx, outcome: Result<Value, Fault>) -> String {
        match outcome {
            Ok(value) => {
                let text = written(ctx, value, r"Core\Json::encode")
                    .unwrap_or_else(|fault| format!("unwritable {fault:?}"));
                #[expect(unsafe_code, reason = "this frame holds the only reference")]
                drop(unsafe { OwnedValue::from_raw(value) });
                format!("ok {text}")
            }
            Err(Fault::ThrownWithSlots(class, message, slots)) => {
                let mut text = format!("thrown {class:?} {message:?}");
                for (at, value) in slots {
                    let slot = written(ctx, value, r"Core\Json::encode")
                        .unwrap_or_else(|fault| format!("unwritable {fault:?}"));
                    text.push_str(&format!(" | {at} {slot}"));
                    #[expect(unsafe_code, reason = "the fault owned its one reference")]
                    drop(unsafe { OwnedValue::from_raw(value) });
                }
                text
            }
            Err(fault) => format!("fault {fault:?}"),
        }
    }

    /// The typed decode and the generic one agree on every document: the
    /// same value, or the same issues with the same paths and messages in the
    /// same order. The documents are drawn from a fixed seed over every wire
    /// type, missing and extra keys, wrong types, nulls, nesting and lists.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_typed_decode_agrees_with_the_generic_decode_on_every_document() {
        let (class, shape) = every_type_shape();
        let member = r"Core\Json::decodeAs";
        // Each document costs about four seconds under Miri on a CI runner, so
        // Miri runs 8 of them and the native run keeps the 2,000 that reach
        // every state of every key. Miri's 8 come from a seed whose draw
        // reaches 70 of those states, a list of objects, an undeclared key and
        // a reversed order, and two of them decode.
        let (seed, cases, least) = if cfg!(miri) {
            (0xc672_e244_360d_a76e, 8, 2)
        } else {
            (0x2545_f491_4f6c_dd1d, 2_000, 10)
        };
        let mut state: u64 = seed;
        let mut next = |below: usize| -> usize {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % u64::try_from(below.max(1)).unwrap_or(1)).unwrap_or(0)
        };
        let mut decoded = 0;
        for case in 0..cases {
            let list = next(4) == 0;
            let text = if list {
                let count = next(4);
                let objects: Vec<String> = (0..count).map(|_| drawn_object(&mut next)).collect();
                format!("[{}]", objects.join(","))
            } else {
                drawn_object(&mut next)
            };
            let mut ctx = nvs_runtime::Ctx::buffered();
            #[expect(
                unsafe_code,
                reason = "`every_type_shape` keeps its table, so both addresses outlive the decode"
            )]
            let typed = unsafe {
                decode_as(
                    &mut ctx,
                    class,
                    Some(shape),
                    &text,
                    DEFAULT_MAX_DEPTH_U32,
                    list,
                    member,
                )
            };
            let typed = shown(&mut ctx, typed);
            let lists = Lists::default();
            let generic =
                match read_polled(&ctx, member, &text, DEFAULT_MAX_DEPTH_U32, Some(&lists)) {
                    Err(fault) => Err(fault),
                    Ok(Err(why)) => {
                        let message = format!("{member}(): {why}");
                        Err(crate::issue::parse_error("", message))
                    }
                    #[expect(
                        unsafe_code,
                        reason = "the same kept addresses, and the document this frame owns"
                    )]
                    Ok(Ok(document)) => unsafe {
                        hydrate(
                            &mut ctx,
                            class,
                            Some(shape),
                            document,
                            list,
                            Reading::Wire(&lists),
                            member,
                        )
                    },
                };
            let generic = shown(&mut ctx, generic);
            assert!(!typed.contains("unwritable"), "case {case}: {typed}");
            assert_eq!(typed, generic, "case {case}: {text}");
            decoded += usize::from(typed.starts_with("ok {"));
        }
        // The seed reaches the success path too, not only the issues.
        assert!(decoded >= least, "only {decoded} objects decoded");
    }

    /// An object whose fields are all scalars arrives from the parse already
    /// built, and its slots are popped at its closing brace. A parse that fails
    /// after such an object frees it, so the thread's balance is back where it
    /// started.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_scalar_object_is_built_at_its_closing_brace_and_freed_by_a_later_failure() {
        let keys = ["a", "b"];
        let (class, shape) = int_shape(&keys);
        let mut ctx = nvs_runtime::Ctx::buffered();
        let lists = Lists::default();
        #[expect(
            unsafe_code,
            reason = "`int_shape` keeps its table, so both addresses outlive the parse"
        )]
        let contract = unsafe { Contract::new(class, Some(shape)) }.over(Reading::Wire(&lists));
        let read = |ctx: &mut nvs_runtime::Ctx, text: &str| {
            let mut builder = Builder::new(ctx);
            let found = read_against(
                text,
                DEFAULT_MAX_DEPTH_U32,
                contract,
                true,
                &mut builder,
                None,
            );
            let open = builder.slots.len();
            (
                found.map(|found| match found {
                    Found::List(ref items) => items
                        .iter()
                        .map(|item| matches!(item, Found::Built(_)))
                        .collect::<Vec<_>>(),
                    _ => Vec::new(),
                }),
                open,
            )
        };

        let (built, open) = read(&mut ctx, r#"[{"a":1,"b":2},{"b":4,"a":3}]"#);
        assert_eq!(
            built.ok(),
            Some(vec![true, true]),
            "each object arrives built"
        );
        assert_eq!(open, 0, "each object's slots are popped");

        let before = nvs_runtime::budget::live_bytes();
        let (failed, _) = read(&mut ctx, r#"[{"a":1,"b":2},{"b":4,"a":3},{"a":"#);
        assert!(failed.is_err(), "an unclosed object is not a document");
        drop(failed);
        assert_eq!(
            nvs_runtime::budget::live_bytes(),
            before,
            "the two instances built before the failure are freed"
        );
    }

    /// `decodeAs` refuses a key written twice in one object as
    /// [`a_repeated_key_is_refused_and_named`] shows `decode` does, whether
    /// or not the class declares the key, and at any depth.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_decode_as_refuses_a_repeated_key_the_class_does_not_declare() {
        let (class, shape) = codec_class("Money", "amount", CodecTy::Decimal);
        let (nested, nested_shape) = nested_shape_class();
        let mut ctx = nvs_runtime::Ctx::buffered();
        for (class, shape, document, key) in [
            (
                class,
                shape,
                r#"{"amount":"1","extra":1,"extra":2}"#,
                "extra",
            ),
            (
                class,
                shape,
                r#"{"extra":[1],"amount":"1","extra":{"a":1}}"#,
                "extra",
            ),
            (class, shape, r#"{"amount":"1","amount":"2"}"#, "amount"),
            (nested, nested_shape, r#"{"meta":{"n":1,"n":2}}"#, "n"),
            (nested, nested_shape, r#"{"meta":{"n":1,"x":1,"x":1}}"#, "x"),
        ] {
            #[expect(
                unsafe_code,
                reason = "both helpers keep their tables, so every address outlives \
                          the decode"
            )]
            let outcome = unsafe {
                decode_as(
                    &mut ctx,
                    class,
                    Some(shape),
                    document,
                    DEFAULT_MAX_DEPTH_U32,
                    false,
                    r"Core\Json::decodeAs",
                )
            };
            // The debug form escapes the message's quotes, so they are taken
            // out before the message is compared.
            let why = match outcome {
                Ok(_) => panic!("`{document}` repeats `{key}`"),
                Err(why) => format!("{why:?}").replace('\\', ""),
            };
            assert!(why.contains("Parse"), "{why}");
            assert!(
                why.contains(&format!(r#"the key "{key}" appears twice in one object"#)),
                "{why}"
            );
        }
    }

    /// A JSON object that follows an undeclared JSON list is still an object.
    ///
    /// The undeclared list is freed during the parse, and the object built next
    /// can take its address. `Lists` is keyed by address, so a noted undeclared
    /// list would make the object read as a list and fill an `array<int>`.
    // covers: Core\Json::decodeAs
    #[test]
    fn an_object_after_an_undeclared_list_is_not_read_as_a_list() {
        let field = || CodecField {
            key: "tags".to_owned(),
            slot: 0,
            param: Some(0),
            ty: CodecTy::List,
            element: Some(nvs_runtime::CodecElement::leaf(CodecTy::Int)),
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        };
        let mut table = ClassTable::new();
        let id = table.define("Tagged", &["tags"], &[]);
        table.set_codec(
            id,
            vec![field()],
            1,
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let shape = table.define_shape_codec(
            vec![field()],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let table = kept(table);
        let mut ctx = nvs_runtime::Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "the table is kept, so both addresses outlive the decode"
        )]
        let outcome = unsafe {
            decode_as(
                &mut ctx,
                table.desc(id),
                Some(shape),
                r#"{"extra":[1],"tags":{"0":1}}"#,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        let why = match outcome {
            Ok(_) => panic!("a JSON object filled an `array<int>` field"),
            Err(why) => format!("{why:?}"),
        };
        assert!(
            why.contains("1 value(s) of `Tagged` did not match"),
            "{why}"
        );
    }

    #[test]
    fn nesting_past_the_cap_is_refused() {
        // Verified against `json_decode($j, true, $d)` case for case: a scalar
        // document is depth 1, so `[]` needs 2 and `[[1]]` needs 3.
        let scalar = decoded("1", 1);
        assert!(scalar.is_ok());
        assert!(decoded("[]", 1).is_err());
        let empty = decoded("[]", 2);
        assert!(empty.is_ok());
        let one = decoded("[1]", 2);
        assert!(one.is_ok());
        let nested = decoded("[[1]]", 3);
        assert!(nested.is_ok());
        let made: Vec<Value> = [scalar, empty, one, nested].into_iter().flatten().collect();
        release_all(&made);
        let why = decoded("[[1]]", 2).expect_err("two levels is past a cap of two");
        assert!(why.contains("maximumDepth"), "{why}");
    }

    /// An integer literal outside `int` throws at any length, at the column
    /// after the literal, and its message shows at most 32 digits. The two
    /// bounds of `int` still decode.
    // covers: Core\Json::decode
    #[test]
    fn an_integer_literal_outside_int_throws_at_any_length() {
        let long = "9".repeat(400);
        let shown = format!("{}...", "9".repeat(32));
        let cases = [
            (
                "9223372036854775808".to_owned(),
                "the integer 9223372036854775808 is too large for `int` at line 1 column 19"
                    .to_owned(),
            ),
            (
                "18446744073709551616".to_owned(),
                "the integer 18446744073709551616 is too large for `int` at line 1 column 20"
                    .to_owned(),
            ),
            (
                "-9223372036854775809".to_owned(),
                "the integer -9223372036854775809 is too small for `int` at line 1 column 20"
                    .to_owned(),
            ),
            (
                format!("[1,{long}]"),
                format!("the integer {shown} is too large for `int` at line 1 column 403"),
            ),
            (
                format!(r#"{{"a":-{long}}}"#),
                format!("the integer -{shown} is too small for `int` at line 1 column 406"),
            ),
        ];
        for (text, message) in cases {
            let why = read(&text, 8).expect_err(&text);
            assert_eq!(why.to_string(), message);
            assert!(
                matches!(
                    why.code(),
                    reader::Code::TooLarge(_) | reader::Code::TooSmall(_)
                ),
                "{why}"
            );
        }
        for (text, bound) in [
            ("9223372036854775807", i64::MAX),
            ("-9223372036854775808", i64::MIN),
        ] {
            let value = read(text, 8).expect(text);
            assert_eq!(value.as_int(), Some(bound));
        }
    }

    /// An untyped decode makes one allocation per object key: the key, built
    /// once as the string the array stores. The rest is the object's own
    /// growth, which doubles, so it barely changes from 1,000 keys to 16,000.
    // covers: Core\Json::decode
    #[test]
    #[cfg_attr(miri, ignore = "decodes 17,000 keys, which Miri runs for minutes")]
    fn an_untyped_decode_allocates_once_per_object_key_at_two_sizes() {
        let mut rest = Vec::new();
        for keys in [1_000, 16_000] {
            let members: Vec<String> = (0..keys).map(|n| format!(r#""key-{n:05}":{n}"#)).collect();
            let text = format!("{{{}}}", members.join(","));
            let ctx = nvs_runtime::Ctx::buffered();
            let before = nvs_runtime::budget::allocations();
            let value = read(&text, DEFAULT_MAX_DEPTH_U32).expect("the object decodes");
            let made = nvs_runtime::budget::allocations() - before;
            #[expect(unsafe_code, reason = "this frame holds the only reference")]
            drop(unsafe { OwnedValue::from_raw(value) });
            drop(ctx);
            assert!(made >= keys, "{keys} keys made {made} allocations");
            rest.push(made - keys);
        }
        assert!(rest[0] <= 64, "{rest:?}");
        assert!(rest[1] <= rest[0] + 16, "{rest:?}");
    }

    /// A float decodes to the nearest `f64`, so the text `encode` writes for
    /// it decodes back to the same value. The first number is the one the
    /// `json` fuzz target found decoding one step low.
    // covers: Core\Json::decode
    #[test]
    fn a_float_decodes_to_the_nearest_f64() {
        for text in [
            "8888888388888831.0",
            "8888888388888830.8008000400",
            "0.1",
            "2.2250738585072014e-308",
        ] {
            let value = decoded(text, 8).expect("a float");
            let expected: f64 = text.parse().expect("Rust's parse rounds to nearest");
            assert_eq!(
                value.as_float().map(f64::to_bits),
                Some(expected.to_bits()),
                "{text}"
            );
        }
    }

    /// The member as a program calls it, option bag included: a document
    /// comes back as the value it spells, the `maximumDepth` it was handed is the
    /// one applied, and a `maximumDepth` outside `1..=DEPTH_CEILING` is refused
    /// before the text is read at all.
    // covers: Core\Json::decode
    #[test]
    fn decode_applies_the_depth_it_is_handed_and_refuses_one_outside_the_ceiling() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut ask = |text: &str, max: u64| {
            let args = [Value::text(text), Value::uint(max)];
            let answer = nvs_runtime::call(nvs_core_json_decode::HELPER, &mut ctx, &args);
            let why = ctx
                .take_pending()
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_default();
            for argument in args {
                #[expect(unsafe_code, reason = "the argument list owns the one reference")]
                drop(unsafe { OwnedValue::from_raw(argument) });
            }
            (answer, why)
        };

        let (answer, _) = ask(r#"{"id":7,"tags":["a","b"],"ok":true,"none":null}"#, 3);
        let value = answer.expect("a document inside its depth decodes");
        assert_eq!(
            encoded(value).as_deref(),
            Ok(r#"{"id":7,"tags":["a","b"],"ok":true,"none":null}"#)
        );
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });

        // The same document one level short of what it needs.
        let (answer, _) = ask(r#"{"tags":["a"]}"#, 2);
        assert!(answer.is_err(), "a list inside an object is depth 3");

        for outside in [0, DEPTH_CEILING + 1] {
            let (answer, why) = ask("1", outside);
            assert!(
                answer.is_err(),
                "a `maximumDepth` of {outside} was accepted"
            );
            assert!(why.contains("outside 1..=1024"), "{why}");
        }
    }

    /// The member as a program calls it, option bag included: `pretty` is
    /// `serde_json`'s own two-space profile, `escapeUnicode` rewrites each
    /// non-ASCII character as its `\u` escape and nothing else, and a
    /// non-finite `float` is refused rather than written as text no JSON
    /// reader accepts.
    // covers: Core\Json::encode
    #[test]
    fn encode_applies_both_options_and_refuses_a_non_finite_float() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut ask = |value: Value, pretty: bool, escape: bool| {
            let args = [value, Value::bool(pretty), Value::bool(escape)];
            let answer = nvs_runtime::call(nvs_core_json_encode::HELPER, &mut ctx, &args);
            let why = ctx
                .take_pending()
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_default();
            let text = answer.map(|written| {
                let text = String::from_utf8(
                    written
                        .as_str_bytes()
                        .expect("encode answers a string")
                        .to_vec(),
                )
                .expect("a JSON document is UTF-8");
                #[expect(unsafe_code, reason = "this frame holds the only reference")]
                drop(unsafe { OwnedValue::from_raw(written) });
                text
            });
            for argument in args {
                #[expect(unsafe_code, reason = "the argument list owns the one reference")]
                drop(unsafe { OwnedValue::from_raw(argument) });
            }
            (text, why)
        };
        let document = |text: &str| decoded(text, 8).expect("the fixture is valid JSON");

        let (text, _) = ask(document("{\"a\":[1,\"\u{e9}\"]}"), false, false);
        assert_eq!(text.as_deref(), Ok("{\"a\":[1,\"\u{e9}\"]}"));

        let (text, _) = ask(document("{\"a\":[1,\"\u{e9}\"]}"), true, false);
        assert_eq!(
            text.as_deref(),
            Ok("{\n  \"a\": [\n    1,\n    \"\u{e9}\"\n  ]\n}")
        );

        let (text, _) = ask(document("{\"a\":[1,\"\u{e9}\"]}"), false, true);
        assert_eq!(text.as_deref(), Ok("{\"a\":[1,\"\\u00e9\"]}"));

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let (text, why) = ask(Value::float(bad), false, false);
            assert!(text.is_err(), "{bad} was written as {text:?}");
            assert!(why.starts_with("Core\\Json::encode(): "), "{why}");
        }
    }

    /// The member as a program calls it: a well-formed document answers
    /// `true`, and malformed text, a nesting one level past the default depth
    /// and an integer past `int` each answer `false` without a throw — the
    /// depth asserted on both sides of `DEFAULT_MAX_DEPTH`.
    // covers: Core\Json::isValid
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn is_valid_answers_false_rather_than_throwing_and_holds_the_default_depth() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut ask = |text: &str| {
            let args = [Value::text(text)];
            let answer = nvs_runtime::call(nvs_core_json_is_valid::HELPER, &mut ctx, &args)
                .expect("isValid never throws for text");
            assert!(
                ctx.take_pending().is_none(),
                "{text:?} left a pending throw"
            );
            for argument in args {
                #[expect(unsafe_code, reason = "the argument list owns the one reference")]
                drop(unsafe { OwnedValue::from_raw(argument) });
            }
            answer.as_bool()
        };

        assert_eq!(ask(r#"{"id":7,"tags":["a","b"],"ok":true}"#), Some(true));
        assert_eq!(ask("9223372036854775807"), Some(true));
        for bad in ["", "{id:7}", "[1,]", "{} {}", "9223372036854775808"] {
            assert_eq!(ask(bad), Some(false), "{bad:?} was called valid");
        }

        // A scalar is depth 1 and each bracket adds one.
        let nest = |brackets: usize| format!("{}1{}", "[".repeat(brackets), "]".repeat(brackets));
        assert_eq!(ask(&nest(DEFAULT_MAX_DEPTH_U32 as usize - 1)), Some(true));
        assert_eq!(ask(&nest(DEFAULT_MAX_DEPTH_U32 as usize)), Some(false));
    }

    /// A well-formed object whose keys do not fit under a 1 MiB limit stops
    /// the request with the memory limit's `FATAL`. It is never answered
    /// `false`, which a program would read as "the text is not JSON".
    // covers: Core\Json::isValid
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn is_valid_finds_a_repeated_key_after_an_object_with_many() {
        let many: Vec<String> = (0..1000).map(|i| format!("\"k{i}\":0")).collect();
        let many = many.join(",");
        let valid = |text: String| validate(&text, 16, None).is_ok();
        assert!(valid(format!(
            "[{{{many}}},{{\"a\":0}},{{\"a\":0,\"k1\":0}}]"
        )));
        assert!(!valid(format!("[{{{many}}},{{\"a\":0,\"a\":0}}]")));
        assert!(!valid(format!("[{{\"a\":0}},{{{many},\"k999\":0}}]")));
    }

    #[test]
    fn is_valid_past_the_memory_limit_stops_the_request() {
        // The table of the keys is past the limit in both sizes.
        let (count, limit) = if cfg!(miri) {
            (1_000, 8 << 10)
        } else {
            (100_000, 1 << 20)
        };
        let keys: String = (0..count).map(|i| format!("\"k{i}\":0,")).collect();
        let document = format!("{{{keys}\"last\":0}}");
        // Made before the context, so the text is not on its balance.
        let args = [Value::text(&document)];
        drop(document);
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_memory_limit(limit);
        let answered = nvs_runtime::call(nvs_core_json_is_valid::HELPER, &mut ctx, &args);
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        assert!(
            answered.is_err(),
            "a document past the limit stops the request rather than answering {:?}",
            answered.ok().and_then(|value| value.as_bool())
        );
        let refusal = refusal.expect("a refusal leaves its message in the context");
        assert!(refusal.contains("memory limit"), "{refusal}");
        drop(ctx);
        for argument in args {
            #[expect(unsafe_code, reason = "the argument list owns the one reference")]
            drop(unsafe { OwnedValue::from_raw(argument) });
        }
    }

    /// `isValid` builds no document: a list of 100,000 strings, which `decode`
    /// cannot build under a 1 MiB limit, is answered `true` under it. Every
    /// refusal `decode` makes is still `false`.
    // covers: Core\Json::isValid
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn a_validity_test_builds_no_document() {
        let limit = 1 << 20;
        let answer = |text: &str| {
            // Made before the context, so the text is not on its balance.
            let args = [Value::text(text)];
            let mut ctx = nvs_runtime::Ctx::buffered();
            ctx.set_memory_limit(limit);
            let valid = nvs_runtime::call(nvs_core_json_is_valid::HELPER, &mut ctx, &args)
                .expect("a document that builds nothing fits under the limit")
                .as_bool()
                .expect("isValid returns a bool");
            drop(ctx);
            for argument in args {
                #[expect(unsafe_code, reason = "the argument list owns the one reference")]
                drop(unsafe { OwnedValue::from_raw(argument) });
            }
            valid
        };
        let long = format!("[{}\"a\"]", "\"a\",".repeat(100_000));
        assert!(answer(&long));
        assert!(answer("{\"a\":1,\"b\":{\"a\":2},\"c\":[{\"a\":3}]}"));
        assert!(!answer("{\"a\":1,\"a\":2}"));
        assert!(!answer("{\"a\":1,\"\\u0061\":2}"));
        assert!(!answer("[{\"k\":{\"x\":1,\"x\":2}}]"));
        assert!(!answer("[9223372036854775808]"));
        assert!(!answer("[1,]"));
        assert!(!answer("{} {}"));
        assert!(!answer("\"open"));
        assert!(answer("  7 "));
    }

    #[test]
    fn trailing_content_is_refused() {
        assert!(decoded("{} {}", 8).is_err());
        assert!(decoded("{oops}", 8).is_err());
    }

    /// `escapeUnicode` writes every non-ASCII character as a `\u` escape, a
    /// surrogate pair past U+FFFF, and leaves ASCII as it is.
    #[test]
    fn escaping_touches_only_what_is_outside_ascii() {
        let ascii = Profile {
            pretty: false,
            ascii: true,
        };
        let string = |text: &str| sink_written(ascii, |sink| sink.string(text));
        assert_eq!(string("a1"), "\"a1\"");
        assert_eq!(string("\u{e9}"), "\"\\u00e9\"");
        assert_eq!(string("\u{1f600}"), "\"\\ud83d\\ude00\"");
        assert_eq!(string("\u{2028}<"), "\"\\u2028\\u003c\"");
    }

    /// What one series of [`Sink`] calls writes under `profile`.
    fn sink_written(profile: Profile, write: impl FnOnce(&mut Sink)) -> String {
        let mut sink = Sink::new(profile);
        write(&mut sink);
        String::from_utf8(sink.out.joined().unwrap_or_default()).expect("the writer writes UTF-8")
    }

    /// Every non-ASCII character of `text` as its `\u` escape: the post-pass
    /// `escapeUnicode` once was, kept as the oracle of the one-pass writer.
    /// Sound over a whole document, because JSON has non-ASCII bytes only
    /// inside its strings.
    fn escape_non_ascii(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut buffer = [0_u16; 2];
        for ch in text.chars() {
            if ch.is_ascii() {
                out.push(ch);
                continue;
            }
            for unit in ch.encode_utf16(&mut buffer) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
        out
    }

    /// `serde_json`'s text for `value`, with the six characters of
    /// `rule:security/json-text-is-safe-inside-html` escaped as the writer
    /// escapes them. The crate writes each of them as itself, and only inside
    /// a string, so a replace over its text is exact.
    fn oracle_written<T: serde::Serialize + ?Sized>(value: &T) -> String {
        let text = serde_json::to_string(value).expect("the oracle writes a scalar");
        text.replace('<', "\\u003c")
            .replace('>', "\\u003e")
            .replace('&', "\\u0026")
            .replace('\'', "\\u0027")
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029")
    }

    /// Every scalar a saved seed holds, keys included, is written byte for
    /// byte as `serde_json` writes it, and as the old `escapeUnicode`
    /// post-pass wrote it. So is a table of integer and float edges.
    #[cfg_attr(miri, ignore = "reads every saved seed, which Miri runs for minutes")]
    #[test]
    fn every_scalar_is_written_as_the_oracle_writes_it() {
        fn leaves(value: &serde_json::Value, out: &mut Vec<serde_json::Value>) {
            match value {
                serde_json::Value::Array(items) => {
                    for item in items {
                        leaves(item, out);
                    }
                }
                serde_json::Value::Object(entries) => {
                    for (key, item) in entries {
                        out.push(serde_json::Value::String(key.clone()));
                        leaves(item, out);
                    }
                }
                scalar => out.push(scalar.clone()),
            }
        }
        let ascii = Profile {
            pretty: false,
            ascii: true,
        };
        let mut scalars = Vec::new();
        let dir = nvs_repo::path("fuzz/seeds/json");
        for entry in std::fs::read_dir(&dir).expect("fuzz/seeds/json is readable") {
            let bytes = std::fs::read(entry.expect("a readable seed").path()).expect("a seed");
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                leaves(&value, &mut scalars);
            }
        }
        assert!(scalars.len() > 100, "the saved seeds hold scalars");
        for float in [
            0.0,
            -0.0,
            0.1,
            1.0,
            -1.5,
            1e15,
            1e16,
            1e21,
            1e-7,
            123_456.789,
            9_007_199_254_740_993.0,
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            f64::EPSILON,
            5e-324,
        ] {
            scalars.push(serde_json::Value::from(float));
        }
        for int in [0, 1, -1, 9, 10, -10, i64::MAX, i64::MIN] {
            scalars.push(serde_json::Value::from(int));
        }
        scalars.push(serde_json::Value::from(u64::MAX));
        scalars.push(serde_json::Value::from(
            "\u{0}\u{1f}\u{7f}\"\\/\u{2027}\u{2028}\u{2029}\u{202a}",
        ));
        let mut failed = Vec::new();
        for scalar in &scalars {
            for profile in [Profile::COMPACT, ascii] {
                let written = sink_written(profile, |sink| match scalar {
                    serde_json::Value::Null => sink.null(),
                    serde_json::Value::Bool(value) => sink.boolean(*value),
                    serde_json::Value::String(text) => sink.string(text),
                    serde_json::Value::Number(number) => {
                        if let Some(int) = number.as_i64() {
                            sink.int(int);
                        } else if let Some(uint) = number.as_u64() {
                            sink.uint(uint);
                        } else {
                            sink.float(number.as_f64().expect("a JSON number"));
                        }
                    }
                    serde_json::Value::Array(_) | serde_json::Value::Object(_) => {}
                });
                let mut expected = oracle_written(scalar);
                if profile.ascii {
                    expected = escape_non_ascii(&expected);
                }
                if written != expected {
                    failed.push(format!("{scalar:?}: wrote {written:?}, want {expected:?}"));
                }
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }

    /// Each string and key is read once per encode, under every profile, at
    /// two sizes: the bytes the escape scan reads are the bytes the strings
    /// have.
    #[cfg_attr(miri, ignore = "encodes 10,000 entries, which Miri runs for minutes")]
    #[test]
    fn a_string_is_scanned_once_per_encode_at_two_sizes() {
        for entries in [100, 10_000] {
            let mut members = Vec::new();
            let mut length = 0;
            for n in 0..entries {
                let key = format!("key-{n}");
                let text = format!("<a href='x'>\u{e9}\u{2028}{n}\u{1f600}</a>");
                length += key.len() + text.len();
                members.push(format!(
                    "{}:{}",
                    serde_json::to_string(&key).expect("a key"),
                    serde_json::to_string(&text).expect("a string")
                ));
            }
            let value =
                decoded(&format!("{{{}}}", members.join(",")), 8).expect("the document decodes");
            for pretty in [false, true] {
                for ascii in [false, true] {
                    let before = SCANNED.with(std::cell::Cell::get);
                    encoded_as(value, Profile { pretty, ascii }).expect("the value encodes");
                    let scanned = SCANNED.with(std::cell::Cell::get) - before;
                    assert_eq!(
                        scanned, length,
                        "{entries} entries, pretty {pretty}, ascii {ascii}"
                    );
                }
            }
            #[expect(unsafe_code, reason = "this frame holds the only reference")]
            drop(unsafe { OwnedValue::from_raw(value) });
        }
    }

    /// `{ escapeUnicode: true }` writes the document once, as the plain encode
    /// does: the same allocations, and the text the post-pass wrote.
    // covers: Core\Json::encode
    #[test]
    fn escape_unicode_writes_the_document_once() {
        // The writer's first chunk doubles from 64 bytes, so the padding puts
        // both texts between 128 and 256 bytes, where it grows the same times.
        let text = format!(
            "{{\"caf\u{e9}\":[\"\u{1f600}<\u{2028}\",1.5,null],\"plain\":\"{}\"}}",
            "text ".repeat(18)
        );
        let value = decoded(&text, 8).expect("the document decodes");
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut allocations = Vec::new();
        let mut written = Vec::new();
        for escape in [false, true] {
            let args = [value, Value::bool(false), Value::bool(escape)];
            let before = nvs_runtime::budget::allocations();
            let answer = nvs_runtime::call(nvs_core_json_encode::HELPER, &mut ctx, &args)
                .expect("the value encodes");
            allocations.push(nvs_runtime::budget::allocations() - before);
            written.push(
                String::from_utf8(answer.as_str_bytes().expect("a string").to_vec())
                    .expect("UTF-8"),
            );
            #[expect(unsafe_code, reason = "this frame holds the only reference")]
            drop(unsafe { OwnedValue::from_raw(answer) });
        }
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
        assert_eq!(allocations[0], allocations[1], "{allocations:?}");
        assert!(
            (129..=256).contains(&written[0].len()),
            "{}",
            written[0].len()
        );
        assert!(
            (129..=256).contains(&written[1].len()),
            "{}",
            written[1].len()
        );
        assert_eq!(written[1], escape_non_ascii(&written[0]));
        assert!(written[1].is_ascii(), "{}", written[1]);
    }

    /// The source of `Core\Json`, `json.rs` and every file under `json/`,
    /// names `serde_json` only inside a test module: the crate is the oracle
    /// of the differential tests, and every document a program sends or
    /// writes goes through the module's own reader and writer. A comment may
    /// name it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "scans every line of the module's source, which Miri runs for minutes"
    )]
    fn core_json_names_serde_json_only_in_its_tests() {
        let root = nvs_repo::path("crates/nvs-stdlib/src");
        let mut files = vec![root.join("json.rs")];
        let mut dirs = vec![root.join("json")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("a readable directory") {
                let path = entry.expect("a readable entry").path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        let mut named = Vec::new();
        for file in &files {
            // A file named `tests.rs` is a test module of its own.
            if file.file_name().is_some_and(|name| name == "tests.rs") {
                continue;
            }
            let source = std::fs::read_to_string(file).expect("a readable source file");
            for (line, text) in lines_outside_test_modules(&source) {
                let code = text.trim_start();
                if !code.starts_with("//") && code.contains("serde_json") {
                    named.push(format!("{}:{line}: {code}", file.display()));
                }
            }
        }
        assert!(files.len() >= 4, "the module's files are found: {files:?}");
        assert!(named.is_empty(), "{}", named.join("\n"));
    }

    /// Each line of `source` with its number, leaving out every
    /// `#[cfg(test)]` item: a module, a function or a `use`, up to the line
    /// that closes it at its own indent.
    fn lines_outside_test_modules(source: &str) -> Vec<(usize, &str)> {
        let mut kept = Vec::new();
        let mut lines = source.lines().enumerate();
        while let Some((at, text)) = lines.next() {
            if text.trim() != "#[cfg(test)]" {
                kept.push((at + 1, text));
                continue;
            }
            let indent = text.len() - text.trim_start().len();
            // The item the attribute is on, past any other attributes.
            for (_, item) in lines.by_ref() {
                let body = item.trim();
                if body.starts_with("#[") || body.starts_with("///") {
                    continue;
                }
                if body.ends_with(';') || body.ends_with('}') {
                    break;
                }
                for (_, inner) in lines.by_ref() {
                    let closes = inner.len() - inner.trim_start().len() == indent
                        && inner.trim_start().starts_with('}');
                    if closes {
                        break;
                    }
                }
                break;
            }
        }
        kept
    }

    /// One Novis value as the JSON document `Core\Json::encode($v)` writes,
    /// with the member's option bag and `Fault` wrapping left out: what these
    /// tests ask about is the walk and the message it produces.
    fn encoded(value: Value) -> Result<String, String> {
        encoded_as(value, Profile::COMPACT)
    }

    /// [`encoded`] under `profile`.
    fn encoded_as(value: Value, profile: Profile) -> Result<String, String> {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let walk = Reentry::new(&mut ctx);
        Encodable::document(&walk, value)
            .written(profile)
            .map(|out| {
                String::from_utf8(out.joined().unwrap_or_default())
                    .expect("the encoder writes UTF-8")
            })
            .map_err(|why| why.to_string())
    }

    /// `text` decoded and encoded again, with the decoded value released.
    fn reencoded(text: &str) -> String {
        let value = decoded(text, DEFAULT_MAX_DEPTH_U32).expect("the document decodes");
        let written = encoded(value).expect("a decoded value encodes");
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
        written
    }

    /// `<`, `>` and `&` are `\u` escapes in a value and in a key, so a string
    /// cannot close a `<script>` element or start an entity.
    // covers: Core\Json::encode
    #[test]
    fn encode_escapes_angle_brackets_and_ampersand_in_strings_and_keys() {
        assert_eq!(
            reencoded(r#"{"<a&b>":"</script><b>&amp;"}"#),
            "{\"\\u003ca\\u0026b\\u003e\":\"\\u003c/script\\u003e\\u003cb\\u003e\\u0026amp;\"}"
        );
        assert_eq!(reencoded(r#"["plain",1]"#), r#"["plain",1]"#);
    }

    /// U+2028 and U+2029 end a line in JavaScript before ES2019, so each is a
    /// `\u` escape, and a character beside them that only shares a lead byte
    /// is written as it is.
    // covers: Core\Json::encode
    #[test]
    fn encode_escapes_the_two_javascript_line_separators() {
        assert_eq!(
            reencoded("[\"a\u{2028}b\u{2029}c\"]"),
            "[\"a\\u2028b\\u2029c\"]"
        );
        assert_eq!(
            reencoded("[\"\u{2026}\u{20ac}\"]"),
            "[\"\u{2026}\u{20ac}\"]"
        );
    }

    /// `'` is a `\u` escape, so a value cannot end a single-quoted attribute.
    // covers: Core\Json::encode
    #[test]
    fn encode_escapes_the_apostrophe_for_a_single_quoted_attribute() {
        assert_eq!(
            reencoded(r#"{"it's":"' onmouseover='x"}"#),
            "{\"it\\u0027s\":\"\\u0027 onmouseover=\\u0027x\"}"
        );
    }

    /// Any JSON reader gives back the characters the escapes stand for.
    // covers: Core\Json::encode
    #[cfg_attr(
        miri,
        ignore = "the escaped text is longer than an in-place parse, and the spare stack's guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn an_escaped_text_decodes_to_the_value_it_was_made_from() {
        let original = "{\"k<'>\":\"</script>&'\u{2028}\u{2029}\\\"\"}";
        let written = reencoded(original);
        assert!(
            !written.contains(['<', '>', '&', '\'', '\u{2028}', '\u{2029}']),
            "{written}"
        );
        let read: serde_json::Value = serde_json::from_str(&written).expect("valid JSON");
        let expected: serde_json::Value = serde_json::from_str(original).expect("valid JSON");
        assert_eq!(read, expected);
        assert_eq!(reencoded(&written), written, "the escaped text is stable");
    }

    /// The pretty profile and `escapeUnicode` write the same six escapes.
    // covers: Core\Json::encode
    #[test]
    fn pretty_and_escape_unicode_output_escape_the_same_characters() {
        let text = "{\"<k>\":[\"&'\u{2028}\u{2029}\u{e9}\"]}";
        let value = decoded(text, DEFAULT_MAX_DEPTH_U32).expect("the document decodes");
        let mut ctx = nvs_runtime::Ctx::buffered();
        let walk = Reentry::new(&mut ctx);
        let pretty = Encodable::document(&walk, value)
            .written(Profile {
                pretty: true,
                ascii: false,
            })
            .map(|out| String::from_utf8(out.joined().unwrap_or_default()).expect("UTF-8"))
            .expect("the value encodes");
        assert_eq!(
            pretty,
            "{\n  \"\\u003ck\\u003e\": [\n    \"\\u0026\\u0027\\u2028\\u2029\u{e9}\"\n  ]\n}"
        );
        let ascii = encoded_as(
            value,
            Profile {
                pretty: false,
                ascii: true,
            },
        )
        .expect("the value encodes");
        assert_eq!(
            ascii,
            "{\"\\u003ck\\u003e\":[\"\\u0026\\u0027\\u2028\\u2029\\u00e9\"]}"
        );
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// A class whose slots are `fields`, each carrying a `mixed` wire key of
    /// its own name — the smallest thing [`Stack::object`] will walk, since a
    /// class with an empty codec is refused before a field is read.
    ///
    /// The table is [`kept`] because a [`ClassDesc`]'s *address* is its
    /// identity and has to outlive every instance made from it.
    fn holder_class(name: &str, fields: &[&str]) -> *const ClassDesc {
        declared(name, fields, Vec::new())
    }

    /// [`holder_class`]'s class with a `toJson` of its own, whose body is
    /// `code` — the smallest thing the encoder's hand-written door will call.
    ///
    /// The derived field list is recorded beside it exactly as
    /// [`holder_class`]'s is, because a class carrying `#[Json\Derive]` *and*
    /// writing this half is the case the precedence is about: the member is
    /// read first and that list is never reached.
    fn writing_class(name: &str, fields: &[&str], code: nvs_runtime::NvsFn) -> *const ClassDesc {
        declared(
            name,
            fields,
            vec![nvs_runtime::MethodRow {
                name: ENCODE.into(),
                code: (code as *const ()).cast::<u8>(),
                // The receiver is slot 0 and is not a declared parameter, so a
                // nullary member declares none — `nvs_runtime::MethodRow`'s
                // own terms, and what `toJson(): mixed` is.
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
        )
    }

    thread_local! {
        /// Every table a helper here built on this thread, freed when the
        /// test's thread ends. Each is boxed so its address stays put as the
        /// list grows.
        #[expect(clippy::vec_box, reason = "a table's address is handed out as `&'static`")]
        static KEPT: std::cell::RefCell<Vec<Box<ClassTable>>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Moves `table` into [`KEPT`] and gives a reference to it. The table is
    /// freed when this thread ends, so every value made from one of its
    /// classes is released before the test returns.
    #[expect(
        unsafe_code,
        reason = "the box is in `KEPT` until this thread ends, and nothing moves or drops \
                  it before then, so the reference is live for every caller on this thread, \
                  each of which releases what it made from the table before it returns"
    )]
    fn kept(table: ClassTable) -> &'static ClassTable {
        // The pointer is taken from the box once it is in `KEPT`, because
        // moving a box makes every pointer taken before the move invalid.
        let at = KEPT.with(|kept| {
            let mut kept = kept.borrow_mut();
            kept.push(Box::new(table));
            let last = kept.len() - 1;
            std::ptr::from_ref::<ClassTable>(&*kept[last])
        });
        unsafe { &*at }
    }

    /// The class both of those are: `fields` as the object's slots and as its
    /// derived codec, `methods` as its method table, [`kept`] for
    /// [`holder_class`]'s reason.
    fn declared(
        name: &str,
        fields: &[&str],
        methods: Vec<nvs_runtime::MethodRow>,
    ) -> *const ClassDesc {
        let mut table = ClassTable::new();
        let id = table.define(name, fields, &[]);
        let codec: Vec<CodecField> = fields
            .iter()
            .enumerate()
            .map(|(slot, key)| CodecField {
                key: (*key).to_owned(),
                slot,
                param: Some(slot),
                ty: CodecTy::Mixed,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: true,
                required: true,
                default: None,
            })
            .collect();
        // One entry per field, null throughout: the encoder reads a field's key
        // and slot and never its class or its contract, so nothing here
        // resolves either.
        let classes = vec![std::ptr::null(); codec.len()];
        let shapes = vec![std::ptr::null(); codec.len()];
        table.set_codec(id, codec, fields.len(), classes, shapes);
        #[expect(
            unsafe_code,
            reason = "each row's address is a function of this test that reads the slots \
                      the row declares, or one nothing here calls"
        )]
        unsafe {
            table.set_methods(id, methods);
        }
        let table = kept(table);
        table.desc(id)
    }

    /// A method body in the shape `nvs-codegen` emits one: slot 0 is the
    /// receiver, a compiled function **owns** its parameters — so this releases
    /// the reference it was handed, exactly as an emitted epilogue would — and
    /// what it writes to `out` is a reference the caller owns.
    #[expect(
        unsafe_code,
        reason = "a method body's signature is `nvs_runtime::NvsFn`, whose pointer \
                  contract cannot be expressed in the type"
    )]
    unsafe extern "C" fn answers_a_number(
        _ctx: *mut nvs_runtime::Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        #[expect(
            unsafe_code,
            reason = "`call_at` passes one live slot whose reference this callee owns, and \
                      a writable out-pointer"
        )]
        unsafe {
            drop(OwnedValue::from_raw(*args));
            *out = Value::int(7);
        }
        nvs_runtime::OK
    }

    /// The same shape, answering with the receiver itself — so the reference it
    /// arrived with is the one that leaves and nothing is released here.
    #[expect(unsafe_code, reason = "as `answers_a_number`'s")]
    unsafe extern "C" fn answers_its_receiver(
        _ctx: *mut nvs_runtime::Ctx,
        args: *const Value,
        out: *mut Value,
    ) -> i32 {
        #[expect(
            unsafe_code,
            reason = "`call_at` passes one live slot and a writable out-pointer"
        )]
        unsafe {
            *out = *args;
        }
        nvs_runtime::OK
    }

    /// `rule:core-classes/derive-generates-what-is-missing`'s encoding half at
    /// run time: a class that wrote `toJson` is written as that member answers,
    /// and what it answers with is spelled by this same walk — a `7` and not a
    /// `{"n": …}` the field list would have produced.
    #[test]
    fn a_class_that_wrote_the_encoder_is_written_through_that_member() {
        let value = instance(writing_class("Ticket", &["n"], answers_a_number));
        assert_eq!(
            encoded(value).expect("a class that wrote the encoder encodes"),
            "7"
        );
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// The precedence, asserted where the two answers differ: the class carries
    /// a derived field list **and** the member, the slot behind that list holds
    /// a value the document would show, and the document is the member's answer
    /// — so a walk that read the list first fails here while still looking
    /// right on a class that has only one of the two.
    #[test]
    fn a_written_encoder_is_read_before_the_derived_field_list() {
        let value = instance(writing_class("Row", &["n"], answers_a_number));
        set_property(value, 0, Value::int(3));
        let document = encoded(value).expect("a class that wrote the encoder encodes");
        assert_eq!(
            document, "7",
            "the derived field list would have written `n`"
        );
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// A member answering with the object it was called on is the cycle
    /// `rule:classes/an-encoder-ends-a-cycle-by-identity` already ends, because
    /// the answer is walked as a *child* of the value it came from. What this
    /// pins is that the walk ends at all: the alternative is a descent with no
    /// bottom, which is the native stack and not a refusal.
    #[test]
    fn a_member_answering_with_its_own_receiver_ends_at_the_cycle() {
        let value = instance(writing_class("Loop", &["n"], answers_its_receiver));
        let why = encoded(value).expect_err("a member answering with its receiver has no encoding");
        assert!(why.contains("the document"), "{why}");
        assert!(why.contains("already inside"), "{why}");
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// A class of one field of wire type `ty`, carrying that field twice: as
    /// the class's own derived codec, which is what [`Encodable`] reads, and
    /// as the inline-shape contract handed to [`decode_as`].
    ///
    /// The contract is what makes the pair testable in one frame. It sends the
    /// decode through [`build_shape`], which writes slots directly, so nothing
    /// here needs the compiled constructor the class door would call.
    ///
    /// Kept for [`holder_class`]'s reason: a [`ClassDesc`]'s address is its
    /// identity, and it has to outlive every instance made from it.
    fn codec_class(
        name: &str,
        key: &str,
        ty: CodecTy,
    ) -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        codec_class_of(name, key, ty, None)
    }

    /// [`codec_class`], with the field's class label, which a
    /// [`CodecTy::ValueText`] field needs to say which text it reads.
    fn codec_class_of(
        name: &str,
        key: &str,
        ty: CodecTy,
        class: Option<&str>,
    ) -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        let field = || CodecField {
            key: key.to_owned(),
            slot: 0,
            param: Some(0),
            ty,
            element: None,
            class: class.map(str::to_owned),
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        };
        let mut table = ClassTable::new();
        let id = table.define(name, &[key], &[]);
        table.set_codec(
            id,
            vec![field()],
            1,
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        // The contract is boxed inside the table, so its address survives the
        // move into `kept` below unchanged — which is what lets it be taken first.
        let shape = table.define_shape_codec(
            vec![field()],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let table = kept(table);
        (table.desc(id), shape)
    }

    /// A shape of one field that is itself a shape: the outer descriptor and
    /// contract, with the inner pair resolved into the outer field the way
    /// `nvs-codegen` resolves a [`CodecTy::Shape`]'s two pointers.
    ///
    /// [`nvs_runtime::CodecField::shape`] is written as the key a compiled unit
    /// would carry, though nothing reads it here: at run time the field is the
    /// resolved address beside it, and the key is what the relocation was
    /// derived from a crate earlier.
    ///
    /// Kept for [`holder_class`]'s reason, which both contracts inherit: they
    /// are boxed inside the table that owns them.
    fn nested_shape_class() -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        let field = |key: &str, ty, class: Option<&str>, shape: Option<&str>| CodecField {
            key: key.to_owned(),
            slot: 0,
            param: Some(0),
            ty,
            element: None,
            class: class.map(str::to_owned),
            cases: None,
            allowed: None,
            shape: shape.map(str::to_owned),
            nullable: false,
            required: true,
            default: None,
        };
        let mut table = ClassTable::new();
        let inner_id = table.define("$shape{n}", &["n"], &[]);
        let inner = table.define_shape_codec(
            vec![field("n", CodecTy::Int, None, None)],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let outer_id = table.define("$shape{meta}", &["meta"], &[]);
        let inner_desc = table.desc(inner_id);
        let outer = table.define_shape_codec(
            vec![field(
                "meta",
                CodecTy::Shape,
                Some("$shape{n}"),
                Some("$codec{n:Int}"),
            )],
            vec![inner_desc],
            vec![inner],
        );
        let table = kept(table);
        (table.desc(outer_id), outer)
    }

    /// [`nested_shape_class`] with a list between the two: a shape whose one
    /// field, `items`, is a list of `{n: int}` shapes.
    ///
    /// Kept for [`holder_class`]'s reason.
    fn listed_shape_class() -> (*const ClassDesc, *const nvs_runtime::ShapeCodec) {
        let mut table = ClassTable::new();
        let inner_id = table.define("$shape{n}", &["n"], &[]);
        let inner = table.define_shape_codec(
            vec![CodecField {
                key: "n".to_owned(),
                slot: 0,
                param: Some(0),
                ty: CodecTy::Int,
                element: None,
                class: None,
                cases: None,
                allowed: None,
                shape: None,
                nullable: false,
                required: true,
                default: None,
            }],
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let outer_id = table.define("$shape{items}", &["items"], &[]);
        let inner_desc = table.desc(inner_id);
        let outer = table.define_shape_codec(
            vec![CodecField {
                key: "items".to_owned(),
                slot: 0,
                param: Some(0),
                ty: CodecTy::List,
                element: Some(nvs_runtime::CodecElement::leaf(CodecTy::Shape)),
                class: Some("$shape{n}".to_owned()),
                cases: None,
                allowed: None,
                shape: Some("$codec{n:Int}".to_owned()),
                nullable: false,
                required: true,
                default: None,
            }],
            vec![inner_desc],
            vec![inner],
        );
        let table = kept(table);
        (table.desc(outer_id), outer)
    }

    /// Decodes `text` against `class` and `shape`, and returns whether it
    /// decoded. The value or the fault is dropped before this returns.
    fn decodes(class: *const ClassDesc, shape: *const nvs_runtime::ShapeCodec, text: &str) -> bool {
        let mut ctx = nvs_runtime::Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "every helper here keeps its table, so both addresses outlive the decode"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                text,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        match decoded {
            Ok(value) => {
                #[expect(unsafe_code, reason = "this frame holds the only reference")]
                drop(unsafe { OwnedValue::from_raw(value) });
                true
            }
            Err(fault) => {
                // A fault's slots are released by whoever throws it, and this
                // frame throws nothing.
                if let Fault::ThrownWithSlots(_, _, slots) = fault {
                    for (_, value) in slots {
                        #[expect(unsafe_code, reason = "the fault owned its one reference")]
                        drop(unsafe { OwnedValue::from_raw(value) });
                    }
                }
                false
            }
        }
    }

    /// An object that nests another, directly or through a list, arrives from
    /// the parse already built, and every slot is popped by the time the parse
    /// ends. The inner instance is the outer one's property.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_typed_decode_builds_each_object_when_its_closing_brace_is_read() {
        let lists = Lists::default();
        for ((class, shape), text) in [
            (nested_shape_class(), r#"{"meta":{"n":1}}"#),
            (listed_shape_class(), r#"{"items":[{"n":1},{"n":2}]}"#),
        ] {
            let mut ctx = nvs_runtime::Ctx::buffered();
            #[expect(
                unsafe_code,
                reason = "both helpers keep their tables, so the addresses outlive the parse"
            )]
            let contract = unsafe { Contract::new(class, Some(shape)) }.over(Reading::Wire(&lists));
            let mut builder = Builder::new(&mut ctx);
            let found = read_against(
                text,
                DEFAULT_MAX_DEPTH_U32,
                contract,
                false,
                &mut builder,
                None,
            )
            .map_err(|why| why.to_string())
            .expect("the document parses");
            assert_eq!(builder.slots.len(), 0, "{text} leaves no slot open");
            let Found::Built(value) = &found else {
                panic!("{text} arrives built");
            };
            let ptr = value.obj_ptr().expect("a built shape is an object");
            #[expect(
                unsafe_code,
                reason = "the value owns a reference to a live allocation, and the rebuilt \
                          handle is never dropped, so nothing is released twice"
            )]
            let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
            let inner = object.field(0);
            assert!(
                inner.obj_ptr().is_some() || inner.array_ptr().is_some(),
                "{text}'s property is the inner instance or a list of them"
            );
            drop(found);
        }
        let (class, shape) = nested_shape_class();
        assert!(decodes(class, shape, r#"{"meta":{"n":1}}"#));
    }

    /// A parse that fails after objects were built frees every one of them,
    /// whether it fails at the end of the text or at a repeated key. The
    /// thread's balance is back where it started.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_failure_after_built_objects_frees_every_one_of_them() {
        let (class, shape) = nested_shape_class();
        assert!(decodes(class, shape, r#"{"meta":{"n":1}}"#));
        let before = nvs_runtime::budget::live_bytes();
        for text in [
            r#"{"meta":{"n":1},"x":"#,
            r#"{"meta":{"n":1},"meta":{"n":2}}"#,
        ] {
            assert!(!decodes(class, shape, text), "{text} does not decode");
            assert_eq!(
                nvs_runtime::budget::live_bytes(),
                before,
                "{text}: every instance built before the failure is freed"
            );
        }
    }

    /// A parse that fails inside a list frees the elements built before the
    /// failure, and the list that held them.
    // covers: Core\Json::decodeAs
    #[test]
    fn a_failure_inside_a_list_frees_the_elements_built_before_it() {
        let (class, shape) = listed_shape_class();
        assert!(decodes(class, shape, r#"{"items":[{"n":1},{"n":2}]}"#));
        // The first parse error after a list's comma allocates once for the
        // thread, so it is made before the balance is read.
        assert!(!decodes(class, shape, r#"{"items":[{"n":1},"#));
        let before = nvs_runtime::budget::live_bytes();
        for text in [
            r#"{"items":[{"n":1},{"n":2},{"n":"#,
            r#"{"items":[{"n":1},{"n":2},{"n":3,"n":4}]}"#,
        ] {
            assert!(!decodes(class, shape, text), "{text} does not decode");
            assert_eq!(
                nvs_runtime::budget::live_bytes(),
                before,
                "{text}: every element built before the failure is freed"
            );
        }
    }

    /// A typed decode of many objects under a 1 MiB limit stops at the limit,
    /// and the fault names the memory limit: the parse's own ask or the
    /// budget's breach. `build_object`'s fallback text is never what the
    /// program sees.
    // covers: Core\Json::decodeAs
    #[cfg_attr(
        miri,
        ignore = "a document this long parses on the spare stack, whose guard page needs \
                  `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn a_typed_decode_past_the_memory_limit_reports_the_limit() {
        let (class, shape) = listed_shape_class();
        let limit = 1 << 20;
        let text = format!(
            "{{\"items\":[{}{{\"n\":1}}]}}",
            "{\"n\":1},".repeat(100_000)
        );
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_memory_limit(limit);
        #[expect(
            unsafe_code,
            reason = "every helper here keeps its table, so both addresses outlive the decode"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                &text,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        let Err(fault) = decoded else {
            panic!("a document past the limit does not decode");
        };
        let message = format!("{fault:?}");
        assert!(message.contains("memory limit"), "{message}");
        assert!(!message.contains("decoded document"), "{message}");
        if let Fault::ThrownWithSlots(_, _, slots) = fault {
            for (_, value) in slots {
                #[expect(unsafe_code, reason = "the fault owned its one reference")]
                drop(unsafe { OwnedValue::from_raw(value) });
            }
        }
        assert!(
            ctx.memory_peak() < 2 * limit,
            "the decode stopped at the limit: peak {}",
            ctx.memory_peak()
        );
    }

    /// `rule:types/decimal`'s exactness reaches roughly 29 significant digits and
    /// a JSON number is an `f64` in every reader there is, so the wire form is
    /// a string — asserted at a width the `f64` spelling demonstrably cannot
    /// hold, decoded into a `decimal` field and written back byte for byte.
    // covers: Core\Json::decodeAs
    #[test]
    fn decode_as_fills_a_decimal_field_from_the_numbers_own_digits() {
        const DIGITS: &str = "1234567890123456789.012345";

        // The bound this spelling exists for, on the other side: these digits
        // through a `float` are a different number, so a document holding them
        // as one could not be read back as what was written.
        assert_ne!(
            DIGITS
                .parse::<f64>()
                .expect("the digits are a float too")
                .to_string(),
            DIGITS,
            "an `f64` that held these digits would make the string spelling pointless"
        );

        let (class, shape) = codec_class("Money", "amount", CodecTy::Decimal);
        let document = format!("{{\"amount\":\"{DIGITS}\"}}");
        let mut ctx = nvs_runtime::Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "`codec_class` keeps its table, so both addresses outlive \
                      every object decoded against them"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                &document,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        let Ok(value) = decoded else {
            panic!("a `decimal` field decodes from the string spelling it is written as");
        };

        let ptr = value
            .obj_ptr()
            .expect("a decoded shape is always an object");
        #[expect(
            unsafe_code,
            reason = "the value owns a reference to a live allocation, and the \
                      rebuilt handle is never dropped, so nothing is released twice"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        let held = object
            .field(0)
            .as_decimal()
            .expect("a `decimal` field holds a decimal");
        assert_eq!(held.to_string(), DIGITS);

        // Both halves, one spelling: what the encoder writes is the document
        // the decoder was handed, down to the scale.
        assert_eq!(
            encoded(value).expect("a decoded shape re-encodes"),
            document
        );

        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// `rule:core-classes/derive-property-list`'s inline shape reached as a
    /// *field*, which is the one wire type needing **two** resolved pointers: a
    /// shape class is keyed on its field names alone, so the descriptor says
    /// which object to build and says nothing about what goes in it, and the
    /// contract beside it is the half that does.
    ///
    /// Asserted through the nested object's own slot rather than through the
    /// re-encoding alone: an encode walks the value and would print the same
    /// document for a field the decode had filled by luck.
    #[test]
    fn decode_as_fills_an_inline_shape_field() {
        let (class, shape) = nested_shape_class();
        let document = "{\"meta\":{\"n\":7}}";
        let mut ctx = nvs_runtime::Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "`nested_shape_class` keeps its table, so every address in it \
                      outlives the object decoded against them"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                document,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        let Ok(value) = decoded else {
            panic!("a shape field decodes against the contract beside its class label");
        };

        let ptr = value
            .obj_ptr()
            .expect("a decoded shape is always an object");
        #[expect(
            unsafe_code,
            reason = "the value owns a reference to a live allocation, and the \
                      rebuilt handle is never dropped, so nothing is released twice"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        let inner = object
            .field(0)
            .obj_ptr()
            .expect("a shape field holds the object its own contract built");
        #[expect(
            unsafe_code,
            reason = "the outer object owns this reference for as long as it lives, \
                      and this handle is never dropped either"
        )]
        let inner = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(inner) });
        assert_eq!(inner.field(0).as_int(), Some(7));

        // Both halves, one spelling: what the encoder writes is the document the
        // decoder was handed, nesting included.
        assert_eq!(
            encoded(value).expect("a decoded shape re-encodes"),
            document
        );

        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// An `Instant` crosses as the RFC 3339 text `$i->toIso()` renders, so the
    /// two halves are one spelling: the document names a point on the timeline,
    /// the field holds an `Instant` of exactly that point, and the encoder
    /// writes the document back. The object its two slots would spell is this
    /// runtime's storage and never the contract — the module's own
    /// *A value type crosses as text* section owns why.
    #[test]
    fn decode_as_fills_an_instant_field_from_an_rfc_3339_string() {
        const AT: &str = "2024-03-01T12:00:00Z";

        let (class, shape) = codec_class_of(
            "Event",
            "at",
            CodecTy::ValueText,
            Some(crate::time::INSTANT_NAME),
        );
        let document = format!("{{\"at\":\"{AT}\"}}");
        let mut ctx = nvs_runtime::Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "`codec_class` keeps its table, so both addresses outlive \
                      every object decoded against them"
        )]
        let decoded = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                &document,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        let Ok(value) = decoded else {
            panic!("an `Instant` field decodes from the RFC 3339 spelling it is written as");
        };

        let ptr = value
            .obj_ptr()
            .expect("a decoded shape is always an object");
        #[expect(
            unsafe_code,
            reason = "the value owns a reference to a live allocation, and the \
                      rebuilt handle is never dropped, so nothing is released twice"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        let held = object.field(0);
        assert!(
            crate::instance::is_instance(held, &crate::time::INSTANT),
            "the field holds an `Instant` rather than the text it was read from"
        );
        assert_eq!(
            crate::time::instant_iso(held).expect("a decoded `Instant` renders"),
            AT
        );

        // The other half, one spelling: what the encoder writes is the document
        // the decoder was handed.
        assert_eq!(
            encoded(value).expect("a decoded shape re-encodes"),
            document
        );

        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// A document that spells the timestamp any other way is a **bad
    /// document** and not an engine gap: a JSON number is what an epoch second
    /// would arrive as, and a civil date is text that is not RFC 3339, so both
    /// come back as the reported `ParseError` the field list accumulates rather
    /// than as the fault an undecodable wire type ends the walk with.
    #[test]
    fn an_instant_field_refuses_every_spelling_but_the_one_it_writes() {
        let (class, shape) = codec_class_of(
            "Event",
            "at",
            CodecTy::ValueText,
            Some(crate::time::INSTANT_NAME),
        );
        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut refused = |text: &str| {
            #[expect(
                unsafe_code,
                reason = "`codec_class` keeps its table, so both addresses outlive \
                          every object decoded against them"
            )]
            let outcome = unsafe {
                decode_as(
                    &mut ctx,
                    class,
                    Some(shape),
                    text,
                    DEFAULT_MAX_DEPTH_U32,
                    false,
                    r"Core\Json::decodeAs",
                )
            };
            match outcome {
                Ok(_) => panic!("`{text}` is not an `Instant`'s spelling"),
                Err(why) => format!("{why:?}"),
            }
        };

        for document in [r#"{"at":1709294400}"#, r#"{"at":"2024-03-01"}"#] {
            let why = refused(document);
            assert!(why.contains("Parse"), "{why}");
            assert!(why.contains("did not match"), "{why}");
        }
    }

    /// `document` decoded against a one-field shape whose field `when` is a
    /// [`CodecTy::ValueText`] of class `label`: the decoded object, or the
    /// failure's debug text.
    fn value_text_decoded(label: &str, document: &str) -> Result<Value, String> {
        let (class, shape) = codec_class_of("Event", "when", CodecTy::ValueText, Some(label));
        let mut ctx = nvs_runtime::Ctx::buffered();
        #[expect(
            unsafe_code,
            reason = "`codec_class_of` keeps its table, so both addresses outlive \
                      every object decoded against them"
        )]
        let outcome = unsafe {
            decode_as(
                &mut ctx,
                class,
                Some(shape),
                document,
                DEFAULT_MAX_DEPTH_U32,
                false,
                r"Core\Json::decodeAs",
            )
        };
        // The issues ride in the fault's slots, so each is written out beside
        // the message and released.
        outcome.map_err(|why| match why {
            Fault::ThrownWithSlots(class, message, slots) => {
                let mut text = format!("thrown {class:?} {message:?}");
                for (_, value) in slots {
                    let slot = written(&mut ctx, value, r"Core\Json::encode")
                        .unwrap_or_else(|fault| format!("unwritable {fault:?}"));
                    text.push_str(&format!(" | {slot}"));
                    #[expect(unsafe_code, reason = "the fault owned its one reference")]
                    drop(unsafe { OwnedValue::from_raw(value) });
                }
                text
            }
            other => format!("{other:?}"),
        })
    }

    /// The one field of an object [`value_text_decoded`] gave, read without
    /// taking a reference of its own.
    fn value_text_field(value: Value) -> Value {
        let ptr = value
            .obj_ptr()
            .expect("a decoded shape is always an object");
        #[expect(
            unsafe_code,
            reason = "the value owns a reference to a live allocation, and the \
                      rebuilt handle is never dropped, so nothing is released twice"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        object.field(0)
    }

    /// Releases the only reference a test holds.
    fn value_text_released(value: Value) {
        #[expect(unsafe_code, reason = "the caller holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    /// Each class of [`VALUE_TEXT`] decodes from its text into an instance of
    /// itself, and the encoder writes back the document it was read from.
    #[test]
    #[cfg_attr(miri, ignore = "`jiff` finds no time zone database under Miri")]
    fn value_text_round_trips_every_core_value_type() {
        let rows = [
            (crate::time::DATE_NAME, "2026-01-05"),
            (crate::time::TIME_OF_DAY_NAME, "08:30:15.25"),
            (crate::time::INSTANT_NAME, "2024-03-01T12:00:00Z"),
            (
                crate::time::DATETIME_NAME,
                "2026-01-05T08:30:00+01:00[Europe/Vienna]",
            ),
            (crate::time::DURATION_NAME, "1h30m"),
            (crate::time::ZONE_NAME, "Europe/Vienna"),
            (crate::time::ZONE_NAME, "+02:00"),
            (crate::uuid::NAME, "0190f3a2-7b1c-7def-8a12-3456789abcde"),
        ];
        // Every class on the list has a row here.
        for name in VALUE_TEXT_NAMES {
            assert!(rows.iter().any(|(label, _)| *label == name), "{name}");
        }
        for (label, text) in rows {
            let document = format!("{{\"when\":\"{text}\"}}");
            let value = value_text_decoded(label, &document)
                .unwrap_or_else(|why| panic!("`{text}` is a `{label}`: {why}"));
            let held = value_text_field(value);
            let row = value_text(Some(label)).expect("the label has a row");
            assert!(
                crate::instance::is_instance(held, row.class),
                "the field holds a `{label}`, not the text it was read from"
            );
            assert_eq!(
                encoded(value).expect("a decoded shape re-encodes"),
                document,
                "{label}"
            );
            value_text_released(value);
        }
    }

    /// A text the class does not read, and a JSON value that is not a string,
    /// are each a `ParseError` naming the field's path and the form it needs.
    #[test]
    fn value_text_refuses_a_bad_text_with_its_path() {
        let rows = [
            (crate::time::DATE_NAME, "\"2026-13-05\"", "2026-01-05"),
            (crate::time::TIME_OF_DAY_NAME, "\"25:00\"", "08:30:00"),
            (crate::time::INSTANT_NAME, "\"2024-03-01\"", "RFC 3339"),
            (
                crate::time::DATETIME_NAME,
                "\"2026-01-05T08:30:00+01:00\"",
                "[Europe/Vienna]",
            ),
            (crate::time::DURATION_NAME, "\"90 minutes\"", "1h30m"),
            (
                crate::time::ZONE_NAME,
                "\"Europe/Nowhere\"",
                "Europe/Vienna",
            ),
            (crate::uuid::NAME, "\"0190F3A2\"", "UUID"),
            (crate::time::DATE_NAME, "20260105", "2026-01-05"),
        ];
        for (label, bad, needs) in rows {
            let document = format!("{{\"when\":{bad}}}");
            let Err(why) = value_text_decoded(label, &document) else {
                panic!("{bad} is not a `{label}`");
            };
            assert!(why.contains("Parse"), "{why}");
            assert!(why.contains("when"), "the issue names its path: {why}");
            assert!(why.contains(needs), "the issue names the form: {why}");
        }
    }

    /// A `Duration` is written in the syntax `Duration::parse` reads, to the
    /// nanosecond, and a negative one refuses to encode, because `parse`
    /// refuses the `-` that `toString` writes.
    #[test]
    fn value_text_duration_writes_what_parse_reads() {
        for nanos in [0, 1, 1_500_000_000, 5_400_000_000_000, 90_061_000_000_007] {
            let value = crate::time::duration_of(nanos);
            let text = encoded(value).expect("a duration encodes");
            let inner = text
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap_or_else(|| panic!("a duration is a string: {text}"));
            assert_eq!(nvs_syntax::duration::parse(inner), Ok(nanos), "{text}");
            value_text_released(value);
        }
        let negative = crate::time::duration_of(-1);
        let why = encoded(negative).expect_err("a negative duration has no text");
        assert!(why.contains("negative"), "{why}");
        value_text_released(negative);
    }

    /// A `DateTime` keeps its zone name through a round trip, so a summer and
    /// a winter text in one zone each come back with their own offset, and a
    /// text with an offset and no `[Zone]` is refused.
    #[test]
    #[cfg_attr(miri, ignore = "`jiff` finds no time zone database under Miri")]
    fn value_text_datetime_keeps_its_zone() {
        for text in [
            "2026-07-05T08:30:00+02:00[Europe/Vienna]",
            "2026-01-05T08:30:00-05:00[America/New_York]",
        ] {
            let document = format!("{{\"when\":\"{text}\"}}");
            let value = value_text_decoded(crate::time::DATETIME_NAME, &document)
                .unwrap_or_else(|why| panic!("`{text}` is a `DateTime`: {why}"));
            let held = value_text_field(value);
            assert_eq!(crate::time::route_iso(held).as_deref(), Some(text));
            value_text_released(value);
        }
        let refused = value_text_decoded(
            crate::time::DATETIME_NAME,
            r#"{"when":"2026-07-05T08:30:00+02:00"}"#,
        );
        assert!(refused.is_err(), "a `DateTime` needs its zone");
    }

    /// An instance of `class` with every slot null, as the value holding the
    /// only reference to it.
    pub(crate) fn instance(class: *const ClassDesc) -> Value {
        #[expect(
            unsafe_code,
            reason = "`holder_class` keeps the table, so the descriptor outlives \
                      every instance made from it — `NvsObj::new`'s whole \
                      obligation"
        )]
        let object = unsafe { NvsObj::new(class) };
        Value::object(object)
    }

    /// Writes `held` into `object`'s `slot`, taking over its reference.
    ///
    /// A cycle is built value-first and property-second, so the handle has to
    /// be rebuilt from the value's own address. It is never dropped, exactly as
    /// the encoder's is: the value still owns that reference.
    fn set_property(object: Value, slot: usize, held: Value) {
        let ptr = object
            .obj_ptr()
            .expect("a `Tag::Object` value is always an object");
        #[expect(
            unsafe_code,
            reason = "the value owns a reference to a live allocation, and the \
                      rebuilt handle is never dropped, so nothing is released twice"
        )]
        let object = std::mem::ManuallyDrop::new(unsafe { NvsObj::from_raw(ptr) });
        object.set_field(slot, held);
    }

    /// `rule:classes/an-encoder-ends-a-cycle-by-identity`: the walk turns back
    /// at the first value it is already inside, and the refusal names the
    /// property that closed it rather than the depth it would have reached.
    #[test]
    fn an_object_that_holds_itself_is_refused_at_the_property_that_closes_the_cycle() {
        let holder = instance(holder_class("Holder", &["self"]));
        #[expect(
            unsafe_code,
            reason = "`holder` is live for the length of the call, and the property \
                      owns the second reference"
        )]
        let second = unsafe { OwnedValue::retained(holder) };
        set_property(holder, 0, second.into_raw());

        let why = encoded(holder).expect_err("a value that holds itself has no JSON encoding");
        assert!(why.contains("`self`"), "{why}");
        assert!(why.contains("already inside"), "{why}");

        // Nothing can drop a cycle, so the property holding the object is
        // cleared before the last reference to it goes.
        set_property(holder, 0, Value::null());
        #[expect(unsafe_code, reason = "this frame now holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(holder) });
    }

    /// The message is the chain of keys from the document to the value that
    /// closed the cycle — the thing a program can go and look at — and never
    /// the level count a depth cap would have reported.
    #[test]
    fn the_refusal_names_the_property_chain_rather_than_a_count_of_levels() {
        let outer = instance(holder_class("Outer", &["child"]));
        let inner = instance(holder_class("Inner", &["back"]));
        #[expect(
            unsafe_code,
            reason = "`outer` is live for the length of the call, and `inner`'s \
                      property owns the second reference"
        )]
        let second = unsafe { OwnedValue::retained(outer) };
        set_property(inner, 0, second.into_raw());
        set_property(outer, 0, inner);

        let why = encoded(outer).expect_err("a two-object cycle has no JSON encoding");
        assert!(why.contains("`child.back`"), "{why}");
        assert!(!why.contains("levels"), "{why}");

        set_property(inner, 0, Value::null());
        #[expect(unsafe_code, reason = "this frame now holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(outer) });
    }

    /// An array is copied where an object is referenced, so this cycle needs
    /// both: the allocation copy-on-write shares is reachable from an object
    /// inside it, and the walk ends at the array arm's own guard.
    #[test]
    fn a_cycle_that_closes_through_an_array_is_refused_at_the_same_place() {
        let holder = instance(holder_class("Row", &["items"]));
        let mut list = NvsArray::new();
        // The array takes over the reference `instance` handed back.
        list.set(NvsStr::new(b"0"), holder);
        let document = Value::array(list);
        #[expect(
            unsafe_code,
            reason = "`document` is live for the length of the call, and the property \
                      owns the second reference"
        )]
        let second = unsafe { OwnedValue::retained(document) };
        set_property(holder, 0, second.into_raw());

        let why = encoded(document).expect_err("an array inside itself has no JSON encoding");
        assert!(why.contains("`0.items`"), "{why}");
        assert!(why.contains("already inside"), "{why}");

        set_property(holder, 0, Value::null());
        #[expect(unsafe_code, reason = "this frame now holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(document) });
    }

    /// The set is the ancestor chain and never everything seen, so one object
    /// two properties hold is shared rather than cyclic — and JSON, which has
    /// no way to express sharing, writes it twice.
    #[test]
    fn one_object_held_by_two_properties_is_written_twice_rather_than_refused() {
        let pair = instance(holder_class("Pair", &["left", "right"]));
        let leaf = instance(holder_class("Leaf", &["n"]));
        set_property(leaf, 0, Value::int(7));
        #[expect(
            unsafe_code,
            reason = "`leaf` is live for the length of the call, and the second \
                      property owns the second reference"
        )]
        let second = unsafe { OwnedValue::retained(leaf) };
        set_property(pair, 0, leaf);
        set_property(pair, 1, second.into_raw());

        assert_eq!(
            encoded(pair).expect("a shared value is not a cycle"),
            r#"{"left":{"n":7},"right":{"n":7}}"#
        );

        #[expect(
            unsafe_code,
            reason = "this frame holds the only reference to the pair"
        )]
        drop(unsafe { OwnedValue::from_raw(pair) });
    }

    /// `levels` arrays nested one inside the next, the innermost holding `1`.
    ///
    /// Building and freeing are both iterative in the runtime
    /// (`nvs_runtime::array`'s § *freeing is iterative*), so a depth like this
    /// costs a test nothing but the encoder's own descent.
    fn nested_arrays(levels: usize) -> Value {
        let mut value = Value::int(1);
        for _ in 0..levels {
            let mut level = NvsArray::new();
            level.set(NvsStr::new(b"0"), value);
            value = Value::array(level);
        }
        value
    }

    /// The depth cap still bounds what the ancestor chain does not: a document
    /// that is acyclic and merely deeper than any encoder should walk is
    /// refused as nesting, and never reported as a cycle.
    #[cfg_attr(
        miri,
        ignore = "the walk checks every open level at each level, which is minutes under Miri \
                  at the ceiling, and the ceiling is a constant"
    )]
    #[test]
    fn a_document_deeper_than_the_ceiling_still_reports_depth_and_not_a_cycle() {
        let depth = usize::try_from(DEPTH_CEILING).expect("the ceiling fits a usize");
        let value = nested_arrays(depth);
        let why = encoded(value).expect_err("a document past the ceiling has no JSON encoding");
        #[expect(unsafe_code, reason = "this frame holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(value) });
        assert!(
            why.contains(&format!("nested past {DEPTH_CEILING} levels")),
            "{why}"
        );
        assert!(!why.contains("already inside"), "{why}");
    }

    /// The deepest document the ceiling admits encodes on a thread whose native
    /// stack could not have held one frame per level, because the levels are a
    /// `Vec` on the heap and the walk's native cost is one frame.
    ///
    /// The stack here is a fraction of what a recursion through `serde_json`'s
    /// serializer needed for the same document, which is the claim; what pins
    /// the answer is the text, so a walk that ended early fails rather than
    /// merely survives. Every value is built and released inside that thread: a
    /// refcount is a per-thread fact.
    #[cfg_attr(
        miri,
        ignore = "the walk checks every open level at each level, which is minutes under Miri \
                  at the ceiling, and the ceiling is a constant"
    )]
    #[test]
    fn json_nesting_is_bounded_by_the_heap_stack_not_the_native_one() {
        // The deepest legal document: the innermost scalar sits at the ceiling,
        // so the arrays above it are one fewer.
        let levels = usize::try_from(DEPTH_CEILING).expect("the ceiling fits a usize") - 1;
        let walk = std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(move || {
                let value = nested_arrays(levels);
                let written = encoded(value);
                #[expect(unsafe_code, reason = "this thread holds the only reference")]
                drop(unsafe { OwnedValue::from_raw(value) });
                written
            })
            .expect("a test thread is spawnable");

        let text = walk
            .join()
            .expect("the walk has no native stack to run out of")
            .expect("the deepest document the ceiling admits has a JSON encoding");
        assert_eq!(
            text,
            format!("{}1{}", "[".repeat(levels), "]".repeat(levels))
        );
    }

    /// The audit's finding, asserted rather than described: one cyclic object
    /// graph is handed to every `Core` member whose walk could meet an object,
    /// and each of them ends where it stands.
    ///
    /// [`nvs_core_json_encode`] is the only one that descends into an object,
    /// so it is the only one a cycle can close inside — and it answers with the
    /// property that closed it. `Core\Csv::format`, `Core\Uri::buildQuery` and
    /// `Core\Encoding::toHex` are handed that same object as a **leaf** and
    /// refuse it by tag where it sits, which is what each of those modules' own
    /// docs records about its walk. `Core\Serialize` is not asked here: it
    /// reaches the same property through `rule:classes/graph-copy`.
    #[test]
    fn every_encoder_that_reaches_an_object_graph_refuses_a_cycle_rather_than_recursing() {
        /// One member the question is put to: the argument list it takes the
        /// object in, and the words its own refusal is written with.
        struct Asked {
            member: &'static str,
            function: nvs_runtime::Helper,
            refusal: &'static str,
            args: fn(Value) -> Vec<Value>,
        }

        let holder = instance(holder_class("Holder", &["self"]));
        #[expect(
            unsafe_code,
            reason = "`holder` is live for the length of the call, and the property \
                      owns the second reference"
        )]
        let second = unsafe { OwnedValue::retained(holder) };
        set_property(holder, 0, second.into_raw());

        let asked = [
            Asked {
                member: r"Core\Json::encode",
                function: nvs_core_json_encode::HELPER,
                refusal: "`self`",
                args: |object| vec![object, Value::bool(false), Value::bool(false)],
            },
            Asked {
                member: r"Core\Csv::format",
                function: crate::csv::nvs_core_csv_format::HELPER,
                refusal: "is not a `string`",
                args: |object| {
                    let mut record = NvsArray::new();
                    record.set(NvsStr::new(b"0"), object);
                    let mut rows = NvsArray::new();
                    rows.set(NvsStr::new(b"0"), Value::array(record));
                    vec![
                        Value::array(rows),
                        Value::text(","),
                        Value::text("\""),
                        Value::null(),
                        Value::text("\n"),
                    ]
                },
            },
            Asked {
                member: r"Core\Uri::buildQuery",
                function: crate::uri::nvs_core_uri_build_query::HELPER,
                refusal: "does not implement `Parses`",
                args: |object| {
                    let mut parameters = NvsArray::new();
                    parameters.set(NvsStr::new(b"a"), object);
                    vec![Value::array(parameters)]
                },
            },
            Asked {
                member: r"Core\Encoding::toHex",
                function: crate::encoding::nvs_core_encoding_to_hex::HELPER,
                refusal: "expected a `bytes`",
                args: |object| vec![object],
            },
        ];

        let mut ctx = nvs_runtime::Ctx::buffered();
        let mut answers: Vec<(&str, String)> = Vec::new();
        for asked in asked {
            #[expect(
                unsafe_code,
                reason = "`holder` is live for the length of the call, and the argument \
                          list below owns this reference"
            )]
            let argument = unsafe { OwnedValue::retained(holder) };
            let args = (asked.args)(argument.into_raw());
            let refused = nvs_runtime::call(asked.function, &mut ctx, &args).is_err();
            let why = ctx
                .take_pending()
                .map(std::borrow::Cow::into_owned)
                .unwrap_or_default();
            for argument in args {
                #[expect(
                    unsafe_code,
                    reason = "the argument list holds exactly the references its \
                              builder took, and the cycle keeps the object alive"
                )]
                drop(unsafe { OwnedValue::from_raw(argument) });
            }

            assert!(refused, "{} encoded a cyclic object", asked.member);
            assert!(why.contains(asked.member), "{why}");
            assert!(why.contains(asked.refusal), "{why}");
            answers.push((asked.member, why));
        }

        // The agreement, counted rather than read off a line: only a walk that
        // is *inside* an object can meet it again, so exactly one of these
        // answers by identity and the rest never entered it at all.
        let by_identity: Vec<&str> = answers
            .iter()
            .filter(|(_, why)| why.contains("already inside"))
            .map(|(member, _)| *member)
            .collect();
        assert_eq!(by_identity, [r"Core\Json::encode"], "{answers:?}");

        set_property(holder, 0, Value::null());
        #[expect(unsafe_code, reason = "this frame now holds the only reference")]
        drop(unsafe { OwnedValue::from_raw(holder) });
    }

    /// Two documents of the same size: a list of many short strings, and an
    /// object of many short keys. Each is refused under a 1 MiB limit, and the
    /// peak the parse leaves on its context stays near that limit. The peak
    /// tells a parse stopped at the limit from one that built every entry first.
    // covers: Core\Json::decode
    #[cfg_attr(
        miri,
        ignore = "a document this long parses on the spare stack, whose guard page needs \
                  `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn documents_past_the_memory_limit_stop_the_parse_at_the_limit() {
        let (count, limit) = (100_000, 1 << 20);
        let list = format!("[{}\"a\"]", "\"a\",".repeat(count));
        let object = format!(
            "{{{}\"k\":0}}",
            (0..count)
                .map(|n| format!("\"{n}\":0,"))
                .collect::<String>()
        );
        for (document, shape) in [(list, "a long list"), (object, "a wide object")] {
            // Made before the context, so the text is not on its balance.
            let args = [Value::text(&document), Value::uint(64)];
            drop(document);
            let mut ctx = nvs_runtime::Ctx::buffered();
            ctx.set_memory_limit(limit);
            let answered = nvs_runtime::call(nvs_core_json_decode::HELPER, &mut ctx, &args);
            let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
            assert!(
                answered.is_err(),
                "{shape}: the parse refuses entries past the limit"
            );
            let refusal = refusal.expect("a refusal leaves its message in the context");
            assert!(refusal.contains("memory limit"), "{shape}: {refusal}");
            assert!(
                ctx.memory_peak() < 2 * limit,
                "{shape}: the parse stopped at the limit rather than after every entry: peak {}",
                ctx.memory_peak()
            );
            drop(ctx);
            for argument in args {
                #[expect(unsafe_code, reason = "the argument list owns the one reference")]
                drop(unsafe { OwnedValue::from_raw(argument) });
            }
        }
    }

    /// [`set_growth`] is never less than the table the next insert makes.
    #[cfg_attr(miri, ignore = "it reads the balance of the counting allocator")]
    #[test]
    fn the_growth_of_a_set_is_asked_for_whole() {
        let mut set = std::collections::HashSet::new();
        let base = nvs_runtime::budget::live_bytes();
        for entry in 0..5_000_u64 {
            let grow = set_growth(&set);
            let room = set.capacity();
            set.insert(entry);
            if set.capacity() == room {
                assert_eq!(grow, 0, "entry {entry} made no table");
                continue;
            }
            let table = usize::try_from(nvs_runtime::budget::live_bytes() - base)
                .expect("the set is the one block made since");
            assert!(table > 0 && table <= grow, "{table} bytes, {grow} asked");
        }
    }

    /// A document from a visitor chooses how many keys and lists it has and how
    /// long a key is. The key set of `isValid` and of a typed decode, the notes
    /// of a typed read's lists, and the name that a repeated key's error quotes
    /// each stay inside the request's limit.
    // covers: Core\Json::isValid
    // covers: Core\Json::decode
    // covers: Core\Json::decodeAs
    #[cfg_attr(miri, ignore = "it reads megabytes under many limits")]
    #[test]
    fn a_read_of_many_keys_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_in;
        let many: String = (0..100_000).map(|n| format!("\"{n}\":0,")).collect();
        let many = format!("{{{many}\"k\":0}}");
        let long = "k".repeat(3 << 20);
        let twice = format!("{{\"{long}\":0,\"{long}\":0}}");
        // Lists of 1,024 entries keep the store that an array moves out of small,
        // because a growing array does not ask for its old store.
        let inner = format!("[{}[]]", "[],".repeat(1023));
        let lists = format!("[{}{inner}]", format!("{inner},").repeat(199));
        let (class, shape) = listed_shape_class();

        let valid = |text: &str| {
            most_past_the_limit_in(|_| {
                let _ = validate(text, 16, None);
            })
        };
        let marked = |text: &str| {
            most_past_the_limit_in(|_| {
                if let Ok(value) = read_marked(text, 16, &Lists::default()) {
                    #[expect(unsafe_code, reason = "the read gave this test the one reference")]
                    drop(unsafe { OwnedValue::from_raw(value) });
                }
            })
        };
        let typed = |text: &str| {
            most_past_the_limit_in(|ctx| {
                #[expect(
                    unsafe_code,
                    reason = "every helper here keeps its table, so both addresses outlive the \
                              decode"
                )]
                let read = unsafe {
                    let member = r"Core\Json::decodeAs";
                    decode_as(ctx, class, Some(shape), text, 16, false, member)
                };
                if let Ok(value) = read {
                    #[expect(unsafe_code, reason = "the decode gave this test the one reference")]
                    drop(unsafe { OwnedValue::from_raw(value) });
                }
            })
        };
        let past = [
            ("isValid, many keys", valid(&many)),
            ("isValid, a repeated key", valid(&twice)),
            ("decode, a repeated key", marked(&twice)),
            ("a marked read, many lists", marked(&lists)),
            ("decodeAs, many keys", typed(&many)),
            ("decodeAs, a repeated key", typed(&twice)),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// Each issue of a class that nests itself has a path as long as the document is deep, and the
    /// document chooses the depth. The paths of a full list of issues stop at the memory limit.
    // covers: Core\Json::decodeAs
    #[cfg_attr(miri, ignore = "it reads a deep document under many limits")]
    #[test]
    fn the_paths_of_deep_issues_stop_at_the_memory_limit() {
        let key = "a_property_with_a_long_name_that_names_the_children_of_this_node";
        let class = self_nesting_class_under(key, true);
        let units = 500;
        let text = format!(
            r#"{}{{"{key}":[{}0]}}{}"#,
            format!(r#"{{"{key}":["#).repeat(units),
            "0,".repeat(MAX_ISSUES - 1),
            "]}".repeat(units)
        );
        let max = u32::try_from(DEPTH_CEILING).expect("the ceiling fits a u32");
        let threw = std::cell::Cell::new(0);
        let past = crate::tests::limit::most_past_the_limit_in(|ctx| {
            #[expect(
                unsafe_code,
                reason = "`self_nesting_class_under` keeps its table, so the descriptor outlives \
                          the decode"
            )]
            let read =
                unsafe { decode_as(ctx, class, None, &text, max, false, r"Core\Json::decodeAs") };
            let fault = read.expect_err("a number is no node");
            if format!("{fault:?}").contains("did not match") {
                threw.set(threw.get() + 1);
            }
        });
        assert!(threw.get() > 0, "no limit had room for the issues");
        assert!(past < 256 << 10, "{past} bytes past the limit");
    }

    /// A field of `secret_classes`, keyed `key` in slot `slot`.
    fn secret_field(key: &str, slot: usize, ty: CodecTy, class: Option<&str>) -> CodecField {
        CodecField {
            key: key.to_owned(),
            slot,
            param: Some(slot),
            ty,
            element: (ty == CodecTy::List).then(|| nvs_runtime::CodecElement::leaf(CodecTy::Class)),
            class: class.map(str::to_owned),
            cases: None,
            allowed: None,
            shape: None,
            nullable: true,
            required: false,
            default: None,
        }
    }

    /// `Login { user, secret password, profile: Profile, profiles: array<Profile> }` and
    /// `Profile { secret token, note }`, as `Login`'s descriptor and a class with no `secret`
    /// property, `Profile` without its `token`.
    ///
    /// Kept for [`self_nesting_class`]'s reason.
    pub(crate) fn secret_classes() -> (*const ClassDesc, *const ClassDesc) {
        let mut table = ClassTable::new();
        let profile = table.define("Profile", &["token", "note"], &[]);
        let login = table.define("Login", &["user", "password", "profile", "profiles"], &[]);
        let plain = table.define("Plain", &["user"], &[]);
        let profile_desc = table.desc(profile);
        table.set_codec(
            profile,
            vec![
                secret_field("token", 0, CodecTy::Str, None),
                secret_field("note", 1, CodecTy::Str, None),
            ],
            2,
            vec![std::ptr::null(); 2],
            vec![std::ptr::null(); 2],
        );
        table.set_secret_fields(profile, vec![true, false]);
        table.set_codec(
            login,
            vec![
                secret_field("user", 0, CodecTy::Str, None),
                secret_field("password", 1, CodecTy::Str, None),
                secret_field("profile", 2, CodecTy::Class, Some("Profile")),
                secret_field("profiles", 3, CodecTy::List, Some("Profile")),
            ],
            4,
            vec![
                std::ptr::null(),
                std::ptr::null(),
                profile_desc,
                profile_desc,
            ],
            vec![std::ptr::null(); 4],
        );
        table.set_secret_fields(login, vec![false, true, false, false]);
        table.set_codec(
            plain,
            vec![secret_field("user", 0, CodecTy::Str, None)],
            1,
            vec![std::ptr::null()],
            vec![std::ptr::null()],
        );
        let table = kept(table);
        (table.desc(login), table.desc(plain))
    }

    /// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`: the ranges
    /// [`secret_spans`] finds are the values that land in a `secret` property, in a nested class
    /// and in a list of them, and under a key written twice. A body that is not one document is
    /// withheld where the class has a `secret` property, and an empty one has nothing to replace.
    #[test]
    fn secret_spans_names_each_value_a_secret_property_takes() {
        let (login, plain) = secret_classes();
        let text = r#"{"user":"ann","password":"pw-1","profile":{"token":"tk-2","note":"n"},
            "profiles":[{"token":"tk-3"},{"note":"tk"}],"password":{"x":[1]}}"#;
        #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
        let (spans, broken, empty, none) = unsafe {
            (
                secret_spans(login, None, Some(text)),
                secret_spans(login, None, Some(r#"{"password":"pw"#)),
                secret_spans(login, None, Some(" ")),
                secret_spans(plain, None, Some("{")),
            )
        };
        let found: Vec<&str> = spans
            .expect("a document")
            .into_iter()
            .map(|span| &text[span])
            .collect();
        assert_eq!(
            found,
            [r#""pw-1""#, r#""tk-2""#, r#""tk-3""#, r#"{"x":[1]}"#]
        );
        assert_eq!(
            broken, None,
            "a body that is not a document is not withheld"
        );
        assert_eq!(empty, Some(Vec::new()));
        assert_eq!(
            none,
            Some(Vec::new()),
            "a class with no secret withholds nothing"
        );
    }

    /// [`secret_spans`] reads the document once, so a secret value under lists nested 8 deep and
    /// under lists nested 120 deep costs the same allocations, give or take the growth of the
    /// walk's own stack. A walk that read each level again would allocate once more per level.
    #[test]
    fn secret_spans_allocates_no_more_per_level_at_two_depths() {
        let (login, _) = secret_classes();
        let mut made = Vec::new();
        for levels in [8, 120] {
            let text = format!(
                r#"{{"profiles":{}{{"token":"tk"}}{}}}"#,
                "[".repeat(levels),
                "]".repeat(levels)
            );
            let ctx = nvs_runtime::Ctx::buffered();
            let before = nvs_runtime::budget::allocations();
            #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
            let spans = unsafe { secret_spans(login, None, Some(&text)) };
            made.push(nvs_runtime::budget::allocations() - before);
            drop(ctx);
            let found: Vec<&str> = spans
                .expect("a document")
                .into_iter()
                .map(|span| &text[span])
                .collect();
            assert_eq!(found, [r#""tk""#], "{levels} levels");
        }
        assert!(made[1] <= made[0] + 8, "{made:?}");
    }

    /// [`secret_spans`]' twin for a urlencoded form: each value whose name lands in a `secret`
    /// property, under the `{name}` option and through a list, and a multipart body withheld
    /// only where the class can reach a `secret` property.
    #[test]
    fn secret_form_spans_names_each_value_a_secret_property_takes() {
        let (login, plain) = secret_classes();
        let form = "user=ann&password=pw%2D1&profile%5Btoken%5D=tk-2&profiles[0][token]=tk-3\
                    &profiles[][note]=n&password";
        let named = "password=top&login[password]=pw-4&login[user]=ann";
        #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
        let (spans, under_name, multipart, plain_multipart) = unsafe {
            (
                secret_form_spans(login, None, Some(form), None, false),
                secret_form_spans(login, None, Some(named), Some(b"login"), false),
                secret_form_spans(login, None, None, None, false),
                secret_form_spans(plain, None, None, None, false),
            )
        };
        let found: Vec<&str> = spans
            .expect("a form")
            .into_iter()
            .map(|span| &form[span])
            .collect();
        assert_eq!(found, ["pw%2D1", "tk-2", "tk-3"]);
        let found: Vec<&str> = under_name
            .expect("a form")
            .into_iter()
            .map(|span| &named[span])
            .collect();
        assert_eq!(found, ["pw-4"]);
        assert_eq!(
            multipart, None,
            "a multipart body with a secret is not withheld"
        );
        assert_eq!(plain_multipart, Some(Vec::new()));
    }

    /// The ranges of a recorded body stop at the memory limit: a form and a document with a `secret`
    /// value every few bytes, and a form with one long name that is decoded.
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    #[test]
    fn the_secret_ranges_of_a_recorded_body_stop_at_the_memory_limit() {
        let (login, _) = secret_classes();
        let many = "password=x&".repeat(100_000);
        let long = format!("{}=x", "%41".repeat(1 << 20));
        let document = format!("{{{}\"user\":\"ann\"}}", "\"password\":1,".repeat(100_000));
        let past = [
            (
                "many values",
                crate::tests::limit::most_past_the_limit_in(|_| {
                    #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
                    drop(unsafe { secret_form_spans(login, None, Some(&many), None, false) });
                }),
            ),
            (
                "a long name",
                crate::tests::limit::most_past_the_limit_in(|_| {
                    #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
                    drop(unsafe { secret_form_spans(login, None, Some(&long), None, false) });
                }),
            ),
            (
                "a document",
                crate::tests::limit::most_past_the_limit_in(|_| {
                    #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
                    drop(unsafe { secret_spans(login, None, Some(&document)) });
                }),
            ),
        ];
        assert!(
            past.iter().all(|(_, most)| *most < 64 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// A body with [`super::SECRETS_MAX`] `secret` values has each of them replaced, and one with
    /// one more is withheld.
    #[test]
    fn a_body_with_more_secret_values_than_the_bound_is_withheld() {
        let (login, _) = secret_classes();
        for (count, found) in [
            (super::SECRETS_MAX, Some(super::SECRETS_MAX)),
            (super::SECRETS_MAX + 1, None),
        ] {
            let form = "password=x&".repeat(count);
            let document = format!("{{{}\"user\":1}}", "\"password\":1,".repeat(count));
            #[expect(unsafe_code, reason = "`secret_classes` keeps its table")]
            let (form, document) = unsafe {
                (
                    secret_form_spans(login, None, Some(&form), None, false),
                    secret_spans(login, None, Some(&document)),
                )
            };
            assert_eq!(form.map(|spans| spans.len()), found);
            assert_eq!(document.map(|spans| spans.len()), found);
        }
    }

    /// The document sizes the size ladders measure, 1 KiB to 32 MiB.
    const LADDER_SIZES: [usize; 5] = [1 << 10, 64 << 10, 1 << 20, 8 << 20, 32 << 20];

    /// One JSON document of at least `size` bytes in each of the shapes the
    /// size ladders measure, named.
    ///
    /// Each shape repeats one unit until the document reaches `size`, so a
    /// document's bytes grow and its kind of work does not. The deep shape
    /// repeats a unit 64 levels deep: its depth stays under the default
    /// `maximumDepth`, and its share of brackets stays the same at every size.
    fn ladder_documents(size: usize) -> Vec<(&'static str, String)> {
        fn list(size: usize, unit: impl Fn(usize) -> String) -> String {
            let mut out = String::with_capacity(size + 64);
            out.push('[');
            let mut at = 0;
            while out.len() < size {
                if at > 0 {
                    out.push(',');
                }
                out.push_str(&unit(at));
                at += 1;
            }
            out.push(']');
            out
        }
        fn one_string(size: usize, unit: &str) -> String {
            let mut out = String::with_capacity(size + 64);
            out.push_str("[\"");
            while out.len() < size {
                out.push_str(unit);
            }
            out.push_str("\"]");
            out
        }
        let mut keys = String::with_capacity(size + 64);
        keys.push('{');
        let mut at = 0;
        while keys.len() < size {
            if at > 0 {
                keys.push(',');
            }
            keys.push_str(&format!("\"key-{at}\":{at}"));
            at += 1;
        }
        keys.push('}');
        let deep = format!("{}7{}", "[".repeat(64), "]".repeat(64));
        vec![
            (
                "wide",
                list(size, |at| {
                    format!("{{\"id\":{at},\"name\":\"item-{at}\",\"paid\":true}}")
                }),
            ),
            ("keys", keys),
            ("ascii", one_string(size, "abcdefghijklmnop")),
            ("escapes", one_string(size, r#"a\"b\\c\nd\te\u0001"#)),
            ("non-ascii", one_string(size, "grüße ünïcödé 日本語 ")),
            ("ints", list(size, |at| (at * 7919).to_string())),
            (
                "floats",
                list(size, |at| {
                    format!(
                        "{}.{}e{}",
                        at % 1000,
                        at % 97,
                        i32::try_from(at % 9).unwrap_or(0) - 4
                    )
                }),
            ),
            ("deep", list(size, |_| deep.clone())),
        ]
    }

    /// How many times a rung runs, so each takes about the same total time.
    fn ladder_reps(size: usize) -> u32 {
        u32::try_from((64usize << 20) / size).map_or(3, |reps| reps.clamp(3, 2000))
    }

    /// The fastest of `reps` runs of `work`, in nanoseconds per document byte.
    fn ns_per_byte(bytes: usize, reps: u32, mut work: impl FnMut()) -> f64 {
        split_ns_per_byte(bytes, reps, &mut work, drop).0
    }

    /// The fastest of `reps` runs of `work` and of `free` on what it made,
    /// timed apart, in nanoseconds per document byte. The free is the
    /// allocator's share of a rung, so a growth the work does not show is
    /// the allocator's.
    fn split_ns_per_byte<T>(
        bytes: usize,
        reps: u32,
        mut work: impl FnMut() -> T,
        mut free: impl FnMut(T),
    ) -> (f64, f64) {
        let mut best = std::time::Duration::MAX;
        let mut best_free = std::time::Duration::MAX;
        for _ in 0..reps {
            let started = std::time::Instant::now();
            let made = std::hint::black_box(work());
            best = best.min(started.elapsed());
            let started = std::time::Instant::now();
            free(made);
            best_free = best_free.min(started.elapsed());
        }
        #[expect(clippy::cast_precision_loss, reason = "a printed figure")]
        let per_byte = |time: std::time::Duration| time.as_nanos() as f64 / bytes as f64;
        (per_byte(best), per_byte(best_free))
    }

    /// `n` per document byte, as a printed figure.
    fn per_byte(n: usize, bytes: usize) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a printed figure")]
        let ratio = n as f64 / bytes as f64;
        ratio
    }

    /// The size ladders' reference: serde_json's own parse of each shape and
    /// size into its own `Value`, beside `Core\Json::decode`'s read and
    /// `Core\Json::encode`'s write of the same document, and serde_json's own
    /// write of its `Value`. Per document byte, it prints the time of each, the
    /// time to free each parse apart from the parse, and the allocations and
    /// peak memory of the decode and the encode. serde_json's columns are the
    /// growth any parser or writer pays past the caches: fresh pages and reads
    /// of a value larger than the cache. Run it on an optimized build:
    /// `cargo test --profile proof --lib json::tests::serde_reference -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement that prints its figures, run by hand"]
    #[expect(clippy::print_stderr, reason = "the figures are this test's output")]
    fn serde_reference_ladder() {
        eprintln!(
            "shape      size      serde ns/B  free ns/B  decode ns/B  free ns/B  decode allocs/B  decode peak/B  encode ns/B  serde enc ns/B  encode allocs/B  encode peak/B"
        );
        for size in LADDER_SIZES {
            let reps = ladder_reps(size);
            for (shape, text) in ladder_documents(size) {
                let bytes = text.len();
                let (serde, serde_free) = split_ns_per_byte(
                    bytes,
                    reps,
                    || {
                        serde_json::from_str::<serde_json::Value>(&text)
                            .expect("a ladder document parses")
                    },
                    drop,
                );
                let parsed: serde_json::Value =
                    serde_json::from_str(&text).expect("a ladder document parses");
                let serde_encode = ns_per_byte(bytes, reps, || {
                    let written = serde_json::to_string(&parsed).expect("a parsed value writes");
                    drop(std::hint::black_box(written));
                });
                drop(parsed);
                let (decode, decode_free) = split_ns_per_byte(
                    bytes,
                    reps,
                    || read(&text, DEFAULT_MAX_DEPTH_U32).expect("a ladder document decodes"),
                    |value| {
                        #[expect(unsafe_code, reason = "this frame holds the only reference")]
                        drop(unsafe { OwnedValue::from_raw(value) });
                    },
                );
                let ctx = nvs_runtime::Ctx::buffered();
                let before = nvs_runtime::budget::allocations();
                let value = read(&text, DEFAULT_MAX_DEPTH_U32).expect("a ladder document decodes");
                let decode_allocs = nvs_runtime::budget::allocations() - before;
                let decode_peak = ctx.memory_peak();
                drop(ctx);
                let mut ctx = nvs_runtime::Ctx::buffered();
                let encode = ns_per_byte(bytes, reps, || {
                    let written = written(&mut ctx, value, r"Core\Json::encode")
                        .expect("a decoded value encodes");
                    drop(std::hint::black_box(written));
                });
                drop(ctx);
                let mut ctx = nvs_runtime::Ctx::buffered();
                let before = nvs_runtime::budget::allocations();
                let written = written(&mut ctx, value, r"Core\Json::encode")
                    .expect("a decoded value encodes");
                let encode_allocs = nvs_runtime::budget::allocations() - before;
                let encode_peak = ctx.memory_peak();
                drop(written);
                drop(ctx);
                #[expect(unsafe_code, reason = "this frame holds the only reference")]
                drop(unsafe { OwnedValue::from_raw(value) });
                eprintln!(
                    "{shape:<10} {bytes:>9} {serde:>11.2} {serde_free:>10.2} {decode:>12.2} {decode_free:>10.2} {:>16.4} {:>14.2} {encode:>12.2} {serde_encode:>15.2} {:>16.4} {:>14.2}",
                    per_byte(decode_allocs, bytes),
                    per_byte(decode_peak, bytes),
                    per_byte(encode_allocs, bytes),
                    per_byte(encode_peak, bytes),
                );
            }
        }
    }

    /// The ladder's `wide` document of at least `size` bytes.
    pub(crate) fn wide_document(size: usize) -> String {
        ladder_documents(size)
            .into_iter()
            .find_map(|(shape, text)| (shape == "wide").then_some(text))
            .expect("the ladder has a wide shape")
    }

    /// `Core\Response::sendJson`'s body at 64 KiB and at 8 MiB holds the document
    /// once, plus at most one chunk of room, the chunk list and the walk's
    /// scratch. The encoder's
    /// chunks become the body's, so nothing joins them into a second copy.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "an 8 MiB document, which Miri is too slow to walk in the time limit"
    )]
    fn a_response_document_of_any_size_peaks_at_its_size_plus_one_chunk() {
        for size in [64 << 10, 8 << 20] {
            let text = wide_document(size);
            let value = read(&text, DEFAULT_MAX_DEPTH_U32).expect("a ladder document decodes");
            let mut ctx = nvs_runtime::Ctx::buffered();
            let chunks = written_chunks(&mut ctx, value, r"Core\Response::sendJson")
                .expect("a decoded value encodes");
            ctx.write_body_chunks(chunks)
                .expect("a buffered body never fails");
            let peak = ctx.memory_peak();
            let body = ctx.take_buffered_body().expect("a buffered context");
            drop(ctx);
            #[expect(unsafe_code, reason = "this frame holds the only reference")]
            drop(unsafe { OwnedValue::from_raw(value) });
            let bytes = body.len();
            let (_, rest) = body.clone().into_parts();
            assert!(!rest.is_empty(), "{size}: the body kept the chunks");
            assert_eq!(
                body.into_bytes(),
                text.as_bytes(),
                "{size}: the body is the document"
            );
            // The walk's own scratch is a few hundred bytes at any size.
            let bound = bytes + nvs_runtime::budget::CHUNK + bytes / 512 + 4096;
            assert!(
                peak <= bound,
                "{size}: the body peaked at {peak} bytes for a document of {bytes}, past {bound}"
            );
        }
    }

    /// Decoding and encoding allocate no more per document byte at 8 MiB than
    /// at 64 KiB, for every shape the ladders measure. A count that grew would
    /// be a buffer that is copied or rebuilt as the document grows.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "an 8 MiB document, which Miri is too slow to walk in the time limit"
    )]
    fn allocations_per_document_byte_do_not_grow_with_the_document() {
        let count = |size: usize| -> Vec<(&'static str, usize, usize, usize)> {
            ladder_documents(size)
                .into_iter()
                .map(|(shape, text)| {
                    let before = nvs_runtime::budget::allocations();
                    let value =
                        read(&text, DEFAULT_MAX_DEPTH_U32).expect("a ladder document decodes");
                    let decoded = nvs_runtime::budget::allocations() - before;
                    let mut ctx = nvs_runtime::Ctx::buffered();
                    let before = nvs_runtime::budget::allocations();
                    let written = written_chunks(&mut ctx, value, r"Core\Json::encode")
                        .expect("a decoded value encodes");
                    let encoded = nvs_runtime::budget::allocations() - before;
                    drop(written);
                    drop(ctx);
                    #[expect(unsafe_code, reason = "this frame holds the only reference")]
                    drop(unsafe { OwnedValue::from_raw(value) });
                    (shape, text.len(), decoded, encoded)
                })
                .collect()
        };
        let small = count(64 << 10);
        let large = count(8 << 20);
        for (
            (shape, small_bytes, small_decoded, small_encoded),
            (_, large_bytes, large_decoded, large_encoded),
        ) in small.into_iter().zip(large)
        {
            // Each count may grow by 1% of the document's growth, plus the
            // chunks the larger document needs, which is one per 64 KiB.
            let scale = large_bytes / small_bytes;
            let chunks = large_bytes / nvs_runtime::budget::CHUNK + 1;
            for (what, small_count, large_count) in [
                ("decode", small_decoded, large_decoded),
                ("encode", small_encoded, large_encoded),
            ] {
                let bound = small_count * scale + small_count * scale / 100 + chunks + 16;
                assert!(
                    large_count <= bound,
                    "{shape}: {what} made {small_count} allocations for {small_bytes} bytes \
                     and {large_count} for {large_bytes}, past {bound}"
                );
            }
        }
    }

    /// No JSON read needs a stack switch or a parse whose depth is native
    /// recursion: no `.rs` file under `crates/` names the spare stack or turns
    /// off `serde_json`'s depth limit, and the workspace row does not ask for
    /// the feature that allows it. The names are split here, so this file
    /// does not match itself, and the feature is matched in quotes, as a
    /// manifest names it, so this test's own name does not match.
    #[test]
    #[cfg_attr(miri, ignore = "reads the repository's files")]
    fn nothing_in_the_tree_asks_for_a_spare_stack_or_an_unbounded_depth() {
        let needles = [
            concat!("on_spare", "_stack"),
            concat!("SPARE", "_STACK_SIZE"),
            concat!("disable_recursion", "_limit"),
            concat!("\"unbounded", "_depth\""),
        ];
        let mut files = vec![nvs_repo::path("Cargo.toml")];
        let mut dirs = vec![nvs_repo::path("crates")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("the case reads `crates/`") {
                let path = entry.expect("a directory entry").path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        assert!(files.len() > 100, "the walk found the crates");
        let found: Vec<String> = files
            .iter()
            .filter_map(|path| {
                let text = std::fs::read_to_string(path).ok()?;
                let named: Vec<&str> = needles
                    .iter()
                    .copied()
                    .filter(|needle| text.contains(needle))
                    .collect();
                (!named.is_empty()).then(|| format!("{} names {named:?}", path.display()))
            })
            .collect();
        assert!(found.is_empty(), "{found:#?}");
    }
}
