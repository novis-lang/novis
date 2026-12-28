//! Novis's runtime: the half of the execution model that is ordinary Rust.
//!
//! `nvs-codegen` compiles an [`nvs_ir`]-shaped function to native code; this
//! crate owns everything that code *calls into* or *manipulates by pointer* —
//! the calling convention, the value representation, the heap layout of a
//! refcounted string, the per-request context, and the small closed set of
//! engine-owned helper functions.
//!
//! [`nvs_ir`]: ../nvs_ir/index.html
//!
//! It deliberately has **no dependency on any other Novis crate**, not even
//! `nvs-ir`. It sits at the bottom of the stack: `nvs-codegen` depends on both
//! and is the one place that maps an `nvs_ir::Helper` tag to a symbol name
//! from [`symbols`]. That keeps this crate testable on its own — every test
//! below runs without a backend existing at all.
//!
//! # The normative shapes
//!
//! 1. **The calling convention** is
//!    `rule:errors/propagation`'s
//!    `extern "C" fn(*mut Ctx, *const Value, *mut Value) -> i32`. Nothing
//!    unwinds through a JIT frame; a failure travels in the return value as
//!    [`OK`]/[`THROWN`]/[`FATAL`]. Every helper is written through
//!    [`nvs_helper!`], which supplies the mandatory `catch_unwind` wrapper —
//!    that wrapper is what contains a runtime panic to one request, and it is
//!    why `panic = "unwind"` is set in every profile of the workspace
//!    `Cargo.toml`. It is the *inner* of two boundaries: [`run_task`] is the
//!    outer one, at the root of a worker's task, where a fault with no helper
//!    frame beneath it is caught and [`TaskRoot`] decides whether the worker
//!    survives it (`abi`'s own module docs own the pair). A primitive — a
//!    bare `extern "C" fn` such as an array read — has no wrapper, so no
//!    program may reach a panic in one (`rule:errors/helper-abi`).
//! 2. **The value representation** is `value.rs`'s module doc: a 16-byte
//!    tagged [`Value`]. Not NaN-boxed —
//!    PHP semantics need the full `i64` range.
//! 3. **Memory is refcounted**, copy-on-write. [`NvsStr`] is the string
//!    representation, and the one the `Hello, World!` slice needs; [`NvsObj`]
//!    is the instance one, and [`object`]'s own docs are the one home for
//!    every decision behind it — the field-slot width, the subclass layout
//!    rule and the opaque [`ClassDesc`]; [`NvsArray`] is the array one, and
//!    [`mod@array`]'s own docs are the one home for its ordered hash, its
//!    consume-one-reference-return-one mutation protocol, and the only place
//!    "copy-on-write" is literally true. [`release`] owns the single worklist
//!    every one of them is freed through.
//!
//! # A tagged value's heap half: none
//!
//! `mixed`, `?T` and every other union share one representation in compiled
//! code — `nvs_ir::Ty::Tagged`, whose own doc comment owns the decision. What
//! belongs *here* is the half this crate provides, and it is deliberately
//! small: **a tagged value allocates nothing.** It is a [`Value`] carried in a
//! register pair rather than a pointer to a box, so its two halves are the two
//! halves of the struct above and materializing one into an argument slot is
//! two stores. The only new primitive it needed is the pair
//! [`nvs_value_retain`]/[`nvs_value_release`], which take those two halves and
//! branch on the tag — the whole of what "its payload may or may not be
//! refcounted" costs, and an out-of-line call where a statically-typed value
//! calls [`nvs_str_retain`] or [`nvs_object_retain`] directly. No new tag, no
//! new heap shape, no second release path: [`release`]'s one worklist already
//! frees whatever the payload turns out to be.
//!
//! Everything else a tagged value needs is a *reader*, not a representation:
//! [`value_truthy`] answers `rule:expressions/truthy-positions`'s table for one and [`value_to_string`]
//! answers `rule:types/conversion`'s string rows, each branching on the tag out of line so
//! that compiled code keeps knowing exactly one tag layout.
//!
//! # `bytes` is a tag, not a second heap shape
//!
//! `rule:types/bytes` makes `bytes` a
//! scalar of its own, and it lands here as **one new [`Tag`] row over the
//! existing [`NvsStr`] allocation**. A `bytes` payload is a [`StrHeader`]
//! pointer, allocated, retained, released and freed by exactly the machinery
//! `string` already has; what differs is the tag byte, and nothing else.
//!
//! The two halves of that are separate choices, and each is answerable on its
//! own:
//!
//! * **One heap shape**, because the difference between the two types is the
//!   UTF-8 promise, which is a checker property. A second buffer would be the
//!   "second arena setup" `rule:types/bytes` already rejected, and it would make
//!   `rule:types/conversion`'s `string as bytes` row — *total, free, the same buffer reinterpreted*
//!   — allocate. As it stands that conversion is a retain and a tag byte, and
//!   `bytes as string` is a UTF-8 validation over a borrow. Neither copies.
//! * **Two tags**, because a tag exists precisely to answer "which type is
//!   this?" where the static type no longer does. Sharing [`Tag::Str`] costs
//!   nothing while every `bytes` is statically typed and costs correctness the
//!   moment one is erased into a `mixed`: [`value_to_string`] would silently
//!   stringify unvalidated octets, [`value_identical`] would make a digest
//!   equal to the text that spells it although `rule:expressions/equality-semantics` makes the two
//!   types disjoint, and `Core\Json::encode` could not tell a payload it must
//!   refuse from one it may emit. Each of those breaks a rule that states what
//!   a program does, and a tag byte saved does not pay for that.
//!
//! **What it spends is nothing per value** — no wider `Value`, no extra
//! allocation, no second release path ([`release`] keeps one arm for the pair,
//! reached through [`Value::buffer_ptr`]). The cost is paid once per *reader*:
//! every exhaustive match on [`Tag`] grows a row, and the compiler is what
//! collects that debt rather than a convention anyone has to remember.
//!
//! A reader may state a rule of its own rather than copying `string`'s.
//! [`value_to_string`] **refuses** a `bytes`, because `rule:types/conversion` makes
//! `bytes as string` checked and an implicit `.` or `echo` is not that check;
//! [`helpers::bytes_to_string`] is that check, reached only from the explicit `as` and
//! retagging the same allocation once the octets validate.
//! [`value_truthy`] answers *empty is falsy, everything else truthy*, dropping
//! `string`'s `"0"` case: that case is PHP's numeric-string rule, and a `bytes`
//! never converts to a number. `rule:expressions/truthy-positions`'s table names no `bytes` row at all,
//! so this is the runtime's own decision and this is its home.
//!
//! # What is here, and what is deliberately not
//!
//! This is the runtime compiled code calls into, and every part of it is
//! testable without a backend. It covers exactly:
//!
//! * the ABI surface — [`OK`]/[`THROWN`]/[`FATAL`], [`Value`], [`Ctx`],
//!   [`NvsFn`], [`nvs_helper!`], and the safe [`call`] wrapper tests and
//!   codegen tests both go through;
//! * [`NvsStr`], the refcounted single-allocation string, with the
//!   `nvs_str_new`/`nvs_str_concat`/`nvs_str_concat_n`/`nvs_str_append`/
//!   `nvs_str_retain`/`nvs_str_release` primitives backing
//!   `nvs_ir::InstKind::ConstStr`/`Concat`/`StrAppend`/`Retain`/`Release`,
//!   `nvs_str_concat_parts`, which joins typed parts in one allocation, and
//!   `nvs_str_append_parts`, which writes typed parts into an append's target;
//! * the [`SafepointFlags`] word and `nvs_safepoint` slow path backing
//!   `nvs_ir::InstKind::Safepoint`, and the [`DebugFlags`] word
//!   `rule:testing/debug-probes`'s probe sites check, with [`nvs_probe_stmt`] as the
//!   statement-boundary probe's slow path;
//! * every `nvs_ir::Helper` variant — see [`helpers`];
//! * the pending exception, with the [`nvs_raise`]/[`nvs_raise_new`]/
//!   [`nvs_trace_push`]/[`nvs_take_thrown`] primitives behind it. The value
//!   itself is an ordinary [`ObjHeader`] — see [`throwable`]'s own docs for
//!   why there is no second representation, which slots the runtime reaches by
//!   index, and why the backtrace is built as the throw propagates rather than
//!   at construction. It **subsumes** the bare message rather than sitting
//!   beside one in [`Ctx`] — see that module's `Pending` for why one field
//!   carries both levels of detail;
//! * [`FaultSite`], the closed set of failures a run can be *asked* to
//!   produce, so a contained engine panic — which has no user-facing trigger
//!   by definition — is testable at all;
//! * [`NvsObj`]/[`ObjHeader`]/[`ClassDesc`]/[`ClassTable`], the class-instance
//!   representation, with the `nvs_object_new`/`_retain`/`_release`/
//!   `_is_class`/`_field_get`/`_field_set`/`_class_name` primitives behind
//!   `nvs_ir::InstKind::New`/`FieldGet`/`FieldSet` and an instance
//!   `InstKind::Call`'s receiver. Like [`NvsStr`], it is testable without a
//!   backend, and the layout is what codegen queries rather than restates;
//! * [`NvsArray`]/[`ArrayHeader`], the array representation, with the
//!   `nvs_array_new`/`_retain`/`_release`/`_get`/`_set`/`_append`/`_unset`/
//!   `_has_key`/`_count`/`_next_slot`/`_key_at`/`_value_at` primitives behind
//!   `nvs_ir::InstKind::ArrayNew`/`ArrayGet`/`ArraySet`/`ArrayAppend` and the
//!   `foreach` cursor. Independent of the codegen that emits them, for the
//!   same reason;
//! * [`Decimal`], `rule:types/decimal`'s scalar — sign, a 96-bit mantissa and a scale of
//!   0 to 28, with the whole of its arithmetic and `rule:types/conversion`'s
//!   `decimal` rows. It is
//!   **not a second heap shape or a second register shape**: a `decimal` is a
//!   [`Value`] carrying [`Tag::Decimal`], whose mantissa spends the bytes the
//!   struct otherwise calls padding. [`decimal`]'s own module docs are the one
//!   home for the layout, for why one shape was chosen over two, and for what
//!   the choice spends;
//! * [`value_identical`], the one strict-identity comparison over two
//!   [`Value`]s, and [`value_hash`], the hash that agrees with it. What
//!   identity *means* — including what it means for an object — is
//!   [`identity`]'s own docs, which are that decision's home. It lives here rather
//!   than in `nvs-stdlib` because `Core\Arr`'s set members, `ObjectSet`,
//!   `ObjectMap` **and the `==` operator itself** all ask the same question,
//!   and a second answer would be a second set of PHP-divergence rules nothing
//!   keeps in step. Compiled code enters it by whichever door its operands'
//!   static types justify — [`nvs_array_eq`], [`nvs_str_eq`], an inline
//!   pointer comparison, or `nvs_value_identical` for a `mixed` operand — and
//!   [`identity`]'s docs own that choice too;
//! * the **allocator itself**. Every optimized binary that links this crate
//!   runs on the `alloc` module's per-thread cache of small blocks in front of
//!   mimalloc in secure mode. A `#[global_allocator]` is chosen once for a
//!   whole crate graph, so this crate choosing one chooses it for `nvs-cli`
//!   and for anything embedding the runtime. A debug build, a `sanitizer`
//!   build and Miri stay on the platform heap, so a memory checker sees every
//!   free. The `alloc` module's doc is the one home for what the layer spends
//!   per thread, why mimalloc is under it, and which builds take it.
//!
//! **The request arena is refused rather than absent, and a helper suspends
//! through `Ctx::yielder`/`Ctx::set_yielder`** — the shape checked returns
//! compose with, since nothing unwinds across a stack switch (`rule:errors/propagation`). `rule:security/arena-is-an-ownership-root`
//! rejects a region per isolate, so [`object`]'s per-context live list plus its
//! walk are the ownership root instead — run at teardown by [`object::sweep`],
//! and while the request is still going by the collection the approach to
//! `rule:errors/on-limit`'s memory ceiling asks for. That module's docs are the
//! home of the walk, of the two moments it is worth running, and of what each
//! spends.

mod abi;
// Compiled where it is used: by the `#[global_allocator]` below in an
// optimized build, and in a test build by its own tests and by `counting_alloc`,
// which wraps it. A debug build takes the platform heap, for the reason that
// module's doc states.
#[cfg(any(test, not(debug_assertions)))]
mod alloc;
// Cargo cannot make a dependency depend on `debug_assertions`, so a build
// whose `alloc` takes the platform heap still lists mimalloc. Naming the crate
// here tells Cargo the dependency is meant.
#[cfg(not(all(not(debug_assertions), not(feature = "sanitizer"), not(miri))))]
use mimalloc as _;
pub mod arith;
pub mod array;
mod beneath;
#[cfg(any(test, feature = "blocks"))]
pub mod blocks;
pub mod budget;
pub mod callable;
pub mod capability;
mod child_start;
pub mod child_watch;
pub mod commands;
pub mod conditional;
#[cfg(test)]
pub(crate) mod counting_alloc;
pub mod crash;
pub mod csrf;
mod ctx;
pub mod decimal;
pub mod deferred;
pub mod descriptions;
pub mod descriptors;
pub mod dispatch;
pub mod drain;
pub mod extension;
pub mod floor;
mod fmt;
pub mod graph;
pub mod graphemes;
pub mod guest_files;
pub mod helpers;
pub mod holes;
pub mod host;
pub mod identity;
pub mod inproc;
pub mod iso;
pub mod later;
pub mod logfile;
pub mod long_idle;
pub mod metrics;
pub mod object;
#[cfg(test)]
pub(crate) mod open_handles;
pub mod os;
mod owned;
pub mod peer;
pub mod placeholder;
pub mod pool;
pub mod record;
pub mod release;
mod reserved;
pub mod revoke;
pub mod routes;
pub mod script;
pub mod sequence;
pub mod source;
pub mod spool;
pub mod sse;
pub mod stream;
mod string;
pub mod sweep;
pub mod syslog;
pub mod terminal;
pub mod test_clock;
pub mod test_records;
pub mod throwable;
pub mod trace_context;
pub mod uuid;
mod value;

/// The leak guard in [`object`] measures the allocator rather than trusting a
/// refcount to have reached zero, so this crate's own test binary counts live
/// bytes per thread, in front of [`alloc::Pooled`] rather than the platform
/// heap. See [`counting_alloc`] for why the counter is thread-local, why it
/// costs nothing outside `cfg(test)`, and why wrapping the shipped allocator
/// leaves both counts meaning what they meant.
#[cfg(test)]
#[global_allocator]
static COUNTING_ALLOCATOR: counting_alloc::Counting = counting_alloc::Counting;

/// Novis owns its allocator in **every** build that is not a test build, and
/// every binary that links this crate gets it: a `#[global_allocator]` is
/// chosen once for the whole crate graph.
///
/// [`budget`] is what makes this unconditional. What sits under the counting
/// depends on the build. An optimized build forwards to the pool, and the pool
/// to mimalloc in secure mode ([`alloc`] § *The backing*). A debug build and a
/// `sanitizer` build forward to the platform heap, because a recycled block is
/// a block a checker never sees freed ([`alloc`] § *Why it is registered only
/// in optimized builds*). The **counting** is registered in every profile,
/// since a memory cap nothing counts against is not a cap and a debug build is
/// exactly where the acceptance fixtures run.
#[cfg(not(test))]
#[global_allocator]
static ACCOUNTING_ALLOCATOR: budget::Accounting = budget::Accounting;

pub use abi::{
    DEADLINE_POLL_BATCH, DeadlineBatch, EXITED, FATAL, Fault, Helper, HelperFn, HelperFrame,
    HelperResult, MESSAGE_BYTES, Message, NvsFn, OK, QUOTED_BYTES, Quoted, SERVER_TEXT_BYTES,
    Slots, THROWN, TaskPanic, TaskRoot, Teardown, affordable, bounded_loop, call, call_unchecked,
    poll_deadline, quoted, run_consuming_helper, run_helper, run_owning_helper,
    run_releasing_helper, run_task, server_text,
};
pub use arith::nvs_float_pow;
pub use array::{
    ARRAY_REFCOUNT_OFFSET, ArrayHeader, ArrayRef, ConstantArrays, NvsArray, SlotKey,
    nvs_array_append, nvs_array_constant, nvs_array_count, nvs_array_get, nvs_array_get_index,
    nvs_array_has_key, nvs_array_key_at, nvs_array_new, nvs_array_next_slot, nvs_array_release,
    nvs_array_retain, nvs_array_set, nvs_array_set_index, nvs_array_set_index_lent,
    nvs_array_set_lent, nvs_array_sole, nvs_array_unset, nvs_array_value_at, prime_empty_array,
};
pub use callable::{
    CALLABLE_ARITY_SLOT, CALLABLE_INVOKE, CALLABLE_PARAM_NAMES, CALLABLE_PARAM_NAMES_SLOT,
    CALLABLE_PARAM_TAG_ANY, CALLABLE_PARAM_TAGS_SLOT, CALLABLE_TARGET, NativeBody, call_callable,
    call_callable_at, call_callable_giving, callable_arity, callable_param_enum,
    callable_param_names, callable_target, native_callable,
};
pub use ctx::{
    AnswerTable, AnsweredChild, AnsweredTls, AssertionOutcome, BodyNeed, BodySource, CALLS_OFFSET,
    CARRIER_CLI_TEXT, CARRIER_HTML_MARKUP, CARRIER_TEXT_SLOT, ClosedSink, Compared, CopySites,
    CoreClasses, Counted, CpuLowered, CpuSpent, Ctx, CurrentStack, DEADLINE_OFFSET,
    DEBUG_FLAGS_OFFSET, DEBUG_FRAMES_OFFSET, DEBUG_STEP_OFFSET, DEPRECATED_OFFSET, DebugFlags,
    DebugStop, DeclaredHeader, ErrorClass, EventStreamDoor, ExtensionHost, FRAME_CALLER_OFFSET,
    FRAME_FUNCTION_OFFSET, FRAME_RECORD_SIZE, FRAME_SITE_OFFSET, FRAME_SLOT_COUNT_OFFSET,
    FRAME_SLOTS_OFFSET, FaultSite, Frame, FrameRecord, Frames, GuestHandle, HOLD_PIECE,
    HOT_LINE_BYTES, HandleSlot, Head, HeldChild, HeldConnection, HeldReader, HeldSocket, HeldValue,
    HttpAnswer, HttpSent, Inbound, InboundSpec, LENT_CALL_OFFSET, LateInit, LateInitCall, Limit,
    LogWriter, NATIVE_STEP_ROOM, OnDeprecated, OpenSpawn, OutputSink, POLL_GAP, PlacedIsolate,
    ProcessAnswer, ProcessSent, ProfileFormat, ProfileTrack, Profiler, QuerySites,
    RELEASE_HOLD_OFFSET, ReadAhead, RequestBody, Returned, RosterKey, RunKind, SAFEPOINT_OFFSET,
    SPAN_EVENT_CEILING, SPEEDSCOPE_SCHEMA, STACK_CEILING, STACK_LIMIT_OFFSET, STACK_RESERVE,
    STACK_STEP, STATICS_OFFSET, SWEEP_LINES_ENV, SafepointFlags, SafepointView, Scheme, Session,
    Settled, SiteTable, SnapshotMismatch, SocketAnswer, SocketFrame, SpawnForm, SpecBody, SpecPart,
    SseSlot, Step, StepKind, StmtHits, StmtLines, StopCause, TaskSlot, TraceEvent, TraceKind,
    TraceSink, TreeReplaced, TreeState, Upgrade, UpgradeSlot, WeakSafepointView, cpu_clock_tick,
    current_was_cancelled, every_site_probed, install_cpu_lowered, install_cpu_spent,
    install_tree_replaced, is_carrier, nvs_copy_count, nvs_debug_return, nvs_debug_site,
    nvs_debug_throw, nvs_deprecated_use, nvs_probe_call_enter, nvs_probe_call_exit, nvs_probe_edge,
    nvs_probe_stmt, nvs_safepoint, nvs_stack_check, probe_every_site, stack_pointer, trace_clock,
    unix_nanos, write_sweep_line,
};
pub use decimal::{Decimal, NotDecimal};
pub use dispatch::{
    AfterTest, CrossedFixtures, Fixtures, Input, InputValues, RowValues, call_compare_to,
    call_erased_method, call_erased_method_from, call_hook, call_method, call_render, call_static,
    call_static_bound, call_static_on, call_typed_method, construct_and_call,
    construct_erased_from, with_array_entries,
};
pub use drain::{Drain, DrainWake};
pub use fmt::php_float_to_string;
pub use graph::{GraphError, Receiving, copy_graph_to, decode, encode, encode_within};
pub use helpers::{
    helper_entries, stringify, symbols, to_float, to_int, to_uint, value_ordering, value_to_string,
    value_truthy,
};
pub use identity::{
    numeric_identical, numeric_ordering, nvs_array_eq, value_hash, value_identical,
};
/// A mount row's links to other modules, which a door hands an isolate
/// (`rule:routing/a-link-reaches-another-module`). Named here so a host that
/// does not read the configuration can carry one.
pub use nvs_config::mount::Links as ModuleLinks;
pub use object::{
    ADDED_SLOT_NAME, AllowedValues, AttributeDesc, COMPARE_TO, CONSTRUCTOR, ClassAddr, ClassDesc,
    ClassId, ClassLayout, ClassTable, CodecElement, CodecField, CodecTy, ConstantDesc,
    ConstantValue, Constructor, Door, EnumCases, EnumDesc, FIELD_STRIDE, FIELDS_OFFSET, FORMAT,
    FieldDefault, FoundRow, FreeState, HookRow, KeysPrivate, MethodRow, NvsObj, OBJ_ALIGN,
    OBJ_CLASS_OFFSET, OBJ_REFCOUNT_OFFSET, ObjHeader, Refusal, Rekey, ShapeCheck, ShapeCodec,
    SlotCheck, SlotType, TypeArguments, bodiless_floor, construct, construct_found, constructor_of,
    describe_value, field_offset, immortal_object_bytes, nvs_abstract_method, nvs_class_method,
    nvs_object_class_name, nvs_object_field_get, nvs_object_field_set, nvs_object_is_class,
    nvs_object_key_get, nvs_object_key_set, nvs_object_new, nvs_object_release, nvs_object_retain,
    nvs_object_slot_get, nvs_object_slot_optional_get, nvs_object_slot_probe, nvs_object_slot_set,
    nvs_release_held, nvs_value_is_class, read_erased_property_owned, write_erased_property,
};
pub use owned::{Borrowed, Entry, Owned, OwnedSubject, nvs_lend_trap, run_borrowed, run_owned};
pub use peer::{
    Closing, Delivery, INBOX_CAP, Inbox, Interrupt, PeerError, PeerFrame, PeerSocket, Received,
    TOPIC_CAP, slow_subscribers_closed,
};
pub use string::{
    CAP_OFFSET, COUNT_UNKNOWN, GRAPHEMES_OFFSET, HEADER_ALIGN, IMMORTAL_REFCOUNT, LEN_OFFSET,
    NvsStr, PAYLOAD_OFFSET, REFCOUNT_OFFSET, Room, Run, StrHeader, StrPart, StrWriter,
    immortal_header_bytes, nvs_str_append, nvs_str_append_parts, nvs_str_concat, nvs_str_concat_n,
    nvs_str_concat_parts, nvs_str_eq, nvs_str_new, nvs_str_release, nvs_str_retain,
};
pub use throwable::{
    BACKTRACE_SLOT, CONSTRAINT_SLOT, DRIVER_CODE_SLOT, ENTRY_SCRIPT_FRAME, FINISH_MARKER_NAME,
    ISSUES_SLOT, KIND_SLOT, LDAP_CODE_SLOT, LDAP_KIND_SLOT, LOCATION_SLOT, MESSAGE_SLOT,
    PREVIOUS_SLOT, REASON_SLOT, SEND_ERROR_CODE_SLOT, SEND_ERROR_KIND_SLOT,
    SEND_ERROR_REJECTED_SLOT, SEND_ERROR_RETRY_AFTER_SLOT, SEND_ERROR_STATUS_SLOT,
    SERVER_MESSAGE_SLOT, SLOT_COUNT, SQL_SLOT, SQL_STATE_SLOT, TRY_LATER_RETRY_AFTER_SLOT, Thrown,
    ThrownClass, is_finish, nvs_raise, nvs_raise_new, nvs_raise_site, nvs_take_thrown,
    nvs_trace_push, nvs_trace_push_line,
};
pub use trace_context::TraceContext;
pub use value::{OwnedValue, Tag, Value, nvs_value_release, nvs_value_retain};
