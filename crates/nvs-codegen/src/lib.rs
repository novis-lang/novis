//! Novis's baseline Cranelift backend: [`nvs_ir`]'s CFG/SSA form in, native
//! code behind `rule:errors/propagation`'s
//! calling convention out.
//!
//! This crate is the one place that knows *both* [`nvs_ir`] and
//! [`nvs_runtime`]. `nvs-runtime` deliberately depends on neither, so mapping
//! an [`nvs_ir::ir::Helper`] tag onto a symbol name from
//! [`nvs_runtime::symbols`] is this crate's job by design — see that crate's
//! own module docs.
//!
//! # The shape it emits
//!
//! Every compiled function has the one signature `rule:errors/propagation` makes normative:
//!
//! ```text
//! extern "C" fn(*mut Ctx, *const Value, *mut Value) -> i32
//! ```
//!
//! Nothing unwinds. Every call — a runtime helper, an Novis method, the
//! safepoint slow path — is followed by a compare-and-branch on the returned
//! status. That pair of instructions is what replaces a landing pad;
//! `benches/abi-probe`'s `compile_chain` measures its cost.
//!
//! ## Where a failing status goes
//!
//! Onward, but not blindly: [`nvs_ir::ir::Inst::on_error`] names a *landing
//! block* per call site, and the branch enters it carrying the status as a
//! block parameter. The landing block holds the frame's refcount cleanup and
//! ends in [`nvs_ir::ir::Terminator::Propagate`] (record this frame on the
//! exception's backtrace, then return the status) or
//! [`nvs_ir::ir::Terminator::Catch`] (on `THROWN`, enter the handler; anything
//! else takes that terminator's `onward` block, which sweeps the frame the
//! way a `Propagate` does). A `throw` reaches the same block through
//! [`nvs_ir::ir::Terminator::Throw`], which raises the exception and jumps
//! with a constant `THROWN`.
//!
//! **The backtrace is built on the error path, never the success path.** Each
//! frame's landing block passes a static label from the unit's own data
//! section to [`nvs_runtime::nvs_trace_push`]. The alternative — a push/pop
//! frame record around every call — would move that cost onto the path that
//! actually runs, which is precisely what `rule:errors/propagation` exists to avoid. See
//! `nvs_runtime::throwable`'s own docs for the one observable consequence.
//!
//! ## An object is a pointer; its fields are tagged
//!
//! An instance is a bare [`nvs_runtime::ObjHeader`] pointer in a register, and
//! `new` is one `iconst` of the class descriptor's address plus one call — see
//! [`Classes`] for why a JIT can bake that address in. A *field* is different:
//! every slot is a whole 16-byte [`nvs_runtime::Value`], so a `FieldGet` loads
//! the payload half at [`nvs_runtime::field_offset`] and a `FieldSet` stores
//! both halves. [`nvs_runtime::object`]'s own docs own that decision and state
//! its cost; this crate only queries the offset.
//!
//! The same is true of late static binding: a static method's argument slot 0
//! carries the called class rather than `null`, and a `ClassDescOf` is one
//! load at [`nvs_runtime::OBJ_CLASS_OFFSET`]. That decision — including why the
//! slot keeps a `null` *tag* — is `nvs_runtime::object`'s too; this crate emits
//! the load and the [`nvs_runtime::nvs_class_method`] lookup it feeds.
//!
//! ## Values are native, not tagged, wherever the type is known
//!
//! `rule:types/declaration` settles every
//! operand type before lowering, so an `int` local lives in an `i64` register
//! and a `string` in a bare `StrHeader` pointer. A 16-byte
//! [`nvs_runtime::Value`] is *materialized* only where the ABI demands one —
//! at a call boundary and at the `out` slot — exactly as that type's own docs
//! say. [`ty::clif_ty`] is the whole of the mapping.
//!
//! ## The inline retain
//!
//! A retain of a string, a `bytes`, an object or an array is emitted inline: a
//! null test, a load of the count word, a compare against
//! [`nvs_runtime::IMMORTAL_REFCOUNT`] (not for an array) and a store of the
//! count plus one. It makes no call. A release outside an error landing block
//! is inline as well: it stores the count minus one when that leaves it above
//! zero, and otherwise calls the typed runtime entry from a cold block. So the
//! entry runs only for a count of one, which frees, and for an immortal count,
//! which it leaves alone. A release in a landing block stays a call, and so
//! does every retain and release of a tagged value.
//!
//! **What it spends,** counted in the instructions `nvs run --dump-asm`
//! prints: `benches/compare/cases/html-page` went from 2,247 to 2,342 (4.2%)
//! for the inline retain, and `json-api` from 3,875 to 4,051 (4.5%). The
//! inline release took them from 2,355 to 2,769 (17.6%) and from 4,096 to
//! 4,851 (18.4%). That is compiled code, held once per unit and per process,
//! never per request: memory footprint spent on one call fewer per release
//! that frees nothing. Inline in the landing blocks too, it was 3,937 and
//! 6,074 (67% and 48%) for code that runs only on an error, so those stay a
//! call. Most of the growth is Cranelift's register moves on the edges of the
//! extra blocks.
//!
//! **What it relies on**, asserted by a `const` block in `emit`: each header's
//! count is its first word, one `usize` of 64 bits, and only the request's own
//! thread touches it. A string's or an object's count of `IMMORTAL_REFCOUNT`
//! is never written, because that header may sit in read-only data. An array
//! has no such count. `tests/refcount_calls.rs` holds the inline retain and the
//! runtime entries to the same count on each kind.
//!
//! ## The hot-word checks
//!
//! Each is a load of one word from [`nvs_runtime::Ctx`] plus a
//! predicted-not-taken branch, and each is emitted unconditionally:
//!
//! * the **safepoint poll** at every [`nvs_ir::ir::InstKind::Safepoint`] —
//!   function entry and loop back edges, the fixed sites § *One tier* below
//!   argues;
//! * `rule:errors/on-limit`'s
//!   **call-stack compare**, riding the *first* of those polls so that it
//!   lands at function entry and nowhere else — one load, one compare against
//!   Cranelift's `get_stack_pointer`, branching to
//!   [`nvs_runtime::nvs_stack_check`]. It is the one of them that is
//!   *elided*: `emit::is_leaf` answers which functions cannot grow the stack
//!   past the reserve their caller already checked with, and those carry none;
//! * `rule:testing/debug-probes`'s **debug-flags check**, at every
//!   [`nvs_ir::ir::InstKind::StmtMarker`] (branching to
//!   [`nvs_runtime::nvs_probe_stmt`]), once at every two-way branch (on the
//!   edge taken, to [`nvs_runtime::nvs_probe_edge`]) and twice at every call
//!   site, before and
//!   after (branching to [`nvs_runtime::nvs_probe_call_enter`] and
//!   [`nvs_runtime::nvs_probe_call_exit`]). A call site is a call to a
//!   compiled method, labelled with its resolved target, or a `Core` member's
//!   call, labelled `Core\Class::member`. A call through a `callable` is
//!   probed inside `nvs_runtime::call_callable` instead, labelled
//!   `Class::invoke` for the callable's class, because a `Core` member calls a
//!   callback on that same path.
//!
//! None is behind a flag or a build configuration: `rule:testing/debug-probes`'s whole
//! argument is that a request already running must be able to have coverage
//! turned on, which a compiled-in-advance instrumented tier cannot do, and
//! `rule:errors/stack-depth`'s is that a stack limit no build enables is a limit that is there when
//! the runaway arrives. Their nothing-set cost is guarded in
//! `benches/abi-probe` (`tests/perf_guards.rs`), not asserted here — the
//! call-stack compare is the one that shows, as a one-time step in
//! `abi/frame_depth`, which is a benchmark that does nothing but call.
//!
//! # One tier, and scalar code
//!
//! **There is no interpreter.** Every program is compiled here before it
//! runs, so the semantics have one implementation to keep correct. This is
//! the baseline tier: a statically known scalar type gets a native
//! instruction and everything else a call into a runtime helper, which keeps
//! it close to an interpreter loop and easy to keep correct. An optimising
//! tier would sit behind the same [`nvs_ir`] boundary, and the safepoint poll
//! is where it would deoptimise.
//!
//! **A helper with an exact inline answer is inline, and the helper is its
//! slow path.** The truthiness of an `int`, a `uint` or a `float` is one
//! compare and calls nothing. A widening between `int`, `uint` and `float`
//! tests the range and converts, and calls its helper only outside the range,
//! so the error still has one source. A `string` or `bytes` `==` answers from
//! equal pointers or unequal lengths before `nvs_runtime::nvs_str_eq`. A class
//! test of a proven object answers from an equal class word before
//! `nvs_runtime::nvs_object_is_class` walks the parents. The test
//! `a_known_scalar_test_and_widening_call_no_helper` counts the calls left.
//!
//! **This tier is not where a program loses time.** A static call and a
//! `foreach` step cost a few nanoseconds, the uniform calling convention's
//! 16-byte argument slots included, and the `catch_unwind` around each helper
//! costs nothing on the path that does not throw. What a slow program pays
//! for is allocation count, in the runtime and the standard library. Two
//! limits are known and kept: Cranelift leaves redundant register moves and
//! unmerged block chains, which is this tier's ceiling and which nothing plans
//! to raise; and in the tightest loop most instructions are the hot-word
//! checks above, a few `Ctx` loads and branches around the loop's own work.
//! Removing those checks would give up `rule:testing/debug-probes`'s
//! guarantee that a running request can have its probes turned on, which is a
//! decision for that rule rather than a defect here.
//!
//! **Three savings are declined.** Cranelift's verifier stays on in every
//! build, because it turns an emitter bug into a compile error, and a warm
//! start from the artifact cache never pays it. A literal array key's hash is
//! not written into the code, because a compiled unit is cached across
//! processes and the hash key is drawn per process. No pass removes a retain
//! and the release that pairs with it, because a wrong pair is a memory-safety
//! bug and no measured program asks for it.
//!
//! **The safepoint poll is the one way a running request is stopped.** Every
//! flag [`nvs_runtime::SafepointFlags`] defines — the CPU-time and wall-clock
//! limits, cancellation, a collection, a debugger break, shutdown — is acted
//! on at the next poll. Its sites are function entry and loop back edges from
//! the first instruction this backend emitted, because adding them to a
//! backend that lacks them means rewriting it.
//!
//! **The emitted code is scalar.** Cranelift has no autovectorizer: its
//! vector instructions exist to lower wasm's fixed 128-bit SIMD. Little is
//! lost, because a request's hot path is refcounting, ordered-hash lookups and
//! tagged dispatch, and vectorizing a `float` reduction would reassociate its
//! additions and change the result. The Rust crates are built with no
//! `target-cpu` anywhere, so LLVM vectorizes them at each target's baseline
//! (SSE2, NEON) and a binary runs on the next machine. Wide SIMD arrives
//! through a dependency that detects the CPU at run time — `memchr` behind
//! every `regex` prefilter, `blake3` on the artifact cache — never through
//! `core::arch` in a crate of ours. A claimed SIMD win is checked twice:
//! callgrind's instruction counts (`rule:testing/perf-two-mechanisms`) do not
//! model vector throughput, and they flatter it.
//!
//! # What this backend lowers
//!
//! Exceptions are ordinary objects here: there is no `Ty::Throwable`, a user
//! class `extends Throwable` compiles like any other, and a typed `catch` is an
//! [`nvs_ir::ir::InstKind::ClassTest`] chain. A `finally` runs on every exit
//! from its region — `nvs_ir::lower::Lowering::lower_try` owns that policy
//! whole, and this backend emits the copies it lowers.
//!
//! **Calls.** An instance call whose resolved declaration some subtype
//! overrides, and the two shapes with no static answer at all
//! (`static::method(...)`/`new static(...)`, and a call resolving to a
//! declaration with no body), lower to
//! [`nvs_ir::ir::InstKind::CallVirtual`]/`NewDynamic`. They look the method up
//! on the receiver's or the late-static-binding class through
//! [`nvs_runtime::nvs_class_method`], and call the address it returns
//! indirectly under the same `rule:errors/propagation` signature. Every other
//! call binds straight to a label, because `nvs_types` answers "does anything
//! override this" for the whole program once
//! (`nvs_types::expr_table::ResolvedCall::overridden`).
//!
//! **Objects and arrays.** `New`, `FieldGet`, `FieldSet`, an instance `Call`,
//! every array instruction (`ArrayNew`, `ArrayGet`, `ArraySet`, `ArrayAppend`,
//! `ArraySpread`, `ArrayUnset` and `foreach`'s
//! `ArrayNextSlot`/`ArrayKeyAt`/`ArrayValueAt` cursor) and a
//! `Ty::Object`/`Ty::Array` retain/release compile against
//! [`nvs_runtime::object`]'s layout, the per-class slot table
//! [`nvs_ir::ir::Program::classes`] carries, and [`nvs_runtime::array`]'s
//! primitives. A Tier 0 `Core` member call
//! ([`nvs_ir::ir::InstKind::CoreCall`]) goes through the helper path
//! unchanged, and [`nvs_stdlib`]'s own docs say why it needs no path of its
//! own.
//!
//! **Integer `/` is the one operator that picks its result representation at
//! run time.** `rule:types/arithmetic` types `int / int` as `int|float`, so
//! `6/3` is an integer and `7/2` is not, and that union's representation is
//! [`nvs_ir::Ty::Tagged`]. `emit_binop` hands the row to its own
//! `emit_int_div`: a zero-divisor guard in front, then a branch on whether the
//! remainder is zero, joining at a phi that carries the tagged value. The
//! signed overflow `i64::MIN / -1` takes the inexact arm and gives a `float`.
//! `nvs_ir::lower::Lowering::coerce` absorbs the union back into a declared
//! `float`, which is what makes `float $avg = $sum / $n;` compile.
//!
//! **Integer `+`, `-`, `*` and unary `-` throw on overflow.** `emit_binop`
//! hands the binary rows to `emit_checked_int_arith` and `emit_unop` takes the
//! unary one. Each reads Cranelift's `sadd_overflow`/`uadd_overflow` family,
//! the flag the CPU already sets, so the cost is one predicted branch, and
//! raises `ArithmeticError` on [`nvs_ir::ir::Inst::on_error`]'s
//! edge through the shared `raise_arithmetic_error`, which the zero-divisor
//! guards use too. The signed and unsigned rows are different instructions: a
//! carry out of bit 63 is not a sign flip, which keeps `uint` exact over
//! `0 … 2^64−1`.
//!
//! **A binary operator takes both operands in one representation.** A mixed
//! numeric pair never reaches here: `nvs_ir::lower` settles `1 + 1.5` by
//! widening the integer side and `$n < $f` by a helper, so a `BinOp` whose
//! operands differ in representation is an internal error.
//!
//! # A `Terminator::Switch` is a compare chain
//!
//! **This is a stated bound.** `nvs_ir::ir::Terminator::Switch` lowers to one
//! compare and branch per case, in case order. That is correct for any case
//! set, and the IR does not require a dense or sorted one. Its one producer is
//! `rule:iteration/generators`'s generator resumption: one arm per `yield`,
//! plus the entry and exhausted arms. So a generator with `k` `yield`s pays up
//! to `k + 2` compares on every resume, and a request's latency grows with the
//! number of `yield`s in one generator body, never with its input.
//!
//! A Novis `switch` statement never reaches this terminator. It lowers to a
//! `Branch` chain (`nvs_ir::lower::Lowering::lower_switch`), because a label is
//! any expression of the subject's type.
//!
//! What closes it: a Cranelift `br_table` over a dense case set, chosen here
//! when the cases are contiguous integers, and `lower_switch` recognising a
//! dense all-integer `switch` and emitting the terminator. It waits for a
//! measured program whose resumes or `switch` show up in a profile.

mod constants;
mod emit;
pub mod pieces;
mod pool;
mod ty;

#[doc(hidden)]
pub use emit::helper_symbol;
#[doc(hidden)]
pub use pool::{
    Stop, compile_thread_priorities, current_thread_priority, stopping, with_compile_threads,
};

use parking_lot::Mutex;
use std::sync::Arc;

use cranelift::prelude::*;
use cranelift_jit::{JITBuilder, JITMemoryProvider, JITModule, SystemMemoryProvider};
use cranelift_module::{Linkage, Module, ModuleError};
use cranelift_object::{ObjectBuilder, ObjectModule};
use memmap2::{Mmap, MmapMut};
use nvs_ir::Program;
use nvs_runtime::NvsFn;
use rustc_hash::FxHashMap;
use wasmtime_internal_jit_icache_coherence as icache;

pub use ty::clif_ty;

/// Why a program could not be compiled.
///
/// Every variant is an *engine* failure — a shape this backend does not lower
/// yet, or a host that cannot host a JIT. None of them is a user diagnostic:
/// `nvs run` has already run `nvs_types::check_program` and reported every
/// diagnostic before a single instruction is emitted.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CodegenError {
    /// An IR shape this backend does not lower.
    #[error("nvs-codegen does not lower {0} yet")]
    Unsupported(String),
    /// A question the IR's own invariants say is never asked, asked anyway.
    ///
    /// Always an engine bug rather than a language hole, exactly as
    /// [`CodegenError::UnknownTarget`] is, and separated from
    /// [`CodegenError::Unsupported`] for that reason rather than for its
    /// wording: `bun nv holes` reads the `Unsupported` constructor as the
    /// inventory of shapes the language still refuses, and a bug sitting on
    /// that worklist is an item no session can ever close.
    /// `crates/nvs-ir/tests/refusals.rs` is the gate over that inventory.
    #[error("internal error: {0}")]
    Internal(String),
    /// Cranelift rejected the generated code, or the JIT module did.
    ///
    /// Rendered with the source's `Debug` as well as its `Display`: a verifier
    /// rejection's `Display` is the bare words "Verifier errors", and the
    /// instruction and value it actually names — the only part that says
    /// *which* lowering is wrong — lives one level down in the `Debug` form.
    #[error(
        "internal error: cranelift rejected the code generated for `{function}`: {source} \
         ({source:?})"
    )]
    Cranelift {
        /// The Novis function being compiled.
        function: String,
        /// What Cranelift reported.
        source: Box<ModuleError>,
    },
    /// A call naming a function this compilation unit does not define.
    ///
    /// Always an engine bug rather than a user error: `nvs_types` resolved
    /// the target before lowering ever rendered its label, so a unit that
    /// contains the call and not the callee was assembled wrong.
    #[error("internal error: `{caller}` calls `{target}`, which this unit does not define")]
    UnknownTarget {
        /// The Novis function containing the call.
        caller: String,
        /// The `"Class::method"` label it named.
        target: String,
    },
    /// The host machine cannot run a Cranelift JIT at all.
    #[error("this host is not a supported cranelift target: {0}")]
    UnsupportedHost(String),
    /// A newer change outdated the compile, and its stop test
    /// ([`pool::stopping`]) stopped it before its next function. It is not a
    /// failure of the program, and nothing reports it.
    #[error("the compile was stopped by a newer change")]
    Stopped,
    /// A stub ([`nvs_ir::ir::Stub`]) that must be emitted: its record no
    /// longer holds, and a stub has no blocks to emit. The caller lowers the
    /// program again, every file of it, and compiles once more. It is not a
    /// failure of the program.
    #[error("internal error: `{0}` must be emitted, and its file was not lowered")]
    NotLowered(String),
}

/// One compiled compilation unit: the addresses of its native code, and the
/// class table that keeps the pages that code lives on mapped.
///
/// The pages belong to the class table ([`nvs_runtime::ClassTable::keep_code`]),
/// so they are unmapped when the last handle to the table drops: the unit's
/// own, and any [`nvs_runtime::ErrorClass`] a context still holds. A recompile
/// therefore frees the old unit's code once the last request using it ends.
///
/// # Calling into a unit from Rust
///
/// A compiled function's argument array is `[receiver, ...declared arguments]`
/// — `1 + arity` slots, slot 0 the implicit receiver and the first declared
/// parameter at slot **1**. [`nvs_runtime::NvsFn`] owns that rule. What matters
/// on this side of it is that [`nvs_runtime::call`] is handed a pointer and
/// never a length, so a hand caller that passes the declared arguments alone
/// reads one `Value` past the end of its own slice for *every* parameter and
/// gets no diagnostic from anywhere — it answers with whatever was next in
/// memory, which on a given platform can be the right answer by luck.
///
/// So the shape is not documented at the caller, it is **named**: take the
/// entry point that matches what you are calling and there is nothing left to
/// spell wrong.
///
/// | You are calling | Take |
/// |---|---|
/// | the entry script frame, which has no receiver at all | [`Self::script`], then [`ScriptFn::call`] |
/// | a `static` method — receiver is the called class | [`Self::call_static`] |
/// | an instance method, on a fresh instance | [`Self::call_on_new_instance`] |
/// | `rule:testing/fixtures`'s fixture | [`Self::build_fixture`] |
/// | nothing — you only want to know it compiled | [`Self::has_function`] |
///
/// [`Self::raw_function`] is the escape hatch underneath all of them, and the
/// only callers it should have are `benches/abi-probe`'s three, which build the
/// slot array once outside a timed loop on purpose. Reaching for it anywhere
/// else means writing the receiver slot by hand, which is the thing this list
/// exists to stop.
pub struct Unit {
    /// Kept alive for its *descriptors* and for the pages it owns: every
    /// address in [`Unit::entries`] points into those pages. The compiled code holds each one's
    /// address as a baked-in constant (see [`Classes`]), so the table must
    /// outlive every instance and every frame that can allocate one. Moving
    /// the table here is safe because each descriptor is individually boxed —
    /// only the `Vec`'s own three words move, never a `ClassDesc`.
    ///
    /// Shared rather than owned outright so a [`nvs_runtime::ErrorClass`]
    /// handed to a [`nvs_runtime::Ctx`] can keep it alive by itself — that is
    /// what makes installing one need no `unsafe` at the call site.
    ///
    /// The share is atomic because one compiled unit is read by every core
    /// (`rule:security/isolate-shares-nothing`'s "immutable compiled code" is
    /// the whole of what crosses), so the handle has to be able to. What that
    /// costs is one atomic increment per install rather than one non-atomic
    /// one, against a table the unit owns exactly one of —
    /// `rule:programs/memory-priority`'s trade in the direction it is meant to
    /// go.
    classes: std::sync::Arc<nvs_runtime::ClassTable>,
    /// Every compiled function's address and declared arity, by its name ([`Functions`]).
    functions: Functions,
    /// This unit's static-property initializers, in the slot order the
    /// compiled code baked in — `nvs_ir::ir::Program::statics`' own order.
    /// Handed to a context by [`Unit::install_in`].
    ///
    /// Shared rather than owned outright for the reason `classes` is: a context
    /// armed from this list keeps it, so an `rule:security/isolate-shares-nothing` method-entry isolate of
    /// that context can arm itself against the same slot numbering with no unit
    /// in hand (`nvs_runtime::Ctx::method_isolate`). Atomically shared for the
    /// reason `classes` is too: the unit behind it is one per program, not one
    /// per core.
    statics: std::sync::Arc<[Option<nvs_runtime::FieldDefault>]>,
    /// The recipe of each of the program's constant arrays, in the slot order the
    /// compiled code baked in ([`crate::constants`]). [`Unit::install_in`] arms a
    /// context with it, and each core builds the arrays once.
    constant_arrays: std::sync::Arc<[nvs_runtime::FieldDefault]>,
    /// The program version's call table, for code placed per source file
    /// ([`Placed::calls`]). Handed to a context by [`Unit::install_in`].
    /// [`None`] for code placed as one mapping.
    calls: Option<Arc<[usize]>>,
    /// Under the debug switch, each function's slot table by the same name as
    /// [`Unit::functions`], and empty without it — see [`Unit::debug_slots`].
    debug_slots: FxHashMap<String, Vec<nvs_ir::ir::DebugSlot>>,
    /// Under the debug switch, the armed byte of every stop site — see
    /// [`Unit::debug_sites`]. The code pages keep a second handle, because
    /// compiled code reads the table for as long as they are mapped.
    debug_sites: Option<Arc<nvs_runtime::SiteTable>>,
    /// Under the debug switch, every function's name at its index in
    /// `nvs_ir::Program::functions`, the number a frame record carries — see
    /// [`Unit::debug_function`]. Empty without it.
    debug_functions: Vec<String>,
    /// For a mutation run's schema, the word that names its active mutant —
    /// see [`Unit::set_active_mutant`]. `None` for every other unit. The code
    /// pages keep a second handle, because compiled code reads the word for as
    /// long as they are mapped.
    mutant_switch: Option<Arc<std::sync::atomic::AtomicU32>>,
    /// Every extension class the unit calls a method of, sorted and each once — see
    /// [`Unit::extension_classes`].
    extension_classes: Box<[String]>,
    /// Every copy the ownership pass kept, as [`Program::copies`] lists them
    /// — see [`Unit::copies`].
    copies: Box<[nvs_ir::copies::KeptCopy]>,
}

/// A [`Unit`]'s functions by name: where each was placed and the arity it was compiled with, so
/// [`Unit::call_static`] can check an argument count against it.
///
/// # Why it is `Send` and `Sync`
///
/// A JIT unit's `entries` has `*const u8`, and a raw pointer is neither. Each is the address of a
/// function inside pages that the unit's class table keeps mapped, so it is valid on every core for
/// as long as the unit is. To move or read an address needs no contract. To call through it does,
/// and that call is `unsafe` itself. The two impls are here and not on [`Unit`], so the compiler
/// checks every other field of a unit.
enum Functions {
    /// A unit compiled in process: each address and shape, read off the module at `finish`.
    ///
    /// **What it spends:** one `String` key and one address, and one key and one `MethodShape`,
    /// per compiled function, per unit. The builder filled the shapes in its declaration pass,
    /// so they are moved here and not copied.
    Jit {
        entries: FxHashMap<String, *const u8>,
        shapes: FxHashMap<String, MethodShape>,
    },
    /// A unit placed from pieces: each function's index by its name, and its arity by index.
    /// An address is asked of the placed code when it is looked up, so a compile builds no map
    /// of addresses and copies no name.
    ///
    /// **What it spends:** the name map the code generator built for the compile, which shares
    /// the program's names, and 4 bytes per function, per unit. A lookup costs one map lookup
    /// and [`Placed::address_of`], once per program swap or per hand call, never per request.
    Placed {
        names: FxHashMap<Arc<str>, usize>,
        arities: Box<[u32]>,
        code: Arc<dyn Placed>,
    },
}

#[expect(
    unsafe_code,
    reason = "a JIT unit's addresses are the one field that blocks the auto trait, and each \
              points into pages the unit's class table keeps mapped"
)]
// SAFETY: as the type's own documentation says. The maps beside the addresses and the `Placed`
// owner are `Send` by their own types.
unsafe impl Send for Functions {}

#[expect(
    unsafe_code,
    reason = "nothing writes a `Functions` after it is built, and a shared read of an address \
              is a read of a number"
)]
// SAFETY: as `Send` above. No method takes `&mut self`, and no field has interior mutability.
unsafe impl Sync for Functions {}

impl Functions {
    /// The address of the function `name`, or `None` for a function this unit did not compile.
    fn address(&self, name: &str) -> Option<*const u8> {
        match self {
            Self::Jit { entries, .. } => entries.get(name).copied(),
            Self::Placed { names, code, .. } => code.address_of(*names.get(name)?, name),
        }
    }

    /// The declared arity of the function `name`.
    fn arity(&self, name: &str) -> Option<u32> {
        match self {
            Self::Jit { shapes, .. } => shapes.get(name).map(|shape| shape.arity),
            Self::Placed { names, arities, .. } => arities.get(*names.get(name)?).copied(),
        }
    }

    /// Every compiled function's name, in no order.
    fn names(&self) -> Vec<&str> {
        match self {
            Self::Jit { entries, .. } => entries.keys().map(String::as_str).collect(),
            Self::Placed { names, code, .. } => names
                .iter()
                .filter(|(name, index)| code.address_of(**index, name).is_some())
                .map(|(name, _)| &**name)
                .collect(),
        }
    }
}

/// Every extension class a call in `program` names, sorted and each once: the classes of its
/// [`nvs_ir::ir::InstKind::ExtensionCall`]s. Both ways a [`Unit`] is made read it, so a unit from
/// the artifact cache knows the same classes as one compiled now.
///
/// **What it costs:** one compare per instruction, per compile and per cache load, off the request
/// path. Building the set inside the lowering would need a new output from each of its three
/// function entry points.
fn extension_classes(program: &Program) -> Box<[String]> {
    let mut classes: Vec<String> = Vec::new();
    for function in &program.functions {
        for class in function.extension_classes() {
            if !classes.iter().any(|seen| seen == class) {
                classes.push(class.to_owned());
            }
        }
    }
    classes.sort();
    classes.into_boxed_slice()
}

/// The pages of a unit this process compiled: `cranelift-jit`'s own mapping,
/// unmapped when this drops.
///
/// A [`Unit`]'s addresses are raw pointers into pages somebody owns, and there
/// are two somebodies: this, and a [`Placed`] loader holding the private
/// mapping it placed a cached payload into
/// (`rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`).
/// Either is handed to the unit's class table, which drops it with its last
/// handle, so both unmap at the same moment. A loader's mapping unmaps by its
/// own `Drop`. A `JITModule`'s does not, which is why this type exists.
///
/// **It owns the module from the moment the module exists.** [`UnitBuilder::new`]
/// wraps the `JITModule` in this before any function is declared, and the
/// builder compiles through [`Backend::module`]. So a compile that ends early,
/// with an error or a panic, drops the builder and frees whatever pages it had
/// mapped. Only [`UnitBuilder::finish`] moves this on, into the class table.
///
/// **The pages and the module are owned apart.** The module maps its pages
/// through a [`SharedPages`] provider, and this holds the provider too. Once
/// `finish` has read every address it needs, it frees the module with
/// [`JitPages::shed`] and keeps the pages. The module's own heap is its
/// declarations, its compiled blobs with their relocations and its copy of every
/// helper's name, and the code never reads any of it. On the registry app that is
/// 5.9 MB per unit. A finished unit keeps only its pages, so every unit the
/// compile cache and the cores' mount slots keep alive costs that much less.
///
/// Each `Mutex` is there because a `JITModule` and the provider are `Send` and
/// not `Sync`, and the table's owner must be both. The module's lock is never
/// taken: the builder and `Drop` reach it through `get_mut`. The provider's is
/// shared with the module's [`SharedPages`], which locks it at each page
/// request, free and finalize, and `Drop` locks it once to unmap the pages.
/// Only the owner of the unit reaches either side, so the lock never waits.
///
/// **What it spends:** one atomic increment per compile and one decrement per
/// free, for [`mapped_jit_units`], one atomic add per allocation the module
/// makes and one subtraction per free, for [`mapped_jit_bytes`], and one `Arc`
/// per unit for the provider.
///
/// **Declined:** a custom memory provider that frees its pages on drop. It
/// would change the allocator of every unit to fix the one path that never
/// ends in `finish`. [`SharedPages`] keeps `cranelift-jit`'s own provider.
struct JitPages {
    module: Mutex<Option<JITModule>>,
    pages: Arc<Mutex<Provider>>,
}

/// `cranelift-jit`'s own page provider, and the bytes it was asked for since
/// it last freed its pages, which [`MAPPED_JIT_BYTES`] includes.
struct Provider {
    pages: SystemMemoryProvider,
    bytes: usize,
}

impl Provider {
    /// Unmaps every page and takes this provider's bytes out of
    /// [`MAPPED_JIT_BYTES`].
    ///
    /// # Safety
    ///
    /// As [`JITMemoryProvider::free_memory`]: no address taken from these
    /// pages is used again.
    #[expect(
        unsafe_code,
        reason = "freeing the pages invalidates every address taken from them; \
                  the caller holds the contract"
    )]
    unsafe fn free(&mut self) {
        #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
        // SAFETY: the caller promises what the wrapped provider's method needs.
        unsafe {
            self.pages.free_memory();
        }
        MAPPED_JIT_BYTES.fetch_sub(
            std::mem::take(&mut self.bytes),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// `cranelift-jit`'s own page provider, behind a handle the module and its
/// [`JitPages`] share, so the pages outlive the module.
///
/// A `SystemMemoryProvider` frees nothing when it drops, and the module's drop
/// frees nothing either. So dropping the module leaves the pages mapped, and only
/// [`JitPages`]'s `Drop` unmaps them.
struct SharedPages(Arc<Mutex<Provider>>);

impl SharedPages {
    fn provider(&mut self) -> parking_lot::MutexGuard<'_, Provider> {
        self.0.lock()
    }
}

impl JITMemoryProvider for SharedPages {
    fn allocate(
        &mut self,
        size: usize,
        align: u64,
        kind: cranelift_jit::JITMemoryKind,
    ) -> std::io::Result<*mut u8> {
        let mut provider = self.provider();
        let at = provider.pages.allocate(size, align, kind)?;
        provider.bytes += size;
        MAPPED_JIT_BYTES.fetch_add(size, std::sync::atomic::Ordering::Relaxed);
        Ok(at)
    }

    #[expect(
        unsafe_code,
        reason = "the trait's method is unsafe; this forwards the caller's own \
                  contract to the provider it wraps"
    )]
    unsafe fn free_memory(&mut self) {
        #[expect(unsafe_code, reason = "forwarding the caller's own contract")]
        // SAFETY: the caller promises what the wrapped provider's method needs.
        unsafe {
            self.provider().free();
        }
    }

    fn finalize(
        &mut self,
        branch_protection: cranelift_jit::BranchProtection,
    ) -> cranelift_module::ModuleResult<()> {
        self.provider().pages.finalize(branch_protection)
    }
}

/// What a [`UnitBuilder`] compiles into: the module itself for an object file,
/// and [`JitPages`] around it for the JIT, so the JIT's pages have an owner
/// that frees them on every way out of a compile.
trait Backend {
    type Module: Module;
    fn module(&mut self) -> &mut Self::Module;
}

impl Backend for ObjectModule {
    type Module = Self;
    fn module(&mut self) -> &mut Self {
        self
    }
}

impl Backend for JitPages {
    type Module = JITModule;
    fn module(&mut self) -> &mut JITModule {
        self.module
            .get_mut()
            .as_mut()
            .expect("only `shed` and `Drop` take the module out of its pages")
    }
}

/// How many units this process compiled whose pages are still mapped.
static MAPPED_JIT_UNITS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many units this process compiled with the JIT still have their code
/// mapped. A program that is recompiled again and again holds this steady once
/// the requests using each old unit end.
#[must_use]
pub fn mapped_jit_units() -> usize {
    MAPPED_JIT_UNITS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The bytes of code and data this process's JIT units asked for and still
/// have mapped.
static MAPPED_JIT_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The bytes of code and data the units this process compiled with the JIT
/// still have mapped. These pages are outside the counted live heap. Each
/// allocation is mapped whole pages at a time, so the pages mapped are at most
/// one page more per allocation.
#[must_use]
pub fn mapped_jit_bytes() -> usize {
    MAPPED_JIT_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

impl JitPages {
    /// The module `builder` makes, mapping its pages through a provider this
    /// keeps a handle to.
    fn new(mut builder: JITBuilder) -> Self {
        let pages = Arc::new(Mutex::new(Provider {
            pages: SystemMemoryProvider::new(),
            bytes: 0,
        }));
        builder.memory_provider(Box::new(SharedPages(Arc::clone(&pages))));
        let module = JITModule::new(builder);
        MAPPED_JIT_UNITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        failpoint::MAPPED_HERE.with(|n| n.set(n.get() + 1));
        Self {
            module: Mutex::new(Some(module)),
            pages,
        }
    }

    /// Frees the module and keeps its pages mapped. `finish` calls this once it
    /// has read every address, because the code never reads the module's heap.
    fn shed(&mut self) {
        drop(self.module.get_mut().take());
    }
}

/// A test's way to end [`UnitBuilder::compile_all`] after its first function,
/// with an error or a panic, and to read how many units the test's own thread
/// has mapped.
///
/// [`MAPPED_JIT_UNITS`] counts for the whole process, and the tests of this
/// crate compile in parallel, so a test reads [`failpoint::MAPPED_HERE`]
/// instead: the same count, for the units mapped and freed on its own thread.
#[cfg(test)]
mod failpoint {
    use std::cell::Cell;

    /// How a compile ends at the failpoint.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Stop {
        Error,
        Panic,
    }

    thread_local! {
        /// The units this thread mapped less the units it freed.
        pub(crate) static MAPPED_HERE: Cell<isize> = const { Cell::new(0) };
        /// The failpoint this thread's next compile stops at.
        pub(crate) static STOP: Cell<Option<Stop>> = const { Cell::new(None) };
        /// [`MAPPED_HERE`] as the failpoint read it.
        pub(crate) static SEEN: Cell<Option<isize>> = const { Cell::new(None) };
    }

    /// Called after the first function's body is defined.
    pub(crate) fn hit() -> Result<(), super::CodegenError> {
        let Some(stop) = STOP.with(Cell::take) else {
            return Ok(());
        };
        SEEN.with(|seen| seen.set(Some(MAPPED_HERE.with(Cell::get))));
        match stop {
            Stop::Error => Err(super::CodegenError::Internal(
                "the test failpoint stopped this compile".to_owned(),
            )),
            Stop::Panic => panic!("the test failpoint stopped this compile"),
        }
    }
}

impl Drop for JitPages {
    fn drop(&mut self) {
        // A builder that never reached `finish` still has its module. Its drop
        // leaves the pages mapped, and they are unmapped below.
        self.shed();
        #[expect(
            unsafe_code,
            reason = "unmapping a JIT module's pages invalidates every address taken from it; \
                      the owner is dropped either by a builder that never handed out an \
                      address, or with the last handle to the class table, which every unit, \
                      error class and running frame of this code holds"
        )]
        // SAFETY: this owner is held by one of two things. Inside a
        // `UnitBuilder` that never reached `finish`, no function of the
        // unit was ever called and no address was taken from it, so nothing
        // can reach the pages. Inside the unit's `ClassTable`, the `Unit`
        // and every `ErrorClass` handed to a context share it. A frame of
        // this code runs only while its `Unit` is held, and a method row is
        // reached only through the table, so no frame is executing and no
        // address is called once the last handle drops. The module is gone,
        // so this is the last handle to the provider.
        unsafe {
            self.pages.lock().free();
        }
        MAPPED_JIT_UNITS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        failpoint::MAPPED_HERE.with(|n| n.set(n.get() - 1));
    }
}

/// A placed payload, read by the symbol names `nvs-codegen` emitted it under.
///
/// This is the loader's counterpart to `Module::get_finalized_function`, and
/// the whole of what [`Descriptors::bind`] and [`Descriptors::into_unit`] need
/// from `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`'s mapping: the addresses this unit's own functions ended up
/// at. Implemented outside this crate, by whoever owns those pages.
///
/// **`Send + Sync` is a supertrait because a [`Unit`] crosses cores.** One
/// compiled unit is shared by the whole fleet, so whatever owns its pages is
/// shared too, and stating that here is what keeps the `unsafe impl`s of a unit's
/// function table from having to vouch for an implementation in another crate. A
/// loader whose mapping is thread-affine cannot implement this trait, which is the
/// refusal the right way round.
///
/// # Safety
///
/// A unit calls each address with no check of its own, so an implementor promises:
///
/// - Each address [`Self::address_of`] returns is the start of the function that
///   `label` names, compiled by this crate from the program whose [`Descriptors`]
///   the value is given to. It lies in executable pages with the bytes a verified
///   entry or this compile gave.
/// - Each entry of [`Self::calls`] is zero or such an address, at the slot the code
///   calls it through.
/// - The value keeps every one of those pages mapped and unchanged until it is
///   dropped. That includes the code of each class the descriptors share with an
///   earlier unit ([`Descriptors::shared_classes`]).
#[expect(
    unsafe_code,
    reason = "a unit calls the addresses an implementor returns, and no type says what is at one"
)]
pub unsafe trait Placed: Send + Sync {
    /// Where this owner placed the function at `index` in the
    /// `nvs_ir::Program` the descriptors were built from, whose name there is
    /// `label`, or [`None`] if the payload defines no such function — which
    /// the loader treats as a skipped method row rather than an error, exactly
    /// as the JIT path skips an undefined one.
    fn address_of(&self, index: usize, label: &str) -> Option<*const u8>;

    /// The program version's call table, for code placed per source file under
    /// `[opcache] incremental` ([`table_slot_symbol`]). [`None`] for code placed
    /// as one mapping, whose calls are direct.
    fn calls(&self) -> Option<Arc<[usize]>> {
        None
    }
}

/// Publishes a mapping of freshly written bytes as code, and is the one place
/// Novis does it.
///
/// Changing the protection is not the whole step. On a machine whose
/// instruction cache is not coherent with its data cache — every aarch64 one —
/// the bytes just written sit in the D-cache while the I-cache may still hold
/// whatever was at those addresses before, so a core that jumps there fetches
/// the stale line and executes it. The architecture's answer is to invalidate
/// those lines and then serialize the fetch pipeline on **every** core that
/// might run the code, and a memory-protection call implies neither half. On a
/// coherent machine both are nothing, which is why the step is so easy to get
/// wrong in a second place and never notice.
///
/// It lives in this crate because there are two ways Novis publishes code and
/// they must not drift apart: `cranelift-jit` performs this sequence inside the
/// `finalize_definitions` that ends [`UnitBuilder`]'s JIT path, out of the same
/// implementation this calls, and
/// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`'s
/// loader in `nvs-cli` reaches it through here for the pages it placed a cached
/// payload into. One sequence, one place it can be got wrong.
///
/// The multi-core flush is not optional for Novis. A [`Unit`] crosses cores by
/// construction — that is what [`Placed`]'s `Send + Sync` states — so the core
/// that runs this code is generally not the core that wrote it.
///
/// Consuming the `MmapMut` is what makes W^X hold: the writable view is gone at
/// the call, so nothing can hold both.
///
/// # Errors
///
/// The platform refused to invalidate the cache, or refused to change the
/// mapping's protection. The caller is left holding a mapping it cannot
/// publish; on the loader's path that is a cache miss, on the JIT's it is
/// fatal.
pub fn make_executable(pages: MmapMut) -> std::io::Result<Mmap> {
    #[expect(
        unsafe_code,
        reason = "invalidating a cache line is an instruction with no safe spelling. The region \
                  named is this call's own live mapping — a pointer taken from it and a length \
                  read from it, both valid for the whole call because `pages` owns them — which \
                  is the entirety of what the call requires"
    )]
    // SAFETY: `pages` owns the mapping for the length of this call, so
    // `[as_ptr(), as_ptr() + len())` is one live region nothing else holds.
    unsafe { icache::clear_cache(pages.as_ptr().cast(), pages.len()) }
        .map_err(|source| std::io::Error::other(format!("{source:?}")))?;
    let pages = pages.make_exec()?;
    icache::pipeline_flush_mt().map_err(|source| std::io::Error::other(format!("{source:?}")))?;
    Ok(pages)
}

impl std::fmt::Debug for Unit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut names = self.functions.names();
        names.sort_unstable();
        f.debug_struct("Unit").field("functions", &names).finish()
    }
}

/// A [`Unit`]'s entry script frame, ready to run.
///
/// A script frame is the one compiled function with **no** implicit receiver
/// (`nvs_ir::lower`'s *No implicit receiver*), so its ABI slot array is empty.
/// This type is how that stops being something a caller has to know: there is
/// no argument to pass, so there is no argument to pass short, and [`Self::call`]
/// is the only spelling of the call.
///
/// It borrows its unit, so the pages of the frame stay mapped while it exists.
#[derive(Debug, Clone, Copy)]
pub struct ScriptFn<'u> {
    unit: &'u Unit,
    code: NvsFn,
}

impl ScriptFn<'_> {
    /// Runs the frame on `ctx`.
    ///
    /// # Panics
    ///
    /// If `ctx` is not armed for the frame's unit ([`Unit::install_in`]).
    ///
    /// # Errors
    ///
    /// The status the run reported, with its message left on `ctx` — this is
    /// [`nvs_runtime::call_unchecked`]'s own result, unchanged.
    pub fn call(self, ctx: &mut nvs_runtime::Ctx) -> Result<nvs_runtime::Value, i32> {
        self.unit.expect_armed(ctx);
        #[expect(
            unsafe_code,
            reason = "a script frame reads no slot, so the empty slice covers it"
        )]
        // SAFETY: `Unit::script` and `Unit::file_script` make this from a script
        // frame alone, which has no receiver and no parameter, so it reads no
        // argument slot at all. The borrow of the unit keeps its code mapped.
        unsafe {
            nvs_runtime::call_unchecked(self.code, ctx, &[])
        }
    }
}

impl Unit {
    /// Every class's `Core\Reflect` description, by class index, for the next unit of the
    /// same program to share where a class did not change ([`Descriptors::into_unit_sharing`]).
    /// Empty before the descriptions are built, which no finished unit is.
    #[must_use]
    pub fn class_table(&self) -> &Arc<nvs_runtime::ClassTable> {
        &self.classes
    }

    /// Every class's `Core\Reflect` description, by class index, for the next unit of the
    /// same program to share where a class did not change ([`Descriptors::into_unit_sharing`]).
    /// Empty before the descriptions are built, which no finished unit is.
    #[must_use]
    pub fn class_descriptions(&self) -> &[Arc<nvs_runtime::descriptions::ClassDescription>] {
        self.classes
            .descriptions()
            .map_or(&[], nvs_runtime::descriptions::Descriptions::classes)
    }

    /// Every extension class the unit calls a method of, sorted and each once. The emitter adds
    /// each class as it writes the call, so this costs no pass over the program. `nvs serve`
    /// reads it to load the built-in components a program calls before it accepts
    /// (`rule:packaging/the-first-party-components-are-built-in`).
    ///
    /// **Memory:** one string per distinct class called, per unit.
    #[must_use]
    pub fn extension_classes(&self) -> &[String] {
        &self.extension_classes
    }

    /// Every copy the ownership pass kept in this unit's program
    /// (`nvs_ir::copies`). A unit loaded from the artifact cache has the
    /// same rows, because they are read off the IR the front end lowered.
    ///
    /// **Memory:** one row per kept copy, per unit.
    #[must_use]
    pub fn copies(&self) -> &[nvs_ir::copies::KeptCopy] {
        &self.copies
    }

    /// This unit's **entry script frame**, ready to run: the top-level
    /// statements of the program's first file, which is what an embedder
    /// enters.
    ///
    /// `None` if no such frame was compiled. For a program that went through
    /// the front end that means the label drifted rather than that the program
    /// had no top-level statements — every file gets a frame, and
    /// [`nvs_ir::lower::ENTRY_SCRIPT_LABEL`] is the one home of the string the
    /// producer and this consumer both spell.
    #[must_use]
    pub fn script(&self) -> Option<ScriptFn<'_>> {
        self.raw_function(nvs_ir::lower::ENTRY_SCRIPT_LABEL)
            .map(|code| ScriptFn { unit: self, code })
    }

    /// The script frame called `label`, of a file that is not the entry: the
    /// frame a `require` site that names the file calls. `label` is
    /// [`nvs_ir::lower::file_script_label`] of the file. The frame returns the
    /// tagged `1` a `require` returns where its statements run out. `None` for
    /// a file this unit did not compile, and for a label that names no script
    /// frame: a method reads a receiver slot, which a script frame's call does
    /// not pass.
    #[must_use]
    pub fn file_script(&self, label: &str) -> Option<ScriptFn<'_>> {
        if !nvs_ir::lower::is_file_script_label(label) {
            return None;
        }
        self.raw_function(label)
            .map(|code| ScriptFn { unit: self, code })
    }

    /// Panics where `ctx` is not armed for this unit ([`Self::install_in`]).
    ///
    /// Compiled code reads the context's statics by this unit's slot numbers,
    /// and an exception it leaves on the context points into this unit's class
    /// table. On a context armed for another unit, or for none, both are reads
    /// of memory the code does not own. A unit with no `RuntimeError` class
    /// arms no table, so there is nothing to compare. Only a program built by
    /// hand, past the front end, is one.
    ///
    /// **Cost:** two pointer reads per entry from outside compiled code, so
    /// one comparison per request.
    fn expect_armed(&self, ctx: &nvs_runtime::Ctx) {
        let armed = ctx
            .unit_table()
            .is_some_and(|table| std::ptr::eq(table, Arc::as_ptr(&self.classes)));
        assert!(
            armed || self.classes.id_of("RuntimeError").is_none(),
            "this context is not armed for the unit: call `Unit::install_in` first"
        );
    }

    /// Whether this unit compiled a function called `name`.
    ///
    /// What a test asks when the claim is that a lowering *happened* — a
    /// property hook's `get` body, a namespaced method's class-qualified label
    /// — and nothing beyond it. It answers without handing back a pointer, so
    /// an existence check cannot quietly grow into a call that fills no
    /// receiver slot.
    #[must_use]
    pub fn has_function(&self, name: &str) -> bool {
        self.functions.address(name).is_some()
    }

    /// The slot table of the function `name`, when the unit was lowered under
    /// the debug switch (`nvs_ir::lower::with_debug_slots`), and `None`
    /// otherwise. A function with no variables has an empty table.
    ///
    /// Entry `i` describes the `i`th sixteen-byte `nvs_runtime::Value` of the
    /// function's slot area: the variable's name and the representation its
    /// declaration gives it
    /// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
    #[must_use]
    pub fn debug_slots(&self, name: &str) -> Option<&[nvs_ir::ir::DebugSlot]> {
        self.debug_slots.get(name).map(Vec::as_slice)
    }

    /// The armed byte of every stop site in the unit, indexed by the
    /// program-wide statement number `nvs_ir::Program::stmt_spans` uses. `None`
    /// for a unit lowered without the debug switch
    /// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
    #[must_use]
    pub fn debug_sites(&self) -> Option<&Arc<nvs_runtime::SiteTable>> {
        self.debug_sites.as_ref()
    }

    /// Makes mutant `k` of a mutation run's schema the active one, so each
    /// `nvs_ir::ir::InstKind::MutantOn(k)` test is true and every other is
    /// false. 0 runs the program unchanged. Returns `false`, and changes
    /// nothing, for a unit lowered without the mutant switch
    /// (`rule:testing/mutation-testing`).
    ///
    /// The run sets it between two mutants' tests, while no test runs, and
    /// starting the next test orders the store before the code's loads.
    pub fn set_active_mutant(&self, k: u32) -> bool {
        let Some(word) = &self.mutant_switch else {
            return false;
        };
        word.store(k, std::sync::atomic::Ordering::Release);
        true
    }

    /// The name of the function a frame record's index names
    /// ([`nvs_runtime::Frame::function`]), under the debug switch. `None`
    /// without it or for an index past the unit.
    #[must_use]
    pub fn debug_function(&self, index: u32) -> Option<&str> {
        self.debug_functions
            .get(usize::try_from(index).ok()?)
            .map(String::as_str)
    }

    /// The runtime descriptor this unit built for `label`, or `None` for a
    /// class the program never declared.
    ///
    /// Borrowed from the table the unit owns, so it is readable without
    /// `unsafe` — see `nvs_runtime::ClassTable::desc_of`. What compiled code
    /// holds is that descriptor's address, baked in at every site that
    /// allocates or tests an instance.
    #[must_use]
    pub fn class_desc(&self, label: &str) -> Option<&nvs_runtime::ClassDesc> {
        self.classes.desc_of(label)
    }

    /// The raw code pointer compiled under `name`, with **its whole ABI
    /// contract left to the caller**.
    ///
    /// The pointer alone is not enough to call a method with. Slot 0 of the
    /// argument array is the implicit receiver and the first declared parameter
    /// is at slot 1 ([`NvsFn`] owns the rule), so a caller that hands
    /// [`nvs_runtime::call`] the declared arguments alone reads one `Value`
    /// past the end of its own slice for every parameter, on every platform,
    /// with no diagnostic anywhere.
    ///
    /// Nothing in this workspace should reach for this except a measurement
    /// that has to build its slot array once, outside the loop it is timing.
    /// [`Unit`]'s own docs name the entry point for every other shape, and one
    /// of them fills the receiver slot for you.
    #[must_use]
    #[expect(
        unsafe_code,
        reason = "an address becomes a callable only by a transmute, and each address \
                  here is a finished function that this crate declared with `NvsFn`'s \
                  signature"
    )]
    pub fn raw_function(&self, name: &str) -> Option<NvsFn> {
        let code = self.functions.address(name)?;
        // SAFETY: a JIT unit's addresses are its own module's, read after
        // `finalize_definitions`. A placed unit's come from its `Placed`, whose
        // `# Safety` promises the function `name` compiled by this crate, which
        // declares each with `NvsFn`'s signature. Calling the result is unsafe,
        // and the caller of that call vouches for its slots.
        Some(unsafe { std::mem::transmute::<*const u8, NvsFn>(code) })
    }

    /// A handle on the class a runtime helper's bare-message failure is
    /// promoted to — `RuntimeError`, which is what "the world said
    /// no" means.
    ///
    /// `None` only if the unit somehow declares no such class, which the
    /// seeded exception tree (`nvs_hir::errors`) makes impossible for a
    /// program that went through the front end.
    ///
    /// The returned handle shares ownership of the descriptor table, so it may
    /// safely outlive this `Unit` — see [`nvs_runtime::ErrorClass`].
    #[must_use]
    pub fn runtime_error_class(&self) -> Option<nvs_runtime::ErrorClass> {
        let id = self.classes.id_of("RuntimeError")?;
        Some(nvs_runtime::ErrorClass::new(
            std::sync::Arc::clone(&self.classes),
            id,
        ))
    }

    /// Constructs the class labelled `class` and calls its `method` on the
    /// fresh instance, then `after` on it — `rule:testing/runner-is-strict`'s one test, run from outside compiled code.
    ///
    /// `None` when this unit declares no such class, which is an internal
    /// inconsistency for a runner whose roster (`nvs_types::ExprTypeTable::tests`)
    /// came out of the same compile — the label is the same string both tables
    /// are keyed by. Everything past that is
    /// [`nvs_runtime::construct_and_call`]'s, including which statuses mean the
    /// test failed.
    ///
    /// This is where the descriptor's liveness is *provable* rather than
    /// promised, which is why the entry point is here and not in `nvs-cli`:
    /// the table is owned by `self`, so the pointer is live for the borrow.
    ///
    /// The number of `args` is compared there, and nothing else of them.
    ///
    /// # Panics
    ///
    /// If `ctx` is not armed for this unit ([`Self::install_in`]).
    ///
    /// # Errors
    ///
    /// [`nvs_runtime::construct_and_call`]'s status, with its message left on
    /// `ctx`.
    ///
    /// # Safety
    ///
    /// Each entry of `args` is a live value of the type that the parameter of
    /// `method` at its position declares, and no parameter is `inout`. The call
    /// borrows them, so the caller keeps its references until it returns.
    #[expect(
        unsafe_code,
        reason = "the types of the arguments are the caller's obligation, and no signature \
                  can express them"
    )]
    pub unsafe fn call_on_new_instance(
        &self,
        ctx: &mut nvs_runtime::Ctx,
        class: &str,
        method: &str,
        args: &[nvs_runtime::Value],
        after: &mut nvs_runtime::AfterTest<'_>,
    ) -> Option<Result<(), i32>> {
        self.expect_armed(ctx);
        let desc = self.classes.desc(self.classes.id_of(class)?);
        #[expect(
            unsafe_code,
            reason = "the descriptor came out of the table this unit owns, so \
                      it is live for the whole of this borrow — and for the \
                      call, `ctx` holding a shared handle on the same table \
                      through `install_in`; the caller gave the arguments"
        )]
        // SAFETY: as the reason says. `expect_armed` compared the table of `ctx`
        // with this one, so the instance may outlive this borrow on `ctx`. The
        // types of `args` are this function's own `# Safety`.
        Some(unsafe { nvs_runtime::construct_and_call(ctx, desc, method, args, after) })
    }

    /// Calls the `static` method `Class::method` from outside compiled code,
    /// with `args` in written order and nothing else — this fills the receiver
    /// slot [`Self::raw_function`] leaves to the caller.
    ///
    /// A `static` method's receiver is the **called class**, so slot 0 gets
    /// this unit's descriptor for `class` rather than a null: late static
    /// binding reads that slot, and a null there would answer `static::` with
    /// a wild pointer instead of the class the caller named. The descriptor is
    /// process-wide and immortal, so unlike an instance receiver it needs no
    /// reference taken for the call.
    ///
    /// `class` names the function to call **and** the class that reaches the
    /// receiver slot. An inherited body is compiled once, under the class that
    /// declares it, so a method `Derived` inherits is reached here by naming
    /// `Base`, and then `static::` inside it answers `Base` too.
    /// [`Self::call_static_as`] names the two apart, for a caller that needs
    /// `Derived` as the called class.
    ///
    /// `None` when this unit declares no such class or compiled no such
    /// method, which is an internal inconsistency for a label that came out of
    /// the same compile.
    ///
    /// # Panics
    ///
    /// If `args` is not as long as the method's declared arity. That is the
    /// second half of the same defect the receiver slot is the first half of:
    /// a short slice leaves the callee reading slots this frame does not own,
    /// and nothing downstream can notice, because `nvs_runtime::call` is handed
    /// a pointer and never a length.
    ///
    /// A panic rather than the recorded fault
    /// [`nvs_runtime::construct_and_call`] answers the same condition with,
    /// and the difference is deliberate: that one serves a `nvs test` runner
    /// where a mismatched roster is a user program's inconsistency to report,
    /// while every caller of this one is Rust code in this workspace, for which
    /// a wrong count is a bug in the test rather than an outcome. A status
    /// would also be indistinguishable from one the callee itself raised —
    /// `tests/stack_limit.rs` asserts on exactly `Err(FATAL)` from a call made
    /// through here, and would go on passing.
    ///
    /// # Errors
    ///
    /// The status the call reported, with its message left on `ctx`.
    ///
    /// # Safety
    ///
    /// Each entry of `args` is a value of the type that the parameter at its
    /// position declares, and the caller transfers one reference with it. No
    /// parameter is `inout`.
    #[expect(
        unsafe_code,
        reason = "the types and the references of the arguments are the caller's \
                  obligation, and no signature can express them"
    )]
    pub unsafe fn call_static(
        &self,
        ctx: &mut nvs_runtime::Ctx,
        class: &str,
        method: &str,
        args: &[nvs_runtime::Value],
    ) -> Option<Result<nvs_runtime::Value, i32>> {
        // SAFETY: the caller gives what the callee asks of `args`, and the called
        // class is the declaring one.
        unsafe { self.call_static_as(ctx, class, class, method, args) }
    }

    /// [`Self::call_static`] with the called class named apart from the class
    /// that declares the method: the compiled function is `declared::method`,
    /// and slot 0 gets `called`'s descriptor, so `static::` inside the body
    /// answers `called`. A `nvs test` runner calls a hook or fixture that a
    /// subclass inherits this way.
    ///
    /// # Panics
    ///
    /// If `args` is not as long as the method's declared arity, for
    /// [`Self::call_static`]'s reason, or if `ctx` is not armed for this unit
    /// ([`Self::install_in`]).
    ///
    /// # Errors
    ///
    /// The status the call reported, with its message left on `ctx`.
    ///
    /// # Safety
    ///
    /// Only the count of `args` is compared. Each entry is a value of the type
    /// that the parameter at its position declares, and the caller transfers one
    /// reference with it. No parameter is `inout`. `called` is `declared` or a
    /// subclass of it, because the body reads the static members and methods of
    /// `static::` from it.
    #[expect(
        unsafe_code,
        reason = "the types and the references of the arguments and the relation of the \
                  two classes are the caller's obligation"
    )]
    pub unsafe fn call_static_as(
        &self,
        ctx: &mut nvs_runtime::Ctx,
        declared: &str,
        called: &str,
        method: &str,
        args: &[nvs_runtime::Value],
    ) -> Option<Result<nvs_runtime::Value, i32>> {
        self.expect_armed(ctx);
        let class = called;
        let label = format!("{declared}::{method}");
        let target = self.raw_function(&label)?;
        // Both are recorded per compiled function, so a hit in one is a hit in the other.
        let arity = self.functions.arity(&label)?;
        assert_eq!(
            usize::try_from(arity).unwrap_or(usize::MAX),
            args.len(),
            "`{label}` declares {arity} parameter(s) and this call supplies {}",
            args.len()
        );
        let desc = self.classes.desc(self.classes.id_of(class)?);
        #[expect(
            unsafe_code,
            reason = "the descriptor is of the table this unit owns, which the borrow of \
                      `self` keeps for the call"
        )]
        // SAFETY: as the reason says.
        let receiver = unsafe { nvs_runtime::Value::class_desc(desc) };
        let mut slots = Vec::with_capacity(args.len() + 1);
        slots.push(receiver);
        slots.extend_from_slice(args);
        #[expect(
            unsafe_code,
            reason = "the assert above compared the count, slot 0 is the receiver, and \
                      the caller gave each argument its declared type and a reference"
        )]
        // SAFETY: as the reason says, and `target` is this unit's own code, which
        // the borrow of `self` keeps mapped.
        let result = unsafe { nvs_runtime::call_unchecked(target, ctx, &slots) };
        Some(result)
    }

    /// Builds `rule:testing/fixtures`'s fixture `method` of `class` into `fixtures`,
    /// calling it with the values `needs` names — the ones the checker
    /// resolved its own parameters to, and therefore ones an earlier call
    /// already built.
    ///
    /// A fixture is `static` (`nvs_types::code::E_FIXTURE_METHOD_SHAPE`), so
    /// it is reached as the compiled function `Class::method` rather than
    /// through a descriptor's method table: there is no receiver, and a call
    /// through that table would put one in slot 0 and shift every argument
    /// past it.
    ///
    /// `declared` is the class whose compiled function is called, and `class`
    /// the called class [`Self::call_static_as`] names: the two differ for a
    /// fixture `class` inherits.
    ///
    /// `None` when this unit compiled no such function, which is an internal
    /// inconsistency for a roster that came out of the same compile.
    ///
    /// # Errors
    ///
    /// The status [`nvs_runtime::Fixtures::build`] gives, with its message left on
    /// `ctx`.
    ///
    /// # Panics
    ///
    /// If `needs` is not as long as the fixture's declared arity, or if `ctx` is
    /// not armed for this unit ([`Self::install_in`]).
    ///
    /// # Safety
    ///
    /// Only the count of `needs` is compared. Each one names a fixture whose
    /// method returns the type that the parameter at its position declares, and
    /// no parameter is `inout`. `class` is `declared` or a subclass of it. Every
    /// call on one `fixtures` is for this unit.
    #[expect(
        unsafe_code,
        reason = "the types of the named fixtures and the relation of the two classes are \
                  the caller's obligation"
    )]
    pub unsafe fn build_fixture(
        &self,
        ctx: &mut nvs_runtime::Ctx,
        fixtures: &mut nvs_runtime::Fixtures,
        declared: &str,
        class: &str,
        method: &str,
        needs: &[String],
    ) -> Option<Result<(), i32>> {
        self.expect_armed(ctx);
        let label = format!("{declared}::{method}");
        let target = self.raw_function(&label)?;
        let arity = self.functions.arity(&label)?;
        assert_eq!(
            usize::try_from(arity).unwrap_or(usize::MAX),
            needs.len(),
            "the fixture `{label}` declares {arity} parameter(s) and this call names {}",
            needs.len()
        );
        let desc = self.classes.desc(self.classes.id_of(class)?);
        #[expect(
            unsafe_code,
            reason = "the descriptor is of the table this unit owns, which the borrow of \
                      `self` keeps for the call"
        )]
        // SAFETY: as the reason says.
        let receiver = unsafe { nvs_runtime::Value::class_desc(desc) };
        #[expect(
            unsafe_code,
            reason = "`target` is this unit's own compiled function and `receiver` a class of \
                      its table, both live while `self` is borrowed; the caller gave the rest"
        )]
        // SAFETY: as the reason says. The assert above compared the count, and
        // `expect_armed` compared the class table of `ctx` with this unit's. The
        // types of `needs`, the class and the one unit per set are this
        // function's own `# Safety`.
        let built = unsafe { fixtures.build(ctx, method, target, receiver, needs) };
        Some(built)
    }

    /// Hands `ctx` this unit's class table. **Every embedder calls this before
    /// running any of the unit's code**, whether or not it cares about `catch`.
    ///
    /// Several obligations share the one call, and *Safety* below is the
    /// reason it is not optional:
    ///
    /// 1. *Behaviour.* A runtime helper's failure carries a message and a
    ///    class name from `rule:errors/throwable-hierarchy`; the installed class
    ///    is the anchor that resolves the name to a catchable object with a
    ///    backtrace ([`nvs_runtime::Ctx::set_runtime_error_class`]).
    /// 2. *Safety.* Compiled code bakes each descriptor's address in as a
    ///    constant (see [`Classes`]), so an exception object still sitting on
    ///    the context points into this table and nothing else keeps it alive.
    ///    The handle installed here shares ownership of the table, which is
    ///    what makes a `Ctx` safe to outlive the `Unit` whose code it ran.
    ///    Skip the call and drop the `Unit` first, and `Ctx::pending` reads
    ///    freed memory — a use-after-free with no `unsafe` at the call site.
    /// 3. *State.* A `static` property's storage is the **request's**, not the
    ///    process's (`nvs_runtime::ctx`'s own docs), so arming it is part of
    ///    arming the context. Compiled code indexes that vector by a slot
    ///    number this unit fixed at compile time, which is why the unit hands
    ///    it over rather than an embedder building one. The list is **shared**
    ///    with the context, not copied into it, so a context can afterwards arm
    ///    a child against this unit's numbering with no `Unit` in hand — which
    ///    is what an `rule:security/isolate-shares-nothing` method entry is
    ///    (`nvs_runtime::Ctx::method_isolate`, and `nvs_runtime::script`'s
    ///    module doc for why that needs no resolver).
    /// 4. *Reach.* A class named in a serialized payload is resolved against
    ///    this unit's table and then against the `Core` library's
    ///    ([`nvs_runtime::Ctx::class_desc`]), and the second of those is a
    ///    process-wide table no unit holds. It is installed here rather than at
    ///    each embedder's boot because *here* is the call they all already
    ///    make: a site that missed it would be a `Core\Time\Instant` that
    ///    round-trips through `Core\Cache` under one command and is refused as
    ///    unresolvable under another.
    ///
    /// It also arms the context with this core's set of the unit's constant
    /// arrays, which [`Self::take_on_this_core`] has built on a server core.
    ///
    /// **`ctx` has run no code yet.** A second unit's table would replace the
    /// first one's and free it under the objects made from it
    /// ([`nvs_runtime::Ctx::set_runtime_error_class`]).
    pub fn install_in(&self, ctx: &mut nvs_runtime::Ctx) {
        if let Some(class) = self.runtime_error_class() {
            ctx.set_runtime_error_class(class);
        }
        ctx.set_core_classes(nvs_stdlib::core_class_desc);
        ctx.install_statics(std::sync::Arc::clone(&self.statics));
        if !self.constant_arrays.is_empty() {
            ctx.install_constant_arrays(&self.constant_arrays);
        }
        if let Some(calls) = &self.calls {
            ctx.install_calls(Arc::clone(calls));
        }
    }

    /// Builds this core's set of the unit's constant arrays now, where the core
    /// has none ([`nvs_runtime::ConstantArrays::on_this_core`]). A server core
    /// calls it when it takes the unit, so no request of it builds the set.
    /// The core's table keeps the set while the unit lives.
    pub fn take_on_this_core(&self) {
        if !self.constant_arrays.is_empty() {
            drop(nvs_runtime::ConstantArrays::on_this_core(
                &self.constant_arrays,
            ));
        }
    }
}

/// Cranelift's optimisation level, which [`host_isa`] takes for both backends.
///
/// It exists for one check: `rule:testing/probes-on-is-a-tested-configuration`
/// runs the conformance suite once per level, and a case whose output differs
/// between the two is a miscompile in whichever level is wrong. `speed` is what
/// every other run compiles at.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OptLevel {
    /// No optimisation passes.
    None,
    /// Cranelift's optimiser on, the default.
    #[default]
    Speed,
}

impl OptLevel {
    /// The level's name, as Cranelift's `opt_level` flag and `nvs test
    /// --opt-level` spell it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Speed => "speed",
        }
    }

    /// The level [`Self::name`] spells, or `None` for any other text.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        [Self::None, Self::Speed]
            .into_iter()
            .find(|level| level.name() == name)
    }
}

/// The level every unit this process compiles is compiled at, as
/// [`OptLevel::Speed`]'s `false` or [`OptLevel::None`]'s `true`. Set only
/// through [`set_opt_level`].
static UNOPTIMISED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Compiles every unit this process builds after the call at `level`, through
/// both backends.
///
/// It is process-wide because the check is a whole run, and a unit compiled at
/// the other level partway through would make that run evidence about neither,
/// so a caller sets it once, before its first compile. The artifact cache keys
/// on [`opt_level`], so a unit compiled at one level is never loaded at the other.
pub fn set_opt_level(level: OptLevel) {
    UNOPTIMISED.store(
        level == OptLevel::None,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Every processor feature and setting this host's code is generated for, one `name=value` each,
/// as `cranelift_native` finds them. The compiled code depends on this list, and no source shows
/// it, so the binary folds it into every cache key (`nvs_config::cache::set_cpu_flags`).
///
/// Empty on a host the code generator does not support, where nothing compiles either.
///
/// Cost: one feature detection and one list of about 20 short names, once per process.
#[must_use]
pub fn host_flags() -> String {
    let flags = settings::Flags::new(settings::builder());
    let Some(isa) = cranelift_native::builder()
        .ok()
        .and_then(|host| host.finish(flags).ok())
    else {
        return String::new();
    };
    isa.isa_flags()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The level [`set_opt_level`] set, or [`OptLevel::Speed`] when nothing did.
#[must_use]
pub fn opt_level() -> OptLevel {
    match UNOPTIMISED.load(std::sync::atomic::Ordering::Relaxed) {
        true => OptLevel::None,
        false => OptLevel::Speed,
    }
}

/// Lowers every unit this process builds after the call with a type test after
/// each typed read, which stops the process at a value that is not its
/// declared type (`nvs_ir::lower::check_types`, whose module doc lists the
/// reads).
///
/// It is the checked build of `rule:testing/probes-on-is-a-tested-configuration`
/// and is process-wide and one-way, like [`set_opt_level`], with the artifact
/// cache off, since an artifact's key does not cover it. It changes
/// no program that does not call it: the tests are emitted only after it.
pub fn compile_checked_types() {
    nvs_ir::lower::check_types();
}

/// Whether [`compile_checked_types`] has been called in this process.
#[must_use]
pub fn is_checking_types() -> bool {
    nvs_ir::lower::is_checking_types()
}

/// Compiles every function in `program` to native code.
///
/// # Errors
///
/// [`CodegenError::Unsupported`] for an IR shape this backend does not lower,
/// [`CodegenError::Cranelift`] if Cranelift rejects
/// what was generated — always a bug in this crate, never in the input — and
/// [`CodegenError::UnsupportedHost`] on a machine Cranelift has no backend
/// for.
pub fn compile(program: &Program) -> Result<Unit, CodegenError> {
    let mut unit = UnitBuilder::new(None)?;
    unit.compile_all(program)?;
    unit.finish()
}

/// Compiles every function in `program` into a relocatable object file, and
/// returns its bytes — `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`
/// 's cached payload.
///
/// **The same walk [`compile`] runs**, and that is the point rather than an
/// implementation detail: `emit.rs` is handed a different [`Module`] and
/// nothing else, so the two products cannot drift into two semantics. What
/// differs is only what a `Module` decides — the JIT resolves a call, a runtime
/// helper and a class descriptor to an address in its own process, while the
/// object leaves each of them an undefined symbol for whoever loads the file to
/// resolve.
///
/// The bytes are the host's own object format (COFF on Windows, ELF elsewhere),
/// for the host's ISA: an artifact is addressed by a key that already covers
/// the target, so a file that would not load here is a cache miss rather than
/// anything this function has to refuse.
///
/// # Errors
///
/// The same cases [`compile`] reports, plus a refusal from the object writer
/// itself, which is an engine bug. A program lowered under the debug switch is
/// [`CodegenError::Internal`], a caller's bug: its stop sites need a site
/// table in this process, and an artifact's key does not cover the switch, so
/// a debug unit is never cached
/// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
pub fn compile_object(program: &Program) -> Result<Vec<u8>, CodegenError> {
    if program.is_debug() {
        return Err(CodegenError::Internal(
            "a program lowered under the debug switch is never written to the artifact cache"
                .to_owned(),
        ));
    }
    if program.mutant_switch {
        return Err(CodegenError::Internal(
            "a mutation run's schema is never written to the artifact cache".to_owned(),
        ));
    }
    let mut unit = UnitBuilder::for_object()?;
    unit.compile_all(program)?;
    unit.finish_object()
}

/// Compiles every function in `program` and returns the generated machine
/// code as text, one section per function, *instead* of a callable [`Unit`].
///
/// This is what `nvs run --dump-asm` prints. It compiles through exactly the
/// same path [`compile`] does — same ISA flags, same emitted probes — with
/// Cranelift's disassembler switched on, so what it prints is the code that
/// would have run rather than a second, differently-configured rendering.
/// Nothing is executed.
///
/// # Errors
///
/// The same cases [`compile`] reports, for the same reasons.
pub fn disassemble(program: &Program) -> Result<String, CodegenError> {
    let mut unit = UnitBuilder::new(Some(String::new()))?;
    unit.compile_all(program)?;
    // `finish` still has to run: `finalize_definitions` is what resolves the
    // relocations, and a unit that cannot be linked is not a unit whose
    // disassembly should be reported as if it were fine.
    let disasm = unit.disasm.take().unwrap_or_default();
    unit.finish()?;
    Ok(disasm)
}

/// Compiles every function in `program` and returns the **Cranelift IR** this
/// crate emitted for it as text, one section per function, *instead* of a
/// callable [`Unit`].
///
/// [`disassemble`]'s sibling one level up, and the one a test asserting on the
/// *shape* of the emitted code wants: where a load sits is a fact about what
/// was emitted, while which instruction it became is a fact about the machine
/// that ran the test. Taken before the backend compiles the function, so what
/// it prints is what this crate wrote rather than what Cranelift made of it.
/// Nothing is executed.
///
/// # Errors
///
/// The same cases [`compile`] reports, for the same reasons.
pub fn clif(program: &Program) -> Result<String, CodegenError> {
    let mut unit = UnitBuilder::new(None)?;
    unit.clif = Some(String::new());
    unit.compile_all(program)?;
    let clif = unit.clif.take().unwrap_or_default();
    unit.finish()?;
    Ok(clif)
}

/// The hash of the machine code `program`'s function `name` compiles to, or
/// `None` when the program has no function by that name.
///
/// `rule:testing/mutation-testing`'s equivalence test. The function is
/// compiled alone into a throwaway object module, at [`opt_level`], with
/// every coverage probe's number counted from zero, so where the function
/// sits in the program does not change its bytes. The hash covers the
/// function's bytes, each relocation by its target's name, and the contents
/// of each data object the function defines. Two functions with the same
/// hash run the same code.
///
/// What it spends: one function's compile and the program's declarations,
/// dropped before it returns.
///
/// # Errors
///
/// The same cases [`compile`] reports, for the same reasons.
pub fn function_code_hash(program: &Program, name: &str) -> Result<Option<[u8; 32]>, CodegenError> {
    Ok(function_code_hashes(program, &[name])?.pop().flatten())
}

/// [`function_code_hash`] of each of `names`, in order, with the program's
/// declarations made once for all of them. Each function is hashed as if it
/// were compiled alone: its data objects are named from 0 and none is shared
/// with another function, and every target is hashed by its name. So a
/// function's hash does not depend on which functions were hashed before it.
///
/// What it spends: the program's declarations once, one function's compile
/// at a time, and the data objects of every named function until it returns.
/// A mutation run hashes every changed function of one lowering with one
/// call, so its cost grows with the program once per lowering and never once
/// per mutant.
///
/// # Errors
///
/// The same cases [`compile`] reports, for the same reasons.
pub fn function_code_hashes(
    program: &Program,
    names: &[&str],
) -> Result<Vec<Option<[u8; 32]>>, CodegenError> {
    let mut by_name: FxHashMap<&str, &nvs_ir::ir::Function> = FxHashMap::default();
    for function in &program.functions {
        by_name.entry(&*function.name).or_insert(function);
    }
    let mut unit = UnitBuilder::for_object()?;
    unit.declare_all(program)?;
    let mut hashes = Vec::with_capacity(names.len());
    for name in names {
        let Some(function) = by_name.get(name) else {
            hashes.push(None);
            continue;
        };
        unit.literals.restart();
        unit.hash = Some(blake3::Hasher::new());
        unit.literals.record = Some(Vec::new());
        unit.compile_function(function, None, &|_, _| false)?;
        let mut hasher = unit.hash.take().unwrap_or_default();
        for data in unit.literals.record.take().unwrap_or_default() {
            hasher.update(data.as_bytes());
        }
        hashes.push(Some(*hasher.finalize().as_bytes()));
    }
    Ok(hashes)
}

/// Each function of `program` by name, with the key of its machine code, in
/// the program's function order.
///
/// The key covers everything the function's code reads: its lowered body,
/// each declaration its emit read, the target and the optimisation level
/// (`UnitBuilder::function_key`). A caller that stores code under it folds in
/// the environment hash too. The functions are emitted into a throwaway object
/// module and never compiled.
///
/// What it spends: the program's declarations, one function's Cranelift IR at
/// a time, and one digest per data object the program defines, dropped before
/// it returns.
///
/// # Errors
///
/// The same cases [`compile`] reports, for the same reasons.
pub fn function_keys(program: &Program) -> Result<pieces::Keys, CodegenError> {
    let mut unit = UnitBuilder::for_object()?;
    unit.keys = Some(Vec::with_capacity(program.functions.len()));
    unit.literals.digests = Some(FxHashMap::default());
    unit.declare_all(program)?;
    let mut ctx = unit.module.module().make_context();
    for function in &program.functions {
        unit.emit_body(function, None, &mut ctx)?;
        unit.module.module().clear_context(&mut ctx);
    }
    Ok(unit.keys.take().unwrap_or_default())
}

/// Every function of `program` keyed as [`function_keys`] keys it, and each
/// one whose key `reuse` says the caller does not hold compiled into a
/// position-free [`pieces::Piece`], with every literal the program defines.
/// `reuse` is given the function's name with its key, so a caller that keeps
/// its code by name finds it without an index by key.
///
/// This is the compile the per-function artifact cache runs: a function it
/// already holds costs its emit and its key here, and no Cranelift compile.
/// A function whose [`pieces::Record`] in `prior` still holds, and whose key
/// the caller holds, costs neither. Code generation runs on [`pool`]'s
/// threads as [`compile`]'s does.
///
/// What it spends: the compiled functions' bytes and relocations and every
/// literal's contents, held by the returned [`pieces::Pieces`].
///
/// # Errors
///
/// The same cases [`compile_object`] reports, for the same reasons.
pub fn compile_pieces(
    program: &Program,
    reuse: &dyn Fn(&str, &[u8; 32]) -> bool,
    prior: &pieces::Records,
    layouts: &pieces::Layouts,
) -> Result<pieces::Pieces, CodegenError> {
    compile_pieces_placed(program, reuse, prior, layouts, false, None)
}

/// The last unit's class table, which [`compile_pieces_placed`] shares each unchanged class
/// of. A class is shared when the last table has its label at the same index, its
/// [`Descriptors::take_class_digests`] digest is the one in `digests`, `stale` does not name
/// its index, its wire contract names no inline shape, and every class it points at is shared
/// too. A shared descriptor is the last table's, at the same address, and nothing writes it.
///
/// `stale` names a class whose method rows reach a file this round lowered again. It is a
/// guess made before placement: the caller checks each shared class against the files it
/// placed anew ([`Descriptors::shared_classes`]) and compiles again with nothing shared where
/// one was. That check lists a class's files by `FileCode` address, not by file index, because
/// a `SourceId` may move between two compiles and an address may not. Declined: a fixpoint that
/// marks the class and places again, a second path through placement for a case no measured
/// edit has.
pub struct Sharing<'a> {
    /// The last unit's table, or `None` where there is none: then every class is built, and
    /// only the digests are taken for the next compile.
    pub table: Option<&'a nvs_runtime::ClassTable>,
    /// The last table's digest of each class, by index.
    pub digests: &'a [[u8; 32]],
    /// Whether the class at an index of the last table reaches code lowered again.
    pub stale: &'a dyn Fn(usize) -> bool,
}

impl std::fmt::Debug for Sharing<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sharing")
            .field("table", &self.table.map(nvs_runtime::ClassTable::len))
            .field("digests", &self.digests.len())
            .finish_non_exhaustive()
    }
}

/// Each class built anew, by its table index, with the index of every function its method
/// and hook rows name. [`Descriptors::into_unit_sharing`] gives it under [`Sharing`].
pub type ClassRows = Vec<(usize, Box<[usize]>)>;

/// [`compile_pieces`], with `through_table` for code placed per source file under
/// `[opcache] incremental`. Its code reaches every function, class descriptor, wire contract
/// and base number through the program version's call table ([`table_slot_symbol`]), so a
/// function's bytes and relocations do not depend on the version it runs in.
///
/// **What it spends:** two loads and an add more per call, per descriptor and per base number
/// on the request path, and a call that is indirect. That is development's cost alone: a
/// production server places one mapping and its calls stay direct.
///
/// # Errors
///
/// [`compile_pieces`]'s.
pub fn compile_pieces_placed(
    program: &Program,
    reuse: &dyn Fn(&str, &[u8; 32]) -> bool,
    prior: &pieces::Records,
    layouts: &pieces::Layouts,
    through_table: bool,
    share: Option<&Sharing<'_>>,
) -> Result<pieces::Pieces, CodegenError> {
    if program.is_debug() || program.mutant_switch {
        return Err(CodegenError::Internal(
            "a debug unit or a mutation run's schema is never written to the artifact cache"
                .to_owned(),
        ));
    }
    let mut unit = UnitBuilder::for_object()?;
    unit.keys = Some(Vec::with_capacity(program.functions.len()));
    unit.literals.digests = Some(FxHashMap::default());
    unit.literals.pieces = Some(Vec::new());
    unit.pieces = Some(Vec::new());
    unit.records = Some(pieces::Records::default());
    if let Some(share) = share {
        unit.classes = Classes::build_sharing(
            &program.classes,
            &program.shape_codecs,
            &program.enums,
            layouts,
            share,
        );
        unit.classes_ready = true;
    } else {
        unit.prior_layouts.clone_from(layouts);
    }
    unit.through_table = through_table;
    unit.compile_some(program, reuse, prior)?;
    let literals = unit
        .literals
        .pieces
        .take()
        .unwrap_or_default()
        .into_iter()
        .map(|literal| (literal.digest, literal))
        .collect();
    // The table the declarations built is the unit's: a second build of the same IR would
    // allocate the same descriptors again.
    let classes = std::mem::take(&mut unit.classes);
    Ok(pieces::Pieces {
        keys: unit.keys.take().unwrap_or_default(),
        records: unit.records.take().unwrap_or_default(),
        emitted: unit.emitted,
        compiled: unit.pieces.take().unwrap_or_default(),
        literals,
        descriptors: Some(Descriptors::with(
            program,
            classes,
            Some(std::mem::take(&mut unit.names)),
        )),
    })
}

/// Every class descriptor a unit declares, built from the lowered IR and from
/// nothing else — `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`
/// 's answer to where a warm cache hit's descriptors come from.
///
/// A cached payload leaves every `nvs_class_desc_*` undefined and its loader
/// resolves one against the `ClassDesc` this process built
/// (`rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`) —
/// but a run that skipped codegen allocated none, and no payload carries one.
/// `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` closes that the
/// only way that needs neither a format change nor a serialized runtime type:
/// **what a warm hit skips is codegen, not the front end**, so the
/// `nvs_ir::Program` the front end has just lowered is walked for
/// its classes exactly as [`compile`] walks it, and what falls out are the same
/// descriptors, in the same order, that a cold compile of the same source would
/// have allocated. A hit already means "the same source and the same
/// toolchain" — the cache key covers both — so that is an identity rather than
/// a hope.
///
/// A method table is deliberately **not** built here. A
/// [`nvs_runtime::MethodRow`] holds a compiled function's address and there is
/// none until the payload has been placed, so the loader's order is build, place,
/// relocate, protect, then bind — this type is the first of those steps and
/// [`Self::bind`] is the last, the loader's counterpart to
/// [`UnitBuilder::bind_method_tables`].
///
/// **Costs** one `ClassDesc` per class the unit declares, one symbol name per
/// class, and one symbol name plus a shape per function it declares, for as
/// long as the caller holds this — the same allocation the JIT path already
/// makes at the same scale, and freed with the table.
#[derive(Debug)]
pub struct Descriptors {
    /// Held for the descriptors themselves, exactly as [`Unit`] holds this same
    /// table: an address handed out by [`Self::resolve`] is written into machine
    /// code that will dereference it, so the table has to outlive every frame
    /// that code can enter. [`Self::bind`] is what writes into it, and the
    /// wiring that turns placed pages into a [`Unit`] is what reads it next.
    classes: Classes,
    /// Every function the program declares, by its Novis label, to its index in
    /// `nvs_ir::Program::functions`. The code generator's own map where it ran
    /// (`UnitBuilder::names`), so the names are the program's and none is copied.
    /// **Memory:** one entry per function, for one compile and the unit's life.
    functions: FxHashMap<Arc<str>, usize>,
    /// The shape a [`nvs_runtime::MethodRow`] carries, by function index, for each
    /// function a method row of a class built anew names. [`Self::bind`] reads it. A shared
    /// class writes no row, so a body edit builds a shape for its own classes' methods alone.
    shapes: FxHashMap<usize, MethodShape>,
    /// Each function's declared arity, by index, for [`Unit::call_static`].
    /// **Memory:** 4 bytes per function, for the unit's life.
    arities: Box<[u32]>,
    /// The program's static-property initializers, in the slot order
    /// `nvs_ir::ir::Program::statics` carries and the payload's code baked in —
    /// [`Unit::statics`]'s own contents, read off the IR here for the reason
    /// every other field is: the loading process lowered the same source.
    statics: std::sync::Arc<[Option<nvs_runtime::FieldDefault>]>,
    /// [`Unit::constant_arrays`], numbered off the IR for the reason `statics` is.
    constant_arrays: std::sync::Arc<[nvs_runtime::FieldDefault]>,
    /// [`extension_classes`] of the program, read off the IR for the reason `statics` is.
    extension_classes: Box<[String]>,
    /// [`Program::copies`], read off the IR for the reason `statics` is.
    copies: Box<[nvs_ir::copies::KeptCopy]>,
    /// [`class_desc_symbol`]'s name for each descriptor, to the address a
    /// relocation against it resolves to. Built once here rather than searched
    /// per relocation: a loader asks this for every undefined symbol in the
    /// payload, which is once per class *per referring section*.
    ///
    /// [`core_desc_symbols`]'s rows sit in here beside the unit's own, because
    /// a payload that folded an html template left that name undefined too and
    /// a loader resolves every undefined symbol out of one table.
    ///
    /// A function's base numbers are not in it: [`Self::resolve`] reads a base symbol's
    /// function from [`Self::functions`] and its number from [`Self::bases`], so a compile
    /// makes no name for the five bases of every function.
    by_symbol: FxHashMap<String, *const u8>,
    /// Each function's base numbers, in program order ([`Base::all`]), or none for a program
    /// too large to number. **Memory:** 20 bytes per function, for one compile.
    bases: Vec<Base>,
}

/// What the next compile compares to name the call-table symbols whose value moved
/// ([`Descriptors::moved_symbols`]): each function's name and base numbers, by index, and each
/// wire contract's key. **Memory:** one name handle and 20 bytes per function and one key per
/// wire contract, per kept program.
#[derive(Debug, Default)]
pub struct KeptSymbols {
    bases: Vec<(Arc<str>, Base)>,
    shapes: Vec<String>,
}

impl Descriptors {
    /// Builds every descriptor `program` declares, parents first.
    #[must_use]
    pub fn of(program: &Program) -> Self {
        Self::with(
            program,
            Classes::build(
                &program.classes,
                &program.shape_codecs,
                &program.enums,
                &pieces::Layouts::default(),
            ),
            None,
        )
    }

    /// How many class layouts this table built. A class whose layout the compile was handed
    /// under the same digest shares it and is not counted.
    #[must_use]
    pub fn built(&self) -> usize {
        self.classes.built
    }

    /// Each class's layout, with the digest of the IR class it was built from, to hand to the
    /// next compile. Nothing reads them after this, so they move out and nothing is copied.
    pub fn take_layouts(&mut self) -> pieces::Layouts {
        std::mem::take(&mut self.classes.layouts)
    }

    /// Each class's digest by table index, for the next compile's [`Sharing::digests`]. Empty
    /// where the table was built with no [`Sharing`].
    pub fn take_class_digests(&mut self) -> Vec<[u8; 32]> {
        std::mem::take(&mut self.classes.digests)
    }

    /// The table index of every class shared with the last table, in index order.
    #[must_use]
    pub fn shared_classes(&self) -> &[usize] {
        &self.classes.shared
    }

    /// The names of every class descriptor, wire contract and base number whose value may
    /// differ from the last unit's, which `prior` describes, so a call table kept from that
    /// unit is written again only at those names. Each other name this unit has is a shared
    /// descriptor, a `Core` descriptor or a base number that did not move, and keeps its value.
    /// A name the last unit had and this one does not is named too.
    ///
    /// `None` where every value may have moved: a table built with no [`Sharing`], or no
    /// `prior`.
    ///
    /// **Cost:** one compare per function, and one name per class built anew, per wire
    /// contract and per base number that moved.
    #[must_use]
    pub fn moved_symbols(
        &self,
        program: &Program,
        prior: Option<&KeptSymbols>,
    ) -> Option<Vec<String>> {
        let prior = prior.filter(|_| self.classes.sharing)?;
        let mut moved: Vec<String> = self
            .classes
            .moved
            .iter()
            .map(|label| class_desc_symbol(label))
            .collect();
        moved.extend(
            self.classes
                .shape_codecs
                .keys()
                .chain(&prior.shapes)
                .map(|key| shape_codec_symbol(key)),
        );
        let now = program
            .functions
            .iter()
            .map(|function| &function.name)
            .zip(&self.bases);
        let count = self.bases.len().max(prior.bases.len());
        let mut now = now.map(Some).chain(std::iter::repeat(None));
        for at in 0..count {
            let here = now.next().flatten();
            let last = prior.bases.get(at).map(|(name, base)| (name, base));
            if let (Some(here), Some(last)) = (here, last)
                && **here.0 == **last.0
                && here.1 == last.1
            {
                continue;
            }
            for name in here
                .map(|here| here.0)
                .into_iter()
                .chain(last.map(|last| last.0))
            {
                moved.extend(emit::BaseKind::ALL.map(|kind| emit::base_symbol(kind, name)));
            }
        }
        Some(moved)
    }

    /// What the next compile's [`Self::moved_symbols`] compares against: this unit's base
    /// numbers and wire contracts. **Cost:** one name handle per function.
    #[must_use]
    pub fn kept_symbols(&self, program: &Program) -> KeptSymbols {
        KeptSymbols {
            bases: program
                .functions
                .iter()
                .map(|function| Arc::clone(&function.name))
                .zip(self.bases.iter().copied())
                .collect(),
            shapes: self.classes.shape_codecs.keys().cloned().collect(),
        }
    }

    /// The table of `program` around `classes`, which [`Classes::build`] built from the same
    /// program, and `names`, each function's index by its name, where the caller has it.
    fn with(
        program: &Program,
        classes: Classes,
        names: Option<FxHashMap<Arc<str>, usize>>,
    ) -> Self {
        let bases = Base::all(program).unwrap_or_default();
        let by_symbol = classes
            .descriptors()
            .map(|(label, desc)| (class_desc_symbol(label), desc.cast::<u8>()))
            // The unit's wire contracts are relocated against exactly as its
            // descriptors are, so a loader resolves both out of one table.
            .chain(
                classes
                    .shape_codecs()
                    .map(|(key, codec)| (shape_codec_symbol(key), codec.cast::<u8>())),
            )
            .chain(core_desc_symbols())
            .collect();
        let functions = names.unwrap_or_else(|| {
            program
                .functions
                .iter()
                .enumerate()
                .map(|(index, function)| (Arc::clone(&function.name), index))
                .collect()
        });
        let arities = program
            .functions
            .iter()
            .map(|function| {
                u32::try_from(function.params.len().saturating_sub(1)).unwrap_or(u32::MAX)
            })
            .collect();
        let mut shapes = FxHashMap::default();
        let mut label = String::new();
        for entry in classes.by_label.values().filter(|entry| !entry.shared) {
            for (method, declaring, ..) in &entry.methods {
                label.clear();
                label.push_str(declaring);
                label.push_str("::");
                label.push_str(method);
                if let Some(&index) = functions.get(label.as_str()) {
                    shapes
                        .entry(index)
                        .or_insert_with(|| MethodShape::of_function(&program.functions[index]));
                }
            }
        }
        let statics = program
            .statics
            .iter()
            .map(|prop| {
                prop.default_value
                    .as_ref()
                    .and_then(|default| classes.link_default(default))
            })
            .collect();
        let constant_arrays = Arc::clone(
            constants::ConstantSlots::of(program, |recipe| classes.link_constant(recipe)).recipes(),
        );
        Self {
            classes,
            by_symbol,
            functions,
            shapes,
            arities,
            statics,
            constant_arrays,
            extension_classes: extension_classes(program),
            copies: program.copies.clone().into_boxed_slice(),
            bases,
        }
    }

    /// The address `symbol` names, or [`None`] if it is neither a descriptor of
    /// a class this unit declares nor one of the `Core` descriptors
    /// [`core_desc_symbols`] publishes — which `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable` makes a cache miss on the
    /// footing of a wrong `env_hash`, never an error.
    ///
    /// The spelling is asked of [`class_desc_symbol`] rather than matched here,
    /// so the emitting end and the resolving end of a relocation cannot drift
    /// apart.
    #[must_use]
    pub fn resolve(&self, symbol: &str) -> Option<*const u8> {
        self.by_symbol
            .get(symbol)
            .copied()
            .or_else(|| self.base_number(symbol))
    }

    /// The number a function's base symbol ([`emit::base_symbol`]) names, which its code
    /// relocates against as a number and never dereferences. `None` for any other symbol, a
    /// function this unit does not have, and every function of a program too large to number,
    /// whose relocations against its bases then stay unresolved, which is a miss.
    ///
    /// **Cost:** one name decoded and one map lookup per symbol asked.
    fn base_number(&self, symbol: &str) -> Option<*const u8> {
        let (kind, mangled) = emit::BaseKind::ALL
            .into_iter()
            .find_map(|kind| Some((kind, symbol.strip_prefix(kind.prefix())?)))?;
        let name = unmangled(mangled)?;
        let index = self.functions.get(name.as_str())?;
        let number = usize::try_from(self.bases.get(*index)?.get(kind)).ok()?;
        Some(std::ptr::without_provenance(number))
    }

    /// The loader's last step: hands every descriptor built here the addresses the
    /// *loader* placed this unit's methods at, so a `CallVirtual` reaching one
    /// of these classes dispatches to the payload's own code.
    ///
    /// `code` is the placed payload, read by symbol name — the loader's
    /// counterpart to the `Module::get_finalized_function` that fills the same
    /// rows on the JIT path ([`UnitBuilder::bind_method_tables`]). The name it
    /// is asked for is derived here rather than by the loader, because
    /// [`function_symbol`]'s index is the position in the `nvs_ir::Program`
    /// this table was built from and only this end holds it.
    ///
    /// Runs **after** the pages are executable, and that is not a race: a row
    /// is written into a descriptor this process owns, never back into the
    /// mapping, which is why binding can follow `mprotect` rather than needing
    /// a writable page. A `(method, declaring class)` pair the payload does not
    /// define is skipped rather than being an error, on exactly the terms
    /// [`UnitBuilder::bind_method_tables`] skips one — the front end has already
    /// reported whatever left it behind, and `nvs_class_method`'s fallback keeps
    /// the call correct regardless.
    pub fn bind(&mut self, code: &dyn Placed) {
        let functions = &self.functions;
        let shapes = &self.shapes;
        let ids = &self.classes.ids;
        // Under sharing, each class built anew records the functions its rows name.
        let record = self.classes.sharing;
        let mut rows = Vec::new();
        // One buffer for every row's `{declaring}::{method}`, so a row spells its label with
        // no allocation of its own.
        let mut label = String::new();
        for entry in self.classes.by_label.values() {
            // A shared descriptor has its rows from the last table, and nothing writes it.
            if entry.shared {
                continue;
            }
            let mut reached = Vec::new();
            let methods = entry
                .methods
                .iter()
                .filter_map(
                    |(method, declaring, public, protected, params, param_types)| {
                        label.clear();
                        label.push_str(declaring);
                        label.push_str("::");
                        label.push_str(method);
                        let index = functions.get(label.as_str())?;
                        let shape = shapes.get(index)?;
                        if record {
                            reached.push(*index);
                        }
                        Some(nvs_runtime::MethodRow {
                            name: Arc::clone(method),
                            code: code.address_of(*index, &label)?,
                            arity: shape.arity,
                            param_tags: shape.param_tags,
                            // The spellings beside the shape, from the one layer
                            // that saw the declaration — `nvs_types::layout` owns
                            // what an empty list means.
                            param_names: Arc::clone(params),
                            param_types: Arc::clone(param_types),
                            public: *public,
                            protected: *protected,
                            // Every row here is a compiled Novis function, for the
                            // reason its JIT counterpart gives.
                            native: false,
                            param_classes: shape.param_classes.clone(),
                            param_checks: shape.param_checks.clone(),
                            is_static: shape.is_static,
                            by_reference: shape.by_reference,
                            declaring: ids.get(&**declaring).copied(),
                        })
                    },
                )
                .collect();
            #[expect(
                unsafe_code,
                reason = "`code` promises that each address is the function its label names, \
                          compiled from this table's program, and `into_unit_sharing` gives \
                          the same `code` to the table to keep"
            )]
            // SAFETY: as the reason says ([`Placed`]'s `# Safety`). The shape beside an
            // address is of the function at the same index of that program.
            unsafe {
                self.classes.table.set_methods(entry.id, methods);
            }
            // The accessors, joined the same way and skipped on the same
            // terms. No `{declaring}::{method}` is assembled here: a hook's
            // label *is* its symbol's name, spelled once by
            // `nvs_types::signatures::hook_label`.
            let hooks = entry
                .hooks
                .iter()
                .filter_map(|(property, label, set)| {
                    let index = functions.get(label.as_str())?;
                    if record {
                        reached.push(*index);
                    }
                    Some(nvs_runtime::HookRow {
                        property: property.clone(),
                        set: *set,
                        code: code.address_of(*index, label)?,
                    })
                })
                .collect();
            #[expect(
                unsafe_code,
                reason = "`code` promises that each address is the hook its label names, \
                          compiled from this table's program, and `into_unit_sharing` gives \
                          the same `code` to the table to keep"
            )]
            // SAFETY: as the reason says ([`Placed`]'s `# Safety`).
            unsafe {
                self.classes.table.set_hooks(entry.id, hooks);
            }
            if record {
                reached.sort_unstable();
                reached.dedup();
                rows.push((entry.id.index(), reached.into_boxed_slice()));
            }
        }
        rows.sort_unstable_by_key(|(at, _)| *at);
        self.classes.rows = rows;
    }

    /// The end of `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`: these descriptors and `code`'s placed pages,
    /// assembled into the same [`Unit`] a cold compile of the same program
    /// would have produced.
    ///
    /// Every field a [`Unit`] carries is either something this table already
    /// holds or something [`Self::of`]'s walk over the IR already read — an
    /// address per function, from `code`; a shape per function, the class table
    /// and the static-property defaults, from here. Nothing is asked of the
    /// caller twice, which is what stops a unit being assembled against a
    /// *different* program than its descriptors were built from. So both paths
    /// hand their caller one type with one set of guarantees, and nothing above
    /// this line has to know which one ran.
    ///
    /// [`Self::bind`] runs first, here rather than at the caller: a unit whose
    /// method tables were left empty answers a `CallVirtual` through its
    /// fallback, which is a wrong answer rather than a failure, and no caller
    /// should be able to reach it by forgetting a call.
    #[must_use]
    pub fn into_unit(self, code: Box<dyn Placed>) -> Unit {
        self.into_unit_sharing(code, &[]).0
    }

    /// [`Self::into_unit`], sharing each class's description from `prior`, the last unit's
    /// [`Unit::class_descriptions`], where the class is unchanged
    /// ([`nvs_stdlib::build_descriptions_sharing`]). Under [`Sharing`] it also gives each
    /// class built anew with the functions its rows name ([`ClassRows`]), and nothing
    /// otherwise.
    #[must_use]
    pub fn into_unit_sharing(
        mut self,
        code: Box<dyn Placed>,
        prior: &[Arc<nvs_runtime::descriptions::ClassDescription>],
    ) -> (Unit, ClassRows) {
        self.bind(code.as_ref());
        let rows = std::mem::take(&mut self.classes.rows);
        let calls = code.calls();
        let code: Arc<dyn Placed> = Arc::from(code);
        // The unit asks the code for each address it is asked for, so the name map moves in
        // and no map of addresses is built.
        let functions = Functions::Placed {
            names: std::mem::take(&mut self.functions),
            arities: std::mem::take(&mut self.arities),
            code: Arc::clone(&code),
        };
        self.classes.table.keep_code(Arc::new(code));
        nvs_stdlib::build_descriptions_sharing(&mut self.classes.table, prior);
        let unit = Unit {
            classes: std::sync::Arc::new(self.classes.table),
            functions,
            statics: self.statics,
            constant_arrays: self.constant_arrays,
            calls,
            // A cached artifact is never a debug unit: a debug session compiles
            // in process.
            debug_slots: FxHashMap::default(),
            debug_sites: None,
            debug_functions: Vec::new(),
            mutant_switch: None,
            extension_classes: self.extension_classes,
            copies: self.copies,
        };
        (unit, rows)
    }
}

/// The compilation unit under construction: whichever [`Module`] will finalize
/// it, plus the tables every emitted function shares.
///
/// `M` is a [`JITModule`] inside its [`JitPages`] for [`compile`] and an
/// [`ObjectModule`] for [`compile_object`] ([`Backend`]), and the whole of the difference between the two products
/// is in that one parameter — [`Self::compile_all`], [`Self::compile_function`]
/// and all of `emit.rs` are the same code either way, which is the standing
/// decision that an object backend is a second `Module` and never a second
/// lowering. What each backend *finishes* with is its own: only
/// `UnitBuilder<JitPages>` has a `finish`, because only a JIT has an address
/// to hand back.
struct UnitBuilder<M> {
    module: M,
    ctx: codegen::Context,
    fn_ctx: FunctionBuilderContext,
    /// Cleared contexts a parallel [`Self::compile_all`] reuses, at most two
    /// per code-generation thread ([`pool`]).
    spare: Vec<codegen::Context>,
    /// The ISA the module compiles for, shared with the code-generation
    /// threads, which compile without touching the module.
    isa: codegen::isa::OwnedTargetIsa,
    sigs: Signatures,
    /// Every function this unit defines, by its Novis name — the table
    /// `nvs_ir::ir::InstKind::Call`'s `"Class::method"` target is resolved
    /// through. Filled in a declaration pass over the whole program before
    /// any body is emitted, so a call may name a function defined later in
    /// the unit (or itself). Under [`Self::through_table`] a call needs no id,
    /// and a function is added here when its body is emitted.
    functions: FxHashMap<String, cranelift_module::FuncId>,
    /// Every function the program has, by its Novis name, to its index in
    /// `nvs_ir::Program::functions`. [`Self::functions`] holds only the declared ones, and
    /// under [`Self::through_table`] a function is declared when its body is emitted, so
    /// this is what says whether a call's target exists.
    ///
    /// **What it spends:** one entry per function per compile, whose key shares the
    /// program's name.
    names: FxHashMap<Arc<str>, usize>,
    /// Every function's *declared shape*, by the same Novis name — its arity
    /// and its parameter-tag word, read off `nvs_ir::ir::Function::params` in
    /// the same declaration pass that fills [`UnitBuilder::functions`].
    ///
    /// Recorded for every function and read for the methods alone: a
    /// `nvs_runtime::MethodRow` carries the shape a caller holding only tagged
    /// values needs, and this is the one place that fact is still in hand —
    /// [`UnitBuilder::bind_method_tables`] runs after finalization, where a function is
    /// an address and nothing else.
    shapes: FxHashMap<String, MethodShape>,
    /// Each function's debug slot table, for every function that has one —
    /// moved into [`Unit::debug_slots`].
    debug_slots: FxHashMap<String, Vec<nvs_ir::ir::DebugSlot>>,
    /// Under the debug switch, the unit's stop-site table — moved into
    /// [`Unit::debug_sites`].
    debug_sites: Option<Arc<nvs_runtime::SiteTable>>,
    /// Under the debug switch, every function's name by index — moved into
    /// [`Unit::debug_functions`].
    debug_functions: Vec<String>,
    /// For a mutation run's schema, the active-mutant word — moved into
    /// [`Unit::mutant_switch`].
    mutant_switch: Option<Arc<std::sync::atomic::AtomicU32>>,
    /// Every class the unit declares — the descriptors compiled code points
    /// at, and the field-slot index every `FieldGet`/`FieldSet` resolves
    /// through.
    classes: Classes,
    /// Every `static` property the unit declares, mapped from the
    /// `(declaring class, name)` pair `nvs_ir::ir::InstKind::StaticGet` names
    /// to its slot number — the static-storage counterpart of
    /// [`ClassEntry::slots`], and resolved exactly the same way: once, before
    /// any body is emitted, so the machine sees a constant index.
    statics: emit::Statics,
    /// The same table's initializers, in slot order — see [`Unit::statics`].
    static_defaults: Vec<Option<nvs_runtime::FieldDefault>>,
    /// Every constant array the program reads, by slot — see [`crate::constants`].
    constants: constants::ConstantSlots,
    /// Every class descriptor's address, under the symbol name compiled code
    /// relocates against — [`class_desc_symbol`]'s spelling, and the third
    /// symbol table [`UnitBuilder::new`] gives the module.
    ///
    /// Shared with the Rust closure that reads it, because the two happen at
    /// opposite ends of a compile: `JITBuilder::symbol` takes an address
    /// *now* and the descriptors do not exist until [`UnitBuilder::compile_all`]
    /// builds them, while a `symbol_lookup_fn` is not called until
    /// `finalize_definitions` relocates. The `Mutex` is what makes that
    /// Rust closure `Send`, which `cranelift-jit` requires; it is uncontended.
    ///
    /// `None` for an object unit, which resolves no symbol: its relocations stay records,
    /// so it makes no name for them.
    desc_symbols: Option<Arc<Mutex<FxHashMap<String, usize>>>>,
    /// See [`emit::Literals`].
    literals: emit::Literals,
    /// [`extension_classes`] of the program [`Self::compile_all`] compiles.
    extension_classes: Box<[String]>,
    /// [`Program::copies`] of the program [`Self::compile_all`] compiles.
    copies: Box<[nvs_ir::copies::KeptCopy]>,
    entries: Vec<(String, cranelift_module::FuncId)>,
    /// Set only by [`disassemble`]: the accumulated text of every function's
    /// generated code. `None` is the ordinary compile, which asks Cranelift
    /// for no disassembly at all and so pays nothing for this field.
    disasm: Option<String>,
    /// Set only by [`clif`]: the accumulated Cranelift IR of every function, as
    /// this crate emitted it. `None` is the ordinary compile, which renders
    /// nothing and so pays nothing for this field.
    clif: Option<String>,
    /// Set only by [`function_code_hash`]: the hash of each compiled
    /// function's bytes and relocations. `None` is the ordinary compile.
    hash: Option<blake3::Hasher>,
    /// Set only when the unit keys its functions ([`function_keys`]): each
    /// emitted function's name and key, in the order they were emitted.
    /// `None` is the ordinary compile, which renders nothing for a key.
    keys: Option<pieces::Keys>,
    /// Filled with [`Self::keys`]: each function this unit defines, by id, to
    /// its Novis name. A key names a callee by it, because the callee's symbol
    /// carries its place in the program.
    key_names: FxHashMap<cranelift_module::FuncId, String>,
    /// Set only by [`compile_pieces`]: each compiled function's piece, in the
    /// program's order. `None` is the ordinary compile.
    pieces: Option<Vec<pieces::Piece>>,
    /// Set only by [`compile_pieces`]: each keyed function's [`pieces::Record`],
    /// by its Novis name. `None` is the ordinary compile, which records no read.
    records: Option<pieces::Records>,
    /// How many functions this unit emitted.
    emitted: usize,
    /// Set only by [`compile_pieces`]: each class's layout from the last compile, which
    /// [`Classes::build`] shares where the class did not move. Empty is the ordinary compile.
    prior_layouts: pieces::Layouts,
    /// Set only by [`compile_pieces_placed`]: the code reaches every function, descriptor and
    /// base number through the program version's call table. `false` is the ordinary compile.
    through_table: bool,
    /// Set only by [`compile_pieces_placed`] under [`Sharing`]: [`Self::classes`] is built,
    /// and [`Self::declare_all`] does not build it again.
    classes_ready: bool,
}

/// Every class the compiled unit declares, in the two forms emitted code
/// needs: the `ClassDesc` address `nvs_object_new`/`nvs_object_is_class`
/// take, and the field-slot index a `FieldGet`/`FieldSet` turns into an
/// offset through [`nvs_runtime::field_offset`].
///
/// # Why the descriptor address is a relocation rather than a constant
///
/// A JIT compiles at run time, so it *knows* the address of a runtime object
/// it has already built, and could bake that address in as an `iconst`. It
/// does not. The address reaches the code as a
/// relocation against the name [`class_desc_symbol`] mints, because `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`
/// 's payload is this same lowering walk emitted into an object file, and a
/// host address written into an object file is wrong the moment another
/// process reads it — the descriptors it names were allocated by the process
/// that compiled, not by the one that will run.
///
/// **Nothing on the hot path pays for it.** `is_pic` is off (see [`UnitBuilder::new`]), so
/// a symbol value lowers to the same absolute `movabs` an `iconst` would, with
/// an `Abs8` relocation attached; under [`JITModule`] that relocation resolves
/// through the Rust lookup closure [`UnitBuilder::new`] installs, to the very address this
/// table holds. The descriptor stays an opaque token — `nvs_runtime::ClassDesc`
/// needs no `#[repr(C)]` and no layout compiled code agrees on — and all the
/// relocation adds is a *record* of where the address came from.
///
/// The [`Unit`] that owns the table must outlive that code — see its own
/// `_classes` field.
#[derive(Debug, Default)]
struct Classes {
    table: nvs_runtime::ClassTable,
    by_label: FxHashMap<String, ClassEntry>,
    /// The same keys as `by_label`, holding the table id `ClassTable::define`
    /// needs for a parent. Separate because a descriptor address is what
    /// *compiled code* wants and an id is what the table wants.
    ids: FxHashMap<String, nvs_runtime::ClassId>,
    /// One `nvs_runtime::ShapeCodec` per `nvs_ir::ir::Program::shape_codecs`
    /// entry, under the key that entry carries — what
    /// `nvs_ir::ir::InstKind::ShapeCodecConst` names and
    /// [`shape_codec_symbol`] mints a relocation for. A shape's contract is a
    /// table of its own rather than a field of `by_label`'s entry because one
    /// shape class answers for every field *type*; `nvs-ir`'s module docs own
    /// that choice.
    shape_codecs: FxHashMap<String, *const nvs_runtime::ShapeCodec>,
    /// [`Self::conforming_to`]'s answer for every label any class is a
    /// subtype of, built once in [`Self::build`] by reading each class's
    /// `conforms` the other way round, so a `class<T>` conversion site is a
    /// lookup rather than a scan of every class.
    ///
    /// **Costs** one `String` per edge per class, the same as
    /// [`ClassEntry::conforms`], for the life of the compiled unit — never per
    /// request, and freed with the unit.
    conforming: FxHashMap<String, Vec<(String, *const nvs_runtime::ClassDesc)>>,
    /// Each class's layout as this table defined it, with the digest of its IR class.
    layouts: pieces::Layouts,
    /// How many layouts this table built, where [`Self::build`] was handed none under the
    /// class's digest.
    built: usize,
    /// The bytes [`layout_digest`] hashes, written again for each class. **Memory:** the
    /// longest class's bytes, for one compile.
    digest_text: Vec<u8>,
    /// Under [`Sharing`], each class's [`class_digest`] by table index, which the next
    /// compile compares. Empty otherwise. **Memory:** 32 bytes per class, per kept program.
    digests: Vec<[u8; 32]>,
    /// Whether [`Self::build_sharing`] built this table, so [`Descriptors::bind`] records
    /// [`Self::rows`].
    sharing: bool,
    /// The table index of every class shared with the last table.
    shared: Vec<usize>,
    /// Under [`Sharing`], the label of every class this table built anew, and of every class
    /// of the last table at an index whose class is not shared: each one whose descriptor
    /// address moved or is gone ([`Descriptors::moved_symbols`]).
    moved: Vec<String>,
    /// [`ClassRows`] of the classes built anew, filled by [`Descriptors::bind`].
    rows: ClassRows,
}

/// One compiled function's declared shape, as
/// `nvs_runtime::MethodRow` carries it: how many parameters it takes, which
/// runtime tag each one requires, the rest of each one's type, and whether the
/// function is `static` or takes an `inout` parameter.
///
/// The receiver is subtracted here and nowhere else. `nvs_ir::ir::Function`'s
/// parameter 0 is the implicit `$this` (that field's own doc comment), while a
/// row describes what a *call site* writes — so a caller compares its argument
/// count against this and fills the callee's slots from 1.
#[derive(Clone, Debug, Default)]
struct MethodShape {
    arity: u32,
    param_tags: u64,
    /// `nvs_ir::ir::ParamChecks::classes`, verbatim. Shared with every method row that
    /// names this function, so a row copies none of it.
    param_classes: Arc<[Option<Vec<String>>]>,
    /// `nvs_ir::ir::ParamChecks::checks`, in the runtime's terms, shared the same way.
    param_checks: Arc<[Option<nvs_runtime::SlotCheck>]>,
    /// Parameter 0 carries the called class rather than a receiver.
    is_static: bool,
    /// A declared parameter is a `Ty::Ref`, which an `inout` one is.
    by_reference: bool,
}

impl MethodShape {
    /// `params` as a row, with parameter 0 read as the receiver.
    ///
    /// A function with no parameters at all is a script frame or a synthesized
    /// factory rather than a method — it has no receiver to subtract, and no
    /// method table names it either, so a zero arity is the answer both ways.
    fn of(params: &[nvs_ir::Ty]) -> Self {
        let declared = params.split_first().map_or(&[][..], |(_, rest)| rest);
        Self {
            arity: u32::try_from(declared.len()).unwrap_or(u32::MAX),
            param_tags: nvs_ir::lower::pack_param_tags(declared.iter().copied()),
            param_classes: Arc::default(),
            param_checks: Arc::default(),
            is_static: matches!(params.first(), Some(nvs_ir::Ty::ClassDesc)),
            by_reference: declared.contains(&nvs_ir::Ty::Ref),
        }
    }

    /// [`Self::of`] over `function`'s parameters, with each parameter's
    /// classes and check from `nvs_ir::ir::Function::param_checks`.
    ///
    /// The lists are kept only when they are as long as the arity, which is
    /// the row's own terms: an empty list means nothing told the row.
    fn of_function(function: &nvs_ir::Function) -> Self {
        let mut shape = Self::of(&function.params);
        let checks = &function.param_checks;
        let arity = shape.arity as usize;
        if checks.classes.len() == arity && checks.checks.len() == arity && arity > 0 {
            shape.param_classes = runtime_classes(&checks.classes).into();
            shape.param_checks = checks
                .checks
                .iter()
                .map(|check| check.as_ref().map(runtime_slot_check))
                .collect();
        }
        shape
    }
}

/// One class's compiled-in identity and field-slot map.
#[derive(Debug)]
struct ClassEntry {
    /// Address baked into the code that allocates or tests an instance.
    desc: *const nvs_runtime::ClassDesc,
    /// Field name to slot index. Built from the *flattened* order
    /// `nvs_ir::ir::Class::fields` carries, so a slot looked up through the
    /// declaring class is valid for every subclass.
    slots: FxHashMap<String, usize>,
    /// This class's own id in `Classes::table`, and every method it answers as
    /// `(method name, declaring class label, is `public`, is `protected`,
    /// parameter names)` —
    /// kept until [`UnitBuilder::finish`], which is the first moment a compiled
    /// function has an address to put in the runtime descriptor's method table.
    /// See `nvs_runtime::ClassTable::set_methods`.
    id: nvs_runtime::ClassId,
    methods: Vec<nvs_ir::MethodEntry>,
    /// Every property hook it answers as `(property name, hook label, is the
    /// `set` accessor)`, kept for [`Self::methods`]' reason and spent at the
    /// same moment — see `nvs_runtime::ClassTable::set_hooks`. The label is
    /// already the one the hook's function is emitted under, so this half
    /// needs no `{declaring}::{method}` join.
    hooks: Vec<(String, String, bool)>,
    /// `nvs_ir::ir::Class::conforms` verbatim — this class's *transitive*
    /// supertype set, kept because [`Classes::conforming_to`] needs the
    /// hierarchy read the other way round and this crate may not deref a
    /// descriptor to ask (`#![deny(unsafe_code)]`).
    ///
    /// **Costs** one `String` per edge per class, for the life of the compiled
    /// unit — never per request, and freed with the unit.
    conforms: Vec<String>,
    /// The descriptor is the last table's ([`Sharing`]). Nothing writes it, and
    /// [`Self::methods`] and [`Self::hooks`] are left empty.
    shared: bool,
}

impl Classes {
    /// [`Self::build`] under `share`: each class the last table has unchanged is shared
    /// ([`Sharing`] says when), and every other class is built anew, in the same order.
    ///
    /// **Cost:** one [`class_digest`] per class, which writes the class's layout facts, rows
    /// and links through their `Hash` (6 ms for 2222 classes, release), and one list of the classes each unchanged class points at. A
    /// shared class builds no layout, no rows, no codec and no default.
    fn build_sharing(
        classes: &[nvs_ir::ir::Class],
        shapes: &[nvs_ir::ir::ShapeCodec],
        enums: &[nvs_ir::ir::Enum],
        prior: &pieces::Layouts,
        share: &Sharing<'_>,
    ) -> Self {
        let mut out = Self {
            sharing: true,
            ..Self::default()
        };
        let by_label: FxHashMap<&str, &nvs_ir::ir::Class> = classes
            .iter()
            .map(|class| (class.label.as_str(), class))
            .collect();
        let order = define_order(classes, &by_label);
        let digests: Vec<([u8; 32], [u8; 32])> = order
            .iter()
            .map(|class| class_digest(class, &mut out.digest_text))
            .collect();
        let mut clean: Vec<bool> = order
            .iter()
            .zip(&digests)
            .enumerate()
            .map(|(at, (class, (_, full)))| {
                share
                    .table
                    .and_then(|table| table.class_handle(at))
                    .is_some_and(|desc| desc.name() == class.label)
                    && share.digests.get(at) == Some(full)
                    && !class.codec.iter().any(|field| field.shape.is_some())
                    && !(share.stale)(at)
            })
            .collect();
        // A shared descriptor points at each class it names, so each of them is shared too.
        let at_of: FxHashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(at, class)| (class.label.as_str(), at))
            .collect();
        let reaches: Vec<Vec<usize>> = order
            .iter()
            .zip(&clean)
            .map(|(class, clean)| {
                let mut reached = Vec::new();
                if *clean {
                    class_links(class, &mut |label| {
                        if let Some(at) = at_of.get(label) {
                            reached.push(*at);
                        }
                    });
                }
                reached
            })
            .collect();
        let mut moved = true;
        while moved {
            moved = false;
            for at in 0..order.len() {
                if clean[at] && reaches[at].iter().any(|other| !clean[*other]) {
                    clean[at] = false;
                    moved = true;
                }
            }
        }
        for (at, class) in order.iter().enumerate() {
            let handle = clean[at]
                .then(|| share.table.and_then(|table| table.class_handle(at)))
                .flatten();
            if handle.is_none() {
                out.moved.push(class.label.clone());
                if let Some(last) = share.table.and_then(|table| table.class_at(at))
                    && last.name() != class.label
                {
                    out.moved.push(last.name().to_owned());
                }
            }
            out.define(class, &by_label, prior, Some((digests[at].0, handle)));
        }
        let past = share.table.map_or(0, nvs_runtime::ClassTable::len);
        for at in order.len()..past {
            if let Some(last) = share.table.and_then(|table| table.class_at(at)) {
                out.moved.push(last.name().to_owned());
            }
        }
        out.digests = digests.into_iter().map(|(_, full)| full).collect();
        out.finish_build(classes, shapes, enums);
        out
    }

    /// The table id of `label` where this table writes its descriptor: `None` for a class
    /// shared with the last table, and for a label this unit does not define.
    fn written_id(&self, label: &str) -> Option<nvs_runtime::ClassId> {
        self.by_label
            .get(label)
            .filter(|entry| !entry.shared)
            .map(|entry| entry.id)
    }
    /// Builds every descriptor, parents first.
    ///
    /// `nvs_ir::ir::Class::conforms` is already the *transitive* supertype
    /// set, so a class can be defined as soon as every label in it is —
    /// [`Self::define`] recurses to arrange exactly that. A `conforms` entry
    /// naming a class the unit does not declare is skipped rather than being
    /// an error: an `extends` the front end already diagnosed leaves one
    /// behind, and a second unexplained failure here would only bury the
    /// first.
    ///
    /// A class whose [`layout_digest`] `prior` holds shares the layout kept
    /// under it, and only the descriptor's pointers and rows are built.
    fn build(
        classes: &[nvs_ir::ir::Class],
        shapes: &[nvs_ir::ir::ShapeCodec],
        enums: &[nvs_ir::ir::Enum],
        prior: &pieces::Layouts,
    ) -> Self {
        let mut out = Self::default();
        let by_label: FxHashMap<&str, &nvs_ir::ir::Class> = classes
            .iter()
            .map(|class| (class.label.as_str(), class))
            .collect();
        for class in classes {
            out.define(class, &by_label, prior, None);
        }
        out.finish_build(classes, shapes, enums);
        out
    }

    /// Every step of [`Self::build`] after the descriptors are defined.
    fn finish_build(
        &mut self,
        classes: &[nvs_ir::ir::Class],
        shapes: &[nvs_ir::ir::ShapeCodec],
        enums: &[nvs_ir::ir::Enum],
    ) {
        let out = self;
        // `rule:core-classes/derive-property-list`'s nested field names a class
        // that may be defined after the one holding it — or be that same class,
        // since that rule makes recursion the data's problem rather than the
        // table's — so the codec
        // is joined only once every descriptor above exists, and the contracts
        // go ahead of that join: a codec field naming an inline shape resolves
        // to a table that has to exist before the join reads it, where one
        // naming a class resolves to a descriptor the pass above already wrote.
        // A written shape has no declaration to define it from, which is why it
        // is a pass of its own at all.
        out.define_shape_codecs(shapes);
        out.link_codecs(classes);
        // A class reference default names a class by label, and that class
        // may be defined after the one holding it, or be the same class. So
        // the defaults are joined once every descriptor exists, as the codecs
        // above are, and so are the constants and payloads that name a class.
        out.link_defaults(classes);
        out.link_reflected(classes);
        // Beside the descriptors rather than among them: `rule:enums/reflection`
        // is the one reader of this roster, and nothing it holds is relocated
        // against: an enum case at run time is its backing integer under an
        // enum tag that names no enum, so compiled code never names the shape.
        for shape in enums {
            out.table
                .define_enum(shape.label.clone(), shape.unsigned, shape.cases.clone());
        }
        out.index_conforming();
    }

    /// Fills [`Self::conforming`] from every class's `conforms`, each list
    /// sorted by label for [`Self::conforming_to`]'s reason.
    ///
    /// A class `construct` refuses because of its kind is left out: a class
    /// the compiler made, such as a generator's state class or an anonymous
    /// object's. So a run-time string converts to no class reference of one,
    /// and the conversion throws as it does for an unknown name
    /// (`rule:types/class-reference`). An `abstract` class and an interface
    /// stay, because a static call through such a reference is legal.
    /// **What it spends:** nothing at run time; the set is built here.
    fn index_conforming(&mut self) {
        let mut conforming: FxHashMap<String, Vec<(String, *const nvs_runtime::ClassDesc)>> =
            FxHashMap::default();
        for (label, entry) in &self.by_label {
            let refused_by_kind = self
                .ids
                .get(label)
                .and_then(|id| self.table.desc_by_id(*id))
                .and_then(|desc| desc.refusal(nvs_runtime::Door::Construct))
                .is_some_and(|refusal| matches!(refusal, nvs_runtime::Refusal::Kind(_)));
            if refused_by_kind {
                continue;
            }
            for base in std::iter::once(label).chain(&entry.conforms) {
                conforming
                    .entry(base.clone())
                    .or_default()
                    .push((label.clone(), entry.desc));
            }
        }
        for list in conforming.values_mut() {
            list.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            list.dedup_by(|a, b| a.0 == b.0);
        }
        self.conforming = conforming;
    }

    /// Fills in every class's `rule:core-classes/derive-attribute` codecs — the JSON one and the row one
    /// alike, each with its nested fields' descriptors resolved — the pass
    /// [`nvs_runtime::ClassTable::set_codec`]'s docs describe.
    ///
    /// A nested label this unit does not define leaves a null, which
    /// `nvs_stdlib::json` reports as the internal error it is: the checker
    /// refused an unreachable field type long before here
    /// (`nvs_types::derive`'s `resolve_field_types`), so a miss is this join
    /// disagreeing with itself rather than anything a program wrote.
    fn link_codecs(&mut self, classes: &[nvs_ir::ir::Class]) {
        for class in classes {
            let Some(id) = self.written_id(&class.label) else {
                continue;
            };
            if !class.codec.is_empty() {
                let nested = self.nested_descs(&class.codec);
                let shapes = self.nested_shapes(&class.codec);
                self.table
                    .set_codec(id, class.codec.clone(), class.ctor_arity, nested, shapes);
            }
            // The row half, on the same terms: a class carrying both
            // attributes has two field lists and fills both, and one carrying
            // only `#[Db\Derive]` reaches `set_db_codec` alone — which is why
            // that one writes the constructor arity too.
            if !class.db_codec.is_empty() {
                let nested = self.nested_descs(&class.db_codec);
                self.table
                    .set_db_codec(id, class.db_codec.clone(), class.ctor_arity, nested);
            }
        }
    }

    /// Fills in every class's property defaults, each class reference linked
    /// to its descriptor by [`Self::link_default`].
    fn link_defaults(&mut self, classes: &[nvs_ir::ir::Class]) {
        for class in classes {
            let Some(id) = self.written_id(&class.label) else {
                continue;
            };
            if class.defaults.is_empty() {
                continue;
            }
            let defaults = class
                .defaults
                .iter()
                .filter_map(|(slot, default)| Some((*slot, self.link_default(default)?)))
                .collect();
            self.table.set_defaults(id, defaults);
        }
    }

    /// `default` as the run time reads it: a recipe as it is, and a class
    /// reference as the address of the descriptor it names.
    ///
    /// A class this unit declares resolves to its own descriptor, and a `Core`
    /// class to the one `nvs_stdlib` publishes. `None` for a label naming
    /// neither, which the checker does not let through: it admits a class
    /// reference default only for a class it resolved.
    fn link_default(
        &self,
        default: &nvs_ir::ir::PropertyDefault,
    ) -> Option<nvs_runtime::FieldDefault> {
        match default {
            nvs_ir::ir::PropertyDefault::Value(value) => Some(value.clone()),
            nvs_ir::ir::PropertyDefault::Class(label) => {
                self.class_addr(label).map(nvs_runtime::FieldDefault::Class)
            }
        }
    }

    /// The descriptor `label` names: a class this unit declares, or a `Core`
    /// class `nvs_stdlib` publishes. `None` for a label naming neither, or for
    /// a class of this unit not defined yet.
    fn class_addr(&self, label: &str) -> Option<nvs_runtime::ClassAddr> {
        let desc = self.desc_or_core(label)?;
        #[expect(
            unsafe_code,
            reason = "the descriptor is this unit's own, which its table keeps as long as \
                      the unit's defaults and values, or a `Core` one, which lives for \
                      the process"
        )]
        Some(unsafe { nvs_runtime::ClassAddr::of(desc) })
    }

    /// [`Self::class_addr`]'s descriptor, as the pointer.
    fn desc_or_core(&self, label: &str) -> Option<*const nvs_runtime::ClassDesc> {
        self.desc(label).or_else(|| {
            nvs_stdlib::class_descriptors()
                .into_iter()
                .find_map(|(core, desc)| (core == label).then_some(desc))
        })
    }

    /// `recipe` with every class query row in it linked to its immortal row
    /// (`nvs_stdlib::found_row`), at every depth. A row whose class has no
    /// descriptor stays unlinked and reads as `null`; the checker lists only
    /// classes the unit declares, so none is.
    fn link_constant(&self, recipe: &nvs_runtime::FieldDefault) -> nvs_runtime::FieldDefault {
        use nvs_runtime::FieldDefault as D;
        match recipe {
            D::Array(entries) => D::Array(
                entries
                    .iter()
                    .map(|(key, entry)| (key.clone(), self.link_constant(entry)))
                    .collect(),
            ),
            D::Found(row) if row.built.is_none() => {
                let built = self.desc_or_core(&row.name).map(|desc| {
                    #[expect(
                        unsafe_code,
                        reason = "the descriptor is this unit's own or a `Core` class's, \
                                  so it outlives the row, which the unit's recipes own"
                    )]
                    // SAFETY: as the reason above says.
                    unsafe {
                        nvs_stdlib::found_row(desc, &row.name)
                    }
                });
                D::Found(nvs_runtime::FoundRow {
                    name: row.name.clone(),
                    built,
                })
            }
            other => other.clone(),
        }
    }

    /// Sets again the constants and attach sites of every class where one of
    /// them names a class, now that every descriptor exists, so each class
    /// reference and each anonymous object is linked to its descriptor.
    ///
    /// [`Self::tell_layout`] set them first, when a class defined later had no
    /// descriptor yet. A layout kept from an earlier unit also holds the
    /// earlier unit's addresses, so a class that names one is set again even
    /// when its layout was kept. **Cost:** one copy of such a class's layout
    /// per compile, and nothing for a class whose rows name no class.
    fn link_reflected(&mut self, classes: &[nvs_ir::ir::Class]) {
        for class in classes {
            let Some(id) = self.written_id(&class.label) else {
                continue;
            };
            if class
                .constants
                .iter()
                .any(|constant| constant.value.as_ref().is_some_and(names_class))
            {
                let constants = class
                    .constants
                    .iter()
                    .map(|constant| self.constant_desc(constant))
                    .collect();
                self.table.set_class_constants(id, constants);
            }
            if class.attributes.iter().any(|attribute| {
                attribute
                    .fields
                    .iter()
                    .any(|(_, value)| value.as_ref().is_some_and(names_class))
            }) {
                let attributes = class
                    .attributes
                    .iter()
                    .map(|attribute| self.attribute_desc(attribute))
                    .collect();
                self.table.set_class_attributes(id, attributes);
            }
        }
    }

    /// One `nvs_ir::ClassConstant` in the runtime's own currency. It runs once
    /// per declared constant per compiled unit, at the same point in
    /// `define_class` as the field rosters beside it.
    fn constant_desc(&self, constant: &nvs_ir::ClassConstant) -> nvs_runtime::ConstantDesc {
        nvs_runtime::ConstantDesc {
            name: constant.name.clone(),
            public: constant.public,
            protected: constant.protected,
            secret: constant.secret,
            value: self.constant_value(constant.value.as_ref()),
        }
    }

    /// One folded value in the runtime's own currency, or
    /// [`nvs_runtime::ConstantValue::Opaque`] for a value that did not fold.
    ///
    /// Shared by [`Self::constant_desc`] and [`Self::attribute_desc`]: a class
    /// constant and an attribute payload's field are folded by one folder in the
    /// checker (`nvs_types::defaults::fold_constant_value`), so a second match
    /// here would be a second answer waiting to differ from the first. The match
    /// has no wildcard arm, so a value the folder gains is a compile error here
    /// until the runtime has a variant for it.
    fn constant_value(&self, value: Option<&nvs_ir::ConstArg>) -> nvs_runtime::ConstantValue {
        use nvs_ir::ConstArg;
        use nvs_runtime::ConstantValue;

        let Some(value) = value else {
            return ConstantValue::Opaque;
        };
        // A value with no compile-time value inside it has none as a whole, so
        // `ConstantValue::materialize` never stops partway through a build.
        let entries = |entries: &[(String, ConstArg)]| {
            entries
                .iter()
                .map(|(key, value)| match self.constant_value(Some(value)) {
                    ConstantValue::Opaque => None,
                    value => Some((key.clone(), value)),
                })
                .collect::<Option<Vec<_>>>()
        };
        match value {
            ConstArg::Null => ConstantValue::Null,
            ConstArg::Bool(value) => ConstantValue::Bool(*value),
            ConstArg::Int(value) => ConstantValue::Int(*value),
            ConstArg::Uint(value) => ConstantValue::Uint(*value),
            ConstArg::EnumInt(value) => ConstantValue::EnumInt(*value),
            ConstArg::EnumUint(value) => ConstantValue::EnumUint(*value),
            ConstArg::Float(value) => ConstantValue::Float(*value),
            &ConstArg::Decimal {
                negative,
                mantissa,
                scale,
            } => nvs_runtime::Decimal::new(negative, mantissa, scale)
                .map_or(ConstantValue::Opaque, ConstantValue::Decimal),
            ConstArg::Str(text) => ConstantValue::Str(text.clone()),
            ConstArg::EmptyArray => ConstantValue::Array(Vec::new()),
            ConstArg::Array(items) => entries(items).map_or(ConstantValue::Opaque, ConstantValue::Array),
            // Linked to the class `nvs-ir` registered for these field names,
            // and set again by [`Self::link_reflected`] as a class reference is.
            ConstArg::Shape(fields) => {
                let mut names: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
                names.sort_unstable();
                match (self.class_addr(&nvs_ir::shape_class_label(&names)), entries(fields)) {
                    (Some(class), Some(fields)) => ConstantValue::Object(class, fields),
                    _ => ConstantValue::Opaque,
                }
            }
            // Before [`Self::link_reflected`] a class defined later has no
            // descriptor yet, and that pass sets the row again.
            ConstArg::ClassRef(class) => self
                .class_addr(class.as_str())
                .map_or(ConstantValue::Opaque, ConstantValue::Class),
            // A `Core` instance, such as a `Core` class's constant read in a
            // payload: it has no constant form, only the call that builds it.
            ConstArg::Built { .. }
            // Neither can appear in a payload or a constant. No program can
            // write the never-written marker or a `bytes` literal, and a bag
            // and a shape's fill list are a `Core` parameter's alone.
            | ConstArg::NeverWritten
            | ConstArg::Bytes(_)
            | ConstArg::Options(_)
            | ConstArg::RequiredShape(_) => ConstantValue::Opaque,
        }
    }

    /// One attached attribute, converted into the runtime's own currency.
    ///
    /// [`Self::constant_desc`]'s job one declaration out, sharing
    /// [`Self::constant_value`] with it field by field: a payload field and a
    /// class constant are the same folded value, and
    /// `nvs_runtime::AttributeDesc` owns why no visibility or `secret` bit rides
    /// beside them.
    fn attribute_desc(&self, attribute: &nvs_ir::ClassAttribute) -> nvs_runtime::AttributeDesc {
        nvs_runtime::AttributeDesc {
            member: attribute.member.clone(),
            parameter: attribute.parameter.clone(),
            name: attribute.name.clone(),
            fields: attribute
                .fields
                .iter()
                .map(|(name, value)| (name.clone(), self.constant_value(value.as_ref())))
                .collect(),
        }
    }

    /// Hands the class table every inline shape's wire contract, keyed the way
    /// the call site that wrote it names one — the shape half of
    /// [`Self::link_codecs`], run in the same second pass because a shape field
    /// naming a class resolves through [`Self::nested_descs`] exactly as a
    /// class's field does.
    ///
    /// **What it spends**, per `rule:programs/memory-priority`: one table per
    /// distinct shape written in the program, owned by the unit's class table
    /// for that unit's life — O(distinct types), never O(requests served).
    fn define_shape_codecs(&mut self, shapes: &[nvs_ir::ir::ShapeCodec]) {
        let by_key: FxHashMap<&str, &nvs_ir::ir::ShapeCodec> = shapes
            .iter()
            .map(|shape| (shape.key.as_str(), shape))
            .collect();
        for shape in shapes {
            self.define_shape_codec(shape, &by_key);
        }
    }

    /// One shape's table, with every shape its own fields reach defined first
    /// so the pointers handed to
    /// [`nvs_runtime::ClassTable::define_shape_codec`] are already resolved.
    ///
    /// The recursion terminates on the type: a shape's field types are written
    /// out in full where the shape is, so no contract reaches itself. An entry
    /// already defined is handed back rather than defined twice, which is what
    /// keeps `{ a: { n: int }, b: { n: int } }` one nested table and not two.
    fn define_shape_codec(
        &mut self,
        shape: &nvs_ir::ir::ShapeCodec,
        by_key: &FxHashMap<&str, &nvs_ir::ir::ShapeCodec>,
    ) -> *const nvs_runtime::ShapeCodec {
        if let Some(codec) = self.shape_codecs.get(&shape.key) {
            return *codec;
        }
        let mut nested_shapes: Vec<*const nvs_runtime::ShapeCodec> =
            Vec::with_capacity(shape.fields.len());
        for field in &shape.fields {
            let inner = field
                .shape
                .as_deref()
                .and_then(|key| by_key.get(key).copied());
            nested_shapes.push(match inner {
                Some(inner) => self.define_shape_codec(inner, by_key),
                None => std::ptr::null(),
            });
        }
        let nested = self.nested_descs(&shape.fields);
        let codec = self
            .table
            .define_shape_codec(shape.fields.clone(), nested, nested_shapes);
        self.shape_codecs.insert(shape.key.clone(), codec);
        codec
    }

    /// One contract per field of `codec`, null except where the field names an
    /// inline shape — [`Self::nested_descs`]' twin for the second pointer a
    /// `nvs_runtime::CodecTy::Shape` field decodes through, and answerable only
    /// because [`Self::define_shape_codecs`] has already run.
    fn nested_shapes(
        &self,
        codec: &[nvs_runtime::CodecField],
    ) -> Vec<*const nvs_runtime::ShapeCodec> {
        codec
            .iter()
            .map(|field| {
                field
                    .shape
                    .as_deref()
                    .and_then(|key| self.shape_codecs.get(key).copied())
                    .unwrap_or(std::ptr::null())
            })
            .collect()
    }

    /// Every wire contract this unit defines, as `(key, address)` — what
    /// [`UnitBuilder::compile_all`] publishes under [`shape_codec_symbol`]'s
    /// names so a relocation against one of them resolves, on
    /// [`Self::descriptors`]' terms exactly.
    fn shape_codecs(&self) -> impl Iterator<Item = (&str, *const nvs_runtime::ShapeCodec)> {
        self.shape_codecs
            .iter()
            .map(|(key, codec)| (key.as_str(), *codec))
    }

    /// One descriptor per field of `codec`, null except where the field names
    /// a class — the resolved half of [`nvs_runtime::CodecField::class`], and
    /// the reason [`Self::link_codecs`] is a second pass.
    fn nested_descs(
        &self,
        codec: &[nvs_runtime::CodecField],
    ) -> Vec<*const nvs_runtime::ClassDesc> {
        codec
            .iter()
            .map(|field| {
                field
                    .class
                    .as_deref()
                    .and_then(|label| self.ids.get(label).copied())
                    .map_or(std::ptr::null(), |nested| self.table.desc(nested))
            })
            .collect()
    }

    /// Defines `class` after each class it conforms to. `pre` is [`Self::build_sharing`]'s:
    /// the class's [`layout_digest`], and the last table's descriptor where it is shared.
    fn define(
        &mut self,
        class: &nvs_ir::ir::Class,
        source: &FxHashMap<&str, &nvs_ir::ir::Class>,
        prior: &pieces::Layouts,
        pre: Option<([u8; 32], Option<&Arc<nvs_runtime::ClassDesc>>)>,
    ) {
        if self.by_label.contains_key(&class.label) {
            return;
        }
        // Reserve the label before recursing: a cyclic `extends` has already
        // been diagnosed by `nvs_hir::hierarchy`, and this must terminate
        // rather than re-report it.
        let mut parents = Vec::with_capacity(class.conforms.len());
        for label in &class.conforms {
            let Some(parent) = source.get(label.as_str()) else {
                continue;
            };
            if !self.by_label.contains_key(label) {
                self.define(parent, source, prior, None);
            }
            if let Some(id) = self.ids.get(label) {
                parents.push(*id);
            }
        }
        let (digest, handle) = match pre {
            Some(pre) => pre,
            None => (layout_digest(class, &mut self.digest_text), None),
        };
        let shared = handle.is_some();
        if !shared {
            nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Described);
        }
        let id = match (handle, prior.get(&class.label)) {
            (Some(handle), _) => {
                self.shared.push(self.table.len());
                #[expect(
                    unsafe_code,
                    reason = "`build_sharing` gives a handle only at its index in the last \
                              table, for a class with no shape codec whose every named class \
                              is shared too, and the unit's `Placed` keeps the code its rows \
                              point into"
                )]
                // SAFETY: as the reason says. The code is not known yet here. `Placed`'s
                // `# Safety` has the promise for every class of `shared_classes`, and the
                // loader compares it after the placement, before a unit is made.
                unsafe {
                    self.table.share_class(handle)
                }
            }
            (None, Some((kept, layout))) if *kept == digest => {
                self.table.define_layout(Arc::clone(layout), &parents)
            }
            _ => {
                self.built += 1;
                nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Layouts);
                let id = self.table.define(&class.label, &class.fields, &parents);
                self.tell_layout(id, class);
                id
            }
        };
        self.layouts
            .insert(class.label.clone(), (digest, self.table.layout(id)));
        if !shared {
            self.set_flags(id, class);
        }
        let slots = class
            .fields
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), index))
            .collect();
        self.ids.insert(class.label.clone(), id);
        self.by_label.insert(
            class.label.clone(),
            ClassEntry {
                desc: self.table.desc(id),
                slots,
                id,
                methods: if shared {
                    Vec::new()
                } else {
                    class.methods.clone()
                },
                hooks: if shared {
                    Vec::new()
                } else {
                    class.hooks.clone()
                },
                conforms: class.conforms.clone(),
                shared,
            },
        );
    }

    /// Sets the flags of the new descriptor `id` that `class` carries.
    fn set_flags(&mut self, id: nvs_runtime::ClassId, class: &nvs_ir::ir::Class) {
        // `rule:types/callable-values`'s bit, carried down rather than
        // recomputed: `nvs_runtime::ClassDesc::is_callable` is what decides
        // whether a value may be called as a `callable` and whether
        // `rule:classes/graph-copy`'s walk refuses it, and the `invoke` in the
        // method table is a name a program is free to declare.
        if class.is_callable {
            self.table.set_callable(id);
        }
        // `new`'s own answer, carried down for a class named only at run time.
        if class.no_instances {
            self.table.set_no_instances(id);
        }
        // `rule:classes/revocable-objects`: `nvs_types::layout` gives a
        // revocable class, and each of its subclasses, the hidden slot first,
        // so that slot is the one sign the class is revocable.
        if class
            .fields
            .first()
            .is_some_and(|field| field == nvs_runtime::revoke::HIDDEN_SLOT_NAME)
        {
            self.table.set_revocable(id);
        }
        // `rule:routing/a-gate-answers-around-every-handler`'s `Responder`
        // bit, read off the supertype set the front end resolved. The edge
        // above skips the label, because a `Core` contract has no descriptor,
        // so this is the one place the fact reaches the runtime.
        if class
            .conforms
            .iter()
            .any(|label| label == nvs_stdlib::router::RESPONDER_NAME)
        {
            self.table.set_responder(id);
        }
    }

    /// Tells the new layout of `id` every per-slot fact, constant, attribute
    /// and parent `class` carries. A layout kept from the last compile already
    /// has them.
    fn tell_layout(&mut self, id: nvs_runtime::ClassId, class: &nvs_ir::ir::Class) {
        // `rule:types/erased-member-access`'s write check, at the one granularity the runtime can
        // hold: a representation with no single tag — `Ty::Tagged`, `Ty::Void`
        // — becomes `None`, which `nvs_runtime::nvs_object_slot_set` reads as
        // "unchecked". Every class with a layout carries one entry per slot,
        // because that rule's erased receiver reaches any class at all; the guard
        // below is for the synthesized ones that carry none (an anonymous
        // function's environment, a generator's state).
        if class.field_reprs.len() == class.fields.len() && !class.field_reprs.is_empty() {
            let tags = class
                .field_reprs
                .iter()
                .map(|ty| crate::ty::tag_of(*ty).ok())
                .collect();
            self.table.set_field_tags(id, tags);
        }
        // `rule:errors/record-transformations`'s redaction row, at the one granularity a dump can ask:
        // the bit rides down untouched, `nvs_types` having decided it where
        // the qualifier still exists. Guarded on the same length agreement,
        // for the same synthesized classes.
        if class.secret_fields.len() == class.fields.len() && !class.secret_fields.is_empty() {
            self.table
                .set_secret_fields(id, class.secret_fields.clone());
        }
        // `rule:security/secret-sinks-refuse`'s erased call, read off the
        // method's name at run time.
        if !class.secret_returns.is_empty() {
            self.table
                .set_secret_returns(id, class.secret_returns.clone());
        }
        // The same rule's redaction of a recorded call's arguments.
        if !class.secret_params.is_empty() {
            self.table
                .set_secret_params(id, class.secret_params.clone());
        }
        // `rule:security/reflection-enforces-visibility`'s visibility bit, at the one granularity a reflective
        // read can ask: the slot it is about to open. Guarded on the same length
        // agreement, for the same synthesized classes.
        if class.public_fields.len() == class.fields.len() && !class.public_fields.is_empty() {
            self.table
                .set_public_fields(id, class.public_fields.clone());
        }
        // The bit that tells a `protected` slot from a `private` one, on the
        // same terms and guarded the same way: both bits false is `private`,
        // so a class that reaches this table with the first list and not the
        // second reads as one with no `protected` property, which is what a
        // synthesized class is.
        if class.protected_fields.len() == class.fields.len() && !class.protected_fields.is_empty()
        {
            self.table
                .set_protected_fields(id, class.protected_fields.clone());
        }
        // The `readonly` bit, on the same terms and guarded the same way: a
        // class with no list reads as one with no `readonly` property, which is
        // what a synthesized class is. An erased write checks it where it lands.
        if class.readonly_fields.len() == class.fields.len()
            && class.readonly_fields.contains(&true)
        {
            self.table
                .set_readonly_fields(id, class.readonly_fields.clone());
        }
        // The `lateinit` bit, on the same terms. `Core\Reflect` is its reader.
        if class.lateinit_fields.len() == class.fields.len()
            && class.lateinit_fields.contains(&true)
        {
            self.table
                .set_lateinit_fields(id, class.lateinit_fields.clone());
        }
        // The declared type beside it, at the same granularity and guarded the
        // same way: `Core\Reflect\PropertyInfo` names the type a slot was
        // declared with, and `nvs_runtime::ClassDesc::field_tag` — the only
        // other type fact per slot — answers a whole family of declarations
        // with one tag.
        if class.field_types.len() == class.fields.len() && !class.field_types.is_empty() {
            self.table.set_field_types(id, class.field_types.clone());
        }
        // The classes an object written into each slot must be one of, guarded
        // the same way: `nvs_runtime::write_erased_property` checks an erased
        // write against them, which the slot's one tag cannot do.
        if class.field_classes.len() == class.fields.len() && !class.field_classes.is_empty() {
            self.table
                .set_field_classes(id, runtime_classes(&class.field_classes));
        }
        // The rest of each slot's declared type, guarded the same way.
        if class.field_checks.len() == class.fields.len() && !class.field_checks.is_empty() {
            let checks = class
                .field_checks
                .iter()
                .map(|check| check.as_ref().map(runtime_slot_check))
                .collect();
            self.table.set_field_checks(id, checks);
        }
        // The class's constants, converted into the runtime's own currency
        // because `nvs-runtime` cannot see `nvs_types`. Guarded only on being
        // non-empty, where the three above are guarded on their length: a
        // constant roster is aligned to no slot order, so there is no
        // disagreement for a length check to catch.
        if !class.constants.is_empty() {
            let constants = class
                .constants
                .iter()
                .map(|constant| self.constant_desc(constant))
                .collect();
            self.table.set_class_constants(id, constants);
        }
        // The class's attach sites, on the same terms and guarded the same way:
        // a roster keyed by the declaration each row names, aligned to no slot
        // order, so there is no length for a check to compare.
        if !class.attributes.is_empty() {
            let attributes = class
                .attributes
                .iter()
                .map(|attribute| self.attribute_desc(attribute))
                .collect();
            self.table.set_class_attributes(id, attributes);
        }
        // The class this one extends, for `Core\Reflect\ClassInfo::parent`.
        if let Some(parent) = &class.parent {
            self.table.set_parent(id, parent.clone());
        }
    }

    /// Every class this unit declares that **is a** `base`, as
    /// `(label, descriptor)` — `base` itself included, since
    /// `rule:types/class-reference`'s rows admit `T` as readily as a class that is a `T`.
    ///
    /// This is the closed set `nvs_ir::ir::InstKind::ClassDescIn` is compiled
    /// against, and it is answered here rather than in the runtime because the
    /// answer is already sitting in this table: a name lookup at run time would
    /// need a per-unit registry and a relocation at every site to reach it.
    ///
    /// **Sorted by label**, because the result is baked into machine code and
    /// two builds of one unit have to emit the same instructions for
    /// `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`'s
    /// checksum to mean what it claims.
    ///
    /// A lookup in [`Self::conforming`], which [`Self::build`] filled once.
    fn conforming_to(&self, base: &str) -> &[(String, *const nvs_runtime::ClassDesc)] {
        self.conforming.get(base).map_or(&[], Vec::as_slice)
    }

    /// Every class this unit declares, as `(label, descriptor address)` — what
    /// [`UnitBuilder::compile_all`] publishes under [`class_desc_symbol`]'s names so a
    /// relocation against one of them resolves.
    fn descriptors(&self) -> impl Iterator<Item = (&str, *const nvs_runtime::ClassDesc)> {
        self.by_label
            .iter()
            .map(|(label, entry)| (label.as_str(), entry.desc))
    }

    /// The descriptor address for `label`, or `None` if the unit declares no
    /// such class.
    fn desc(&self, label: &str) -> Option<*const nvs_runtime::ClassDesc> {
        self.by_label.get(label).map(|entry| entry.desc)
    }

    /// Whether this unit defines the wire contract `key` names — [`Self::desc`]
    /// for the table beside the descriptor, and asked for the same reason: a
    /// body may not relocate against a symbol nothing will publish.
    fn defines_shape_codec(&self, key: &str) -> bool {
        self.shape_codecs.contains_key(key)
    }

    /// The slot `class::field` occupies, or `None` if either is unknown. A
    /// `Core` class's slot is its position in the class's own slot list. A
    /// program reads one through one of its properties
    /// (`nvs_stdlib::registry::CoreClass::properties`), and a lowered class
    /// query row writes its hidden `class` slot too.
    fn slot(&self, class: &str, field: &str) -> Option<usize> {
        self.by_label.get(class).map_or_else(
            || nvs_stdlib::core_slot(class, field),
            |entry| entry.slots.get(field).copied(),
        )
    }
}

/// The IR's admitted class labels per slot or parameter, as the runtime's own
/// strings: one copy of each label per compiled unit.
fn runtime_classes(classes: &[Option<Vec<std::sync::Arc<str>>>]) -> Vec<Option<Vec<String>>> {
    classes
        .iter()
        .map(|labels| {
            labels
                .as_ref()
                .map(|labels| labels.iter().map(ToString::to_string).collect())
        })
        .collect()
}

/// `nvs_ir::ir::SlotCheck` in the runtime's own terms, arm for arm. A
/// representation with no single tag becomes `Any`, as the slot's tag does.
fn runtime_slot_check(check: &nvs_ir::ir::SlotCheck) -> nvs_runtime::SlotCheck {
    use nvs_ir::ir::SlotCheck as Ir;
    use nvs_runtime::SlotCheck as Rt;
    match check {
        Ir::Any => Rt::Any,
        Ir::Repr(ty) => crate::ty::tag_of(*ty).map_or(Rt::Any, Rt::Tag),
        Ir::Values(ty, values) => {
            crate::ty::tag_of(*ty).map_or(Rt::Any, |tag| Rt::Values(tag, values.clone()))
        }
        Ir::Class(label) => Rt::Class(label.to_string()),
        Ir::ClassRef(label) => Rt::ClassRef(label.to_string()),
        Ir::Generic(class) => Rt::Generic(Box::new(runtime_slot_check(class))),
        Ir::Array(element) => Rt::Array(Box::new(runtime_slot_check(element))),
        Ir::Shape(fields) => Rt::Shape(
            fields
                .iter()
                .map(|(name, required, check)| nvs_runtime::ShapeCheck {
                    name: name.clone(),
                    required: *required,
                    check: runtime_slot_check(check),
                })
                .collect(),
        ),
        Ir::AnyOf(arms) => Rt::AnyOf(arms.iter().map(runtime_slot_check).collect()),
    }
}

/// Whether `value` is a class reference or an anonymous object, whose class is
/// linked too, or an array holding one at any depth: a value
/// [`Classes::link_reflected`] links once every descriptor exists.
fn names_class(value: &nvs_ir::ConstArg) -> bool {
    use nvs_ir::ConstArg;
    match value {
        ConstArg::ClassRef(_) | ConstArg::Shape(_) => true,
        ConstArg::Array(entries) => entries.iter().any(|(_, value)| names_class(value)),
        _ => false,
    }
}

/// A [`std::hash::Hasher`] that appends every write to a byte buffer, so a class's
/// facts are hashed by one `blake3` update. A derived `Hash` writes each
/// collection's length before its items and ends each string with `0xff`, which
/// UTF-8 never holds, so two parts never run together. The bytes are in this
/// process's byte order and word size, and no digest of them leaves the process.
struct DigestBytes<'b>(&'b mut Vec<u8>);

impl std::hash::Hasher for DigestBytes<'_> {
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn finish(&self) -> u64 {
        0
    }
}

/// BLAKE3 over every part of `class` its [`nvs_runtime::ClassLayout`] is built
/// from, in [`Classes::tell_layout`]'s order: its label, its fields, each
/// slot's representation and per-slot lists, its constants, its attributes and
/// its parent. Each part is written through its `Hash` ([`DigestBytes`]). A layout
/// kept under the same digest is the layout the same IR would build again.
///
/// **Cost:** one pass over each class's layout facts per compile. The bytes are
/// written into `bytes`, which the caller reuses, and hashed with one update.
fn layout_digest(class: &nvs_ir::ir::Class, bytes: &mut Vec<u8>) -> [u8; 32] {
    use std::hash::Hash;
    bytes.clear();
    let mut out = DigestBytes(&mut *bytes);
    class.label.hash(&mut out);
    class.fields.hash(&mut out);
    class.field_reprs.hash(&mut out);
    class.secret_fields.hash(&mut out);
    class.secret_returns.hash(&mut out);
    class.secret_params.hash(&mut out);
    class.public_fields.hash(&mut out);
    class.protected_fields.hash(&mut out);
    class.readonly_fields.hash(&mut out);
    class.lateinit_fields.hash(&mut out);
    class.field_types.hash(&mut out);
    class.field_classes.hash(&mut out);
    class.field_checks.hash(&mut out);
    class.constants.hash(&mut out);
    class.attributes.hash(&mut out);
    class.parent.hash(&mut out);
    let mut hasher = blake3::Hasher::new_derive_key("nvs class layout");
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

/// [`layout_digest`] of `class`, and a second digest over the same bytes with every other
/// fact its descriptor is built from: its supertypes, method and hook rows, wire contracts,
/// defaults, constructor arity and flags. Two classes with the same second digest build the
/// same descriptor, apart from the addresses it holds, which [`Sharing`] checks apart.
///
/// Declined: keeping a class's digests from the last round where its file was not lowered
/// again. The lowering builds each IR class anew from the kept layout and the checker's tables
/// (secret returns, folded constants, attributes, defaults, codecs, admitted classes), so a kept
/// layout `Arc` does not prove the IR class unchanged. A wrong proof shares a descriptor with
/// stale `secret` bits or slots, to save about 6 ms of hashing at 16 copies.
fn class_digest(class: &nvs_ir::ir::Class, bytes: &mut Vec<u8>) -> ([u8; 32], [u8; 32]) {
    use std::hash::Hash;
    let layout = layout_digest(class, bytes);
    let mut out = DigestBytes(&mut *bytes);
    class.conforms.hash(&mut out);
    class.methods.hash(&mut out);
    class.hooks.hash(&mut out);
    class.codec.hash(&mut out);
    class.db_codec.hash(&mut out);
    class.defaults.hash(&mut out);
    class.ctor_arity.hash(&mut out);
    class.is_callable.hash(&mut out);
    class.no_instances.hash(&mut out);
    let mut hasher = blake3::Hasher::new_derive_key("nvs class descriptor");
    hasher.update(bytes);
    (layout, *hasher.finalize().as_bytes())
}

/// Calls `link` with the label of every class a descriptor of `class` points at: each
/// supertype, each class its wire contracts name, and each class a default, a constant or an
/// attribute names. A label may name a `Core` class, which every table shares.
fn class_links(class: &nvs_ir::ir::Class, link: &mut dyn FnMut(&str)) {
    fn names(value: &nvs_ir::ConstArg, link: &mut dyn FnMut(&str)) {
        use nvs_ir::ConstArg;
        match value {
            ConstArg::ClassRef(class) => link(class.as_str()),
            ConstArg::Shape(fields) => {
                let mut labels: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
                labels.sort_unstable();
                link(&nvs_ir::shape_class_label(&labels));
                for (_, field) in fields {
                    names(field, link);
                }
            }
            ConstArg::Array(entries) => {
                for (_, entry) in entries {
                    names(entry, link);
                }
            }
            _ => {}
        }
    }
    for label in &class.conforms {
        link(label);
    }
    for field in class.codec.iter().chain(&class.db_codec) {
        if let Some(label) = field.class.as_deref() {
            link(label);
        }
    }
    for (_, default) in &class.defaults {
        if let nvs_ir::ir::PropertyDefault::Class(label) = default {
            link(label);
        }
    }
    for constant in &class.constants {
        if let Some(constant) = &constant.value {
            names(constant, link);
        }
    }
    for attribute in &class.attributes {
        for field in attribute
            .fields
            .iter()
            .filter_map(|(_, field)| field.as_ref())
        {
            names(field, link);
        }
    }
}

/// `classes` in the order [`Classes::build`] defines them: each class after every class it
/// conforms to, and otherwise in program order.
fn define_order<'c>(
    classes: &'c [nvs_ir::ir::Class],
    by_label: &FxHashMap<&str, &'c nvs_ir::ir::Class>,
) -> Vec<&'c nvs_ir::ir::Class> {
    fn visit<'c>(
        class: &'c nvs_ir::ir::Class,
        by_label: &FxHashMap<&str, &'c nvs_ir::ir::Class>,
        seen: &mut rustc_hash::FxHashSet<&'c str>,
        out: &mut Vec<&'c nvs_ir::ir::Class>,
    ) {
        if !seen.insert(class.label.as_str()) {
            return;
        }
        for label in &class.conforms {
            if let Some(parent) = by_label.get(label.as_str()) {
                visit(parent, by_label, seen, out);
            }
        }
        out.push(class);
    }
    let mut seen = rustc_hash::FxHashSet::default();
    let mut out = Vec::with_capacity(classes.len());
    for class in classes {
        visit(class, by_label, &mut seen, &mut out);
    }
    out
}

/// The signatures the runtime exports, beyond the helper ABI itself.
///
/// `nvs-runtime`'s entry points are deliberately not all the same shape:
/// `nvs_str_concat`/`nvs_str_concat_n`/`nvs_str_retain`/`nvs_str_release`
/// operate on
/// raw `StrHeader` pointers with no context and no `Value`, because they are
/// memory primitives rather than language operations, and `nvs_probe_stmt`
/// returns nothing because a coverage probe cannot fail. Each therefore gets
/// its own signature here rather than being forced through
/// [`Signatures::helper`].
struct Signatures {
    /// `rule:errors/propagation`'s calling convention — `(ctx, args, out) -> status`.
    helper: Signature,
    /// `(ctx, args, argc, out) -> status` — [`Self::helper`] with the
    /// argument **count** passed beside the slot, for the two helpers whose
    /// arity belongs to the call site rather than to their own declaration:
    /// `nvs_runtime::nvs_call_callable` and `nvs_call_callable_proven`, which are
    /// `nvs_ir::Helper::CallCallable` and `CallCallableProven` — the dynamic and
    /// the checked spellings of `rule:types/anonymous-function`'s `$fn(...)`.
    /// Every other helper's arity is a literal in its `nvs_helper!` expansion,
    /// so no count crosses the boundary at all.
    helper_variadic: Signature,
    /// `nvs_safepoint(ctx) -> status`.
    safepoint: Signature,
    /// `nvs_debug_site(ctx) -> status`, an armed stop site's slow path. The
    /// same shape as `safepoint`, kept apart so the two symbols never share
    /// one declaration.
    debug_site: Signature,
    /// `nvs_debug_return(ctx, out, secret)`, a return's call while the
    /// context steps. It returns no status, because it cannot fail.
    debug_return: Signature,
    /// `nvs_debug_throw(ctx, status) -> status`, the first call of a landing
    /// block under the debug switch. It returns the status the block goes on
    /// with.
    debug_throw: Signature,
    /// `nvs_stack_check(ctx, sp) -> status` —
    /// `rule:errors/on-limit`'s
    /// slow path. `sp` is `I64` for the reason every other pointer-shaped
    /// parameter here is: this JIT compiles for 64-bit targets only.
    stack_check: Signature,
    /// `nvs_deprecated_use(ctx, message, len, at, len) -> status` —
    /// `rule:errors/a-use-of-deprecated-code-may-log-or-throw`'s slow path.
    deprecated: Signature,
    /// `nvs_probe_stmt(ctx, stmt_id)`, and `nvs_probe_edge(ctx, edge_id)`.
    probe: Signature,
    /// `nvs_probe_call_enter(ctx, name, len)`.
    probe_call: Signature,
    /// `nvs_probe_call_exit(ctx, name, len, status)`.
    probe_call_exit: Signature,
    /// `nvs_trace_push_line(ctx, label, len, line, status)`.
    trace_push_line: Signature,
    /// `nvs_copy_count(ctx, site, kind, before, after)`, one kept copy's
    /// count (`nvs_ir::ir::InstKind::CopyCount`). It returns nothing, because
    /// it cannot fail.
    copy_count: Signature,
    /// `nvs_object_revoke(object, site)`, `revoke()`
    /// (`nvs_ir::ir::InstKind::Revoke`). It returns nothing, because it
    /// cannot fail.
    revoke: Signature,
    /// `nvs_object_is_revoked(object) -> u8`, `isRevoked()`
    /// (`nvs_ir::ir::InstKind::IsRevoked`).
    is_revoked: Signature,
    /// `nvs_throw_revoked(ctx, object, site) -> i32`, the cold call of
    /// `nvs_ir::ir::InstKind::CheckRevoked`. Its status is checked.
    throw_revoked: Signature,
    /// `nvs_str_concat(lhs, rhs) -> *mut StrHeader`,
    /// `nvs_str_append(target, suffix) -> *mut StrHeader`,
    /// `nvs_str_concat_n(pieces, count) -> *mut StrHeader` and
    /// `nvs_str_concat_parts(parts, count) -> *mut StrHeader`, which are all
    /// the same shape: two pointer-width parameters, one pointer back. The
    /// first three share their ownership too — each consumes the reference its
    /// leading operand arrived with and produces the one the result carries —
    /// and `nvs_str_concat_parts` consumes nothing and only reads. They differ
    /// in what the parameters *mean*, not in ABI; see
    /// `nvs_ir::ir::InstKind::StrAppend` and `InstKind::Concat`, so
    /// one signature serves all of them, and a count declares itself with
    /// `AbiParam::new(ptr)` because a `usize` is pointer-width.
    str_concat: Signature,
    /// `nvs_str_append_parts(target, parts, count) -> *mut StrHeader`: three
    /// pointer-width parameters, one pointer back. It consumes the reference
    /// `target` arrived with, as `nvs_str_append` does, and only reads the
    /// parts, as `nvs_str_concat_parts` does.
    str_append_parts: Signature,
    /// `nvs_str_eq(lhs, rhs) -> bool` and `nvs_array_eq(lhs, rhs) -> bool`,
    /// which share one shape: two raw pointers to an `I8`, like
    /// `Sigs::class_test`.
    ptr_eq: Signature,
    /// `nvs_array_constant(ctx, slot) -> *mut ArrayHeader`: the context, a slot
    /// number and one pointer back (`crate::constants`).
    array_constant: Signature,
    /// `nvs_float_pow(base, exponent) -> f64` — `rule:types/arithmetic`'s `**` over two
    /// `float`s, which has no machine instruction and no `LibCall` either. See
    /// [`crate::emit`]'s module doc for why it is a direct call of this shape
    /// rather than one more [`Signatures::helper`].
    float_pow: Signature,
    /// `nvs_str_retain(ptr)` / `nvs_str_release(ptr)`, and the two
    /// `nvs_throwable_*` counterparts.
    refcount: Signature,
    /// `nvs_value_retain(tag_word, bits)` / `nvs_value_release(tag_word, bits)`
    /// — the tag-dispatching pair a `nvs_ir::Ty::Tagged` operand needs, taking
    /// the register pair `crate::ty::clif_ty` describes as two words rather
    /// than one 16-byte aggregate, so no C ABI question about how such an
    /// aggregate travels ever arises.
    value_refcount: Signature,
    /// `nvs_exception_new(ptr) -> ptr`, and every other exception primitive
    /// with that one shape: `nvs_throwable_message`, `nvs_throwable_trace`,
    /// `nvs_take_thrown`.
    ptr_to_ptr: Signature,
    /// `nvs_raise(ctx, throwable, source)` — the third operand is the throw
    /// site's own carrier, or the zero word where the raise is no site of its
    /// own. See `nvs_runtime::nvs_raise`.
    raise: Signature,
    /// `nvs_raise_new(ctx, class, message, len, source)` — the throw compiled
    /// code raises by itself, with no Novis `new` behind it. The last operand
    /// is the raising statement's own carrier, or the zero word where the
    /// instruction carries no site, exactly as `raise`'s third is. See
    /// `nvs_runtime::nvs_raise_new`.
    raise_new: Signature,
    /// `nvs_raise_site(ctx, source)` — the site a pending failure was raised
    /// at, handed over on the one exception edge that pushes no frame label of
    /// its own. See `nvs_runtime::nvs_raise_site`.
    raise_site: Signature,
    /// `nvs_object_is_class(object, desc) -> bool` — `I8`, the width a
    /// Cranelift comparison produces and the one [`ty::clif_ty`] gives
    /// [`nvs_ir::Ty::Bool`].
    ///
    /// Shared with `nvs_value_is_class(subject_ptr, desc) -> bool`, which
    /// `emit::Emitter::emit_class_test` calls instead for a
    /// [`nvs_ir::Ty::Tagged`] subject: two pointer arguments and an `I8`
    /// result either way, only the first argument's pointee differing.
    class_test: Signature,
    /// `nvs_class_method(class, name, len, fallback) -> code address` — the
    /// runtime half of `static::method(...)`'s dispatch. See
    /// `nvs_runtime::nvs_class_method`.
    class_method: Signature,
    /// `nvs_object_slot_get(ctx, receiver, name, len, hint, out) -> status` —
    /// `rule:types/erased-member-access`'s name-keyed shape read. The one object access that is not
    /// a fixed offset resolved here, and the one that can throw; see
    /// `nvs_ir::ir::InstKind::SlotGet`. The receiver travels by *address*,
    /// as a whole 16-byte value, because a `mixed` one arrives with a tag
    /// nothing proved and this helper is where it is checked.
    slot_get: Signature,
    /// `nvs_object_slot_probe(receiver, name, len, hint) -> bool` — the
    /// presence half of [`Self::slot_get`], and `I8` for [`Self::class_test`]'s
    /// reason. Narrower than the read by both of the parameters
    /// `rule:errors/propagation` asks for: the question cannot fail, so there is
    /// no `ctx` to raise through and no `out` to write a value to. See
    /// `nvs_ir::ir::InstKind::SlotProbe`.
    slot_probe: Signature,
    /// `nvs_object_slot_set(ctx, receiver, name, len, hint, erased, value, out) -> status`
    /// — `rule:types/erased-member-access`'s name-keyed shape *write*. Wider than
    /// [`Self::slot_get`] by the value, which travels through a caller-owned
    /// 16-byte slot the way [`Self::array_value_at`]'s result does while the helper
    /// ABI still writes an (ignored) result of its own, and by the `erased` byte;
    /// see `nvs_ir::ir::InstKind::SlotSet`.
    slot_set: Signature,
    /// `nvs_object_key_get(ctx, receiver, key, out) -> status` — `rule:types/property-key-access`'s
    /// keyed read, which is [`Self::slot_get`]'s helper with the name arriving
    /// as a value. Narrower rather than wider: the `(ptr, len)` pair and the
    /// slot hint both go, because a key carries its bytes behind a header only
    /// the runtime knows and has no static name to have taken a position from.
    /// See `nvs_ir::ir::InstKind::KeyGet`.
    key_get: Signature,
    /// `nvs_object_key_set(ctx, receiver, key, value, out) -> status` —
    /// [`Self::key_get`]'s write half, one 16-byte value slot wider for the
    /// reason [`Self::slot_set`] is one wider than [`Self::slot_get`].
    key_set: Signature,
    /// `nvs_array_new() -> *mut ArrayHeader`.
    array_new: Signature,
    /// `nvs_array_set(array, key, value) -> *mut ArrayHeader`. There is no
    /// read signature beside it: an `nvs_ir::ir::InstKind::ArrayGet` throws on
    /// an absent key, so it travels the helper ABI ([`Self::helper`]) against
    /// `nvs_array_required_get`, which tells a rendered key from an `int`
    /// subscript by its own tag rather than by a second signature here.
    array_set: Signature,
    /// `nvs_array_set_index(array, index, value) -> *mut ArrayHeader` — the
    /// write reached by the `i64` an `int` subscript already was, with no key
    /// string built at all while the array is packed. `nvs-ir`'s module doc
    /// § *an array key is a `string`, and an `int` subscript no longer spells
    /// it* is the decision.
    array_set_index: Signature,
    /// `nvs_array_append(ctx, array, value, out) -> status` — the one array
    /// write that can fail, and so the one carrying `rule:errors/propagation`'s status shape
    /// rather than handing the array straight back. The array it yields
    /// travels through `out`, a caller-owned pointer-wide slot, the way
    /// [`Self::slot_set`]'s result travels through a 16-byte one;
    /// `nvs_runtime::nvs_array_append` owns what `out` holds on the refusal
    /// and why the refusal exists.
    array_append: Signature,
    /// `nvs_array_spread(ctx, array, subject, out) -> status` — the `[...$a]`
    /// element's whole-array copy. [`Self::array_append`]'s shape, and it
    /// carries the fault channel for the same reason: a renumbered key is an
    /// append. Its own signature all the same, because its third parameter is
    /// an array pointer where that one's is a 16-byte value slot, and this
    /// struct's rule is that no signature is shared by two symbols whose Rust
    /// declarations are not the same shape for the same reason.
    array_spread: Signature,
    /// `nvs_array_unset(array, key) -> *mut ArrayHeader` — two pointers in,
    /// one pointer back.
    ///
    /// Its own signature, never one borrowed from a symbol whose shape happens
    /// to agree: no signature here is shared by two symbols whose Rust
    /// declarations are not the same shape for the same reason, because a
    /// borrowed one turns the moment either symbol grows a parameter into a
    /// silent miscompile.
    array_unset: Signature,
    /// `nvs_array_next_slot(array, from) -> i64` — the `foreach` cursor step.
    /// `from` is a `usize` in the Rust signature, `I64` here: every target
    /// this JIT compiles for is 64-bit (see [`crate::ty::clif_ty`], which maps
    /// every pointer-shaped representation to `I64` for the same reason).
    array_next_slot: Signature,
    /// `nvs_array_key_at(array, slot) -> *mut StrHeader`.
    array_key_at: Signature,
    /// `nvs_array_value_at(array, slot, out)` — the read primitive whose
    /// result travels through a caller-owned 16-byte slot — see
    /// `nvs_runtime::array`'s "the primitives compiled code calls" note for
    /// why no `Value` crosses this boundary in a register.
    array_value_at: Signature,
}

/// The host ISA both backends compile for, under the flags that are a policy
/// rather than a tuning choice — `tests/backend_policy.rs` pins those of them
/// that leave no trace in a compiled unit.
///
/// `opt_level` is `level`, which both backends read from [`opt_level`].
///
/// **The two backends share every flag, `is_pic` included**, so a warm hit runs
/// the instructions a cold compile runs. `is_pic` is off in both: every symbol
/// is reached through an absolute address. The JIT resolves it before the code
/// runs; the object records it as an absolute relocation its loader writes. An
/// object compiled with `is_pic` on reaches every symbol through a GOT cell
/// instead, which is one more load per reference, and COFF spells each cell as
/// a section of its own: a unit of about 4,000 functions passed COFF's 65,535
/// sections and could not be loaded on Windows.
fn host_isa(level: OptLevel) -> Result<codegen::isa::OwnedTargetIsa, CodegenError> {
    let mut flags = settings::builder();
    for (name, value) in [
        // A JIT resolves every call through an absolute address, and the
        // pages are its own — the configuration benches/abi-probe measures
        // Novis's costs under.
        ("use_colocated_libcalls", "false"),
        ("is_pic", "false"),
        // `none` only under `set_opt_level`, the differential check's
        // second half.
        ("opt_level", level.name()),
        // Cranelift defaults this **off**, and off means a frame larger
        // than the guard page can move the stack pointer past it in one
        // step and write into whatever lies beyond — a stack clash, which
        // is a memory-safety bug rather than the clean crash a guard page
        // exists to produce. `probestack_size_log2` defaults to 12, so a
        // probe is emitted only for a frame over 4 KiB and no Novis frame
        // is that big: under callgrind, the retired-instruction count is
        // unchanged either way on a call-heavy fixture and on a deep
        // recursion. It is therefore insurance bought for nothing, and
        // the frame that would need it is exactly the one nobody predicts.
        //
        // **Not the same mechanism as `rule:errors/on-limit`'s call-stack limit**,
        // which counts *depth* against a `Ctx` field at the safepoint's
        // emit site. That catches a runaway recursion of ordinary frames;
        // this catches one oversized frame skipping the guard. Neither
        // covers the other, and both are wanted.
        ("enable_probestack", "true"),
        // Cranelift's default *strategy* is `outline`, which emits a call
        // to a `__cranelift_probestack` libcall — a symbol with a custom
        // register convention that no JIT gets for free, and that this
        // module's `builder.symbol` loop below does not supply. So an
        // outline probe does not protect an oversized frame; it panics
        // `cranelift-jit` with `can't resolve libcall __cranelift_probestack`
        // the first time one is compiled, which a script's file scope
        // reaches in a modest run of consecutive `echo`s. `inline` emits the
        // probe loop into the frame itself and needs no symbol, so the
        // guarantee above is the one actually in force.
        ("probestack_strategy", "inline"),
    ] {
        flags
            .set(name, value)
            .map_err(|e| CodegenError::UnsupportedHost(e.to_string()))?;
    }

    cranelift_native::builder()
        .map_err(|e| CodegenError::UnsupportedHost(e.to_owned()))?
        .finish(settings::Flags::new(flags))
        .map_err(|e| CodegenError::UnsupportedHost(e.to_string()))
}

impl UnitBuilder<JitPages> {
    /// The in-process backend: code compiled into pages this process owns, with
    /// every symbol it names resolved to an address before it is ever called.
    fn new(disasm: Option<String>) -> Result<Self, CodegenError> {
        let isa = host_isa(opt_level())?;
        let mut builder =
            JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
        // Two symbol tables, one namespace: `nvs_runtime`'s primitives and
        // helpers, and every Tier 0 `Core` member. Both have `rule:errors/propagation`'s one
        // helper signature, and `nvs_stdlib`'s own docs own why a `Core` call
        // is emitted through the same path a helper call is.
        //
        // What it costs: the builder copies each name, so 1,249 names are
        // 1,266 allocations and 263 KB per compile. A process-wide table behind
        // `symbol_lookup_fn` was declined, because it is under the 5% of a
        // start's allocations a change must save.
        for (name, address) in nvs_runtime::symbols()
            .into_iter()
            .chain(nvs_stdlib::symbols())
        {
            builder.symbol(name, address);
        }
        // The third: every `Core` class descriptor a folded constant names,
        // which is data rather than code and so carries a name of its own
        // shape. `core_desc_symbols` owns why this process already knows that
        // address while it does not yet know one of the unit's own.
        for (name, address) in core_desc_symbols() {
            builder.symbol(name, address);
        }
        // The last table, and the one that cannot be filled here: a class *this
        // unit declares* gets its descriptor from `compile_all`, long after
        // this builder is consumed, so its address is published through a
        // Rust lookup closure the module calls at relocation time instead. See
        // `Classes`' own docs for why the address is a relocation at all.
        let desc_symbols: Arc<Mutex<FxHashMap<String, usize>>> = Arc::default();
        let published = Arc::clone(&desc_symbols);
        builder.symbol_lookup_fn(Box::new(move |name| {
            let table = published.lock();
            table
                .get(name)
                .map(|address| std::ptr::with_exposed_provenance(*address))
        }));

        // The pages are owned from here on, so a compile that stops early frees them.
        Ok(Self::around(
            JitPages::new(builder),
            isa,
            Some(desc_symbols),
            disasm,
        ))
    }
}

impl UnitBuilder<ObjectModule> {
    /// The out-of-process backend: `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`'s relocatable object, for a
    /// cache file some later process will load.
    ///
    /// What differs from [`UnitBuilder::new`] follows from the file outliving
    /// the process that wrote it. The ISA is the same one, `is_pic` off
    /// included ([`host_isa`]), so every address the JIT would resolve is an
    /// absolute relocation here. And there is no symbol table of any
    /// kind — no `builder.symbol` loop and no `symbol_lookup_fn` — because
    /// leaving every runtime helper and every `nvs_class_desc_*` undefined is
    /// precisely what makes the payload loadable somewhere else: an undefined
    /// symbol is a relocation record, and a resolved one is an address that was
    /// only ever true for the compiling process.
    fn for_object() -> Result<Self, CodegenError> {
        let isa = host_isa(opt_level())?;
        // The object's own name is metadata: a cached artifact is addressed by
        // `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s key, which the file's contents cannot contribute to.
        let builder = ObjectBuilder::new(
            isa.clone(),
            "nvs",
            cranelift_module::default_libcall_names(),
        )
        .map_err(|source| CodegenError::Cranelift {
            function: "<unit>".to_owned(),
            source: Box::new(source),
        })?;
        Ok(Self::around(ObjectModule::new(builder), isa, None, None))
    }

    /// Writes the object out, which is this backend's whole answer.
    ///
    /// No counterpart to [`UnitBuilder::bind_method_tables`] runs here: a
    /// method row holds a *code address*, and there is none until whoever loads
    /// this file has placed it.
    fn finish_object(self) -> Result<Vec<u8>, CodegenError> {
        self.module.finish().emit().map_err(|source| {
            emit::internal(&format!(
                "an object file this unit could not write: {source}"
            ))
        })
    }
}

/// Where one function's numbers start in the program-wide tables: its index,
/// and the count of statements, conditional edges, query sites and counted
/// copy sites in every function before it in `program.functions`. That is the
/// order `nvs_ir::Program::stmt_spans`, `edge_spans`, `query_sites` and
/// `copy_site_rows` list them in.
///
/// No function's code carries these numbers: it relocates against
/// [`emit::BaseKind`]'s symbols, and the linker resolves each to the number
/// here ([`base_symbols`]). So a function placed before another does not move
/// the other's bytes or its key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Base {
    index: u32,
    stmt: u32,
    edge: u32,
    query: u32,
    copy: u32,
}

impl Base {
    /// Every function's base, in the program's function order.
    fn all(program: &Program) -> Result<Vec<Self>, CodegenError> {
        let mut next = Self::default();
        let mut bases = Vec::with_capacity(program.functions.len());
        for (index, function) in program.functions.iter().enumerate() {
            next.index = u32::try_from(index)
                .map_err(|_| emit::internal("a unit with more than 2^32 functions"))?;
            bases.push(next);
            next.query = u32::try_from(function.query_sites().count())
                .ok()
                .and_then(|count| next.query.checked_add(count))
                .ok_or_else(|| emit::internal("a unit with more than 2^32 query sites"))?;
            next.copy = u32::try_from(function.copy_sites().count())
                .ok()
                .and_then(|count| next.copy.checked_add(count))
                .ok_or_else(|| emit::internal("a unit with more than 2^32 copy sites"))?;
            next.stmt = u32::try_from(function.stmt_spans.len())
                .ok()
                .and_then(|count| next.stmt.checked_add(count))
                .ok_or_else(|| emit::internal("a unit with more than 2^32 statements"))?;
            next.edge = u32::try_from(function.edge_spans.len())
                .ok()
                .and_then(|count| next.edge.checked_add(count))
                .ok_or_else(|| emit::internal("a unit with more than 2^32 conditional edges"))?;
        }
        Ok(bases)
    }

    fn get(self, kind: emit::BaseKind) -> u32 {
        match kind {
            emit::BaseKind::Stmt => self.stmt,
            emit::BaseKind::Edge => self.edge,
            emit::BaseKind::Query => self.query,
            emit::BaseKind::Index => self.index,
            emit::BaseKind::Copy => self.copy,
        }
    }
}

/// Every function's five [`Base`] symbols, each with the number it resolves
/// to. The JIT publishes them before it links a unit, and
/// [`Descriptors::resolve`] answers them when a warm hit loads one.
///
/// What it spends: five names per function, per unit while it is linked,
/// dropped once the code is placed.
fn base_symbols(program: &Program) -> Result<Vec<(String, usize)>, CodegenError> {
    base_symbols_of(program, &Base::all(program)?)
}

/// [`base_symbols`] from `bases`, [`Base::all`]'s answer for `program`.
fn base_symbols_of(
    program: &Program,
    bases: &[Base],
) -> Result<Vec<(String, usize)>, CodegenError> {
    let mut symbols = Vec::with_capacity(bases.len() * emit::BaseKind::ALL.len());
    for (function, base) in program.functions.iter().zip(bases) {
        for kind in emit::BaseKind::ALL {
            let number = usize::try_from(base.get(kind))
                .map_err(|_| emit::internal("a base past the address width"))?;
            symbols.push((emit::base_symbol(kind, &function.name), number));
        }
    }
    Ok(symbols)
}

/// One function's emitted Cranelift IR on its way to a code-generation
/// thread and back.
struct Emitted<'p> {
    name: &'p str,
    id: cranelift_module::FuncId,
    /// The function's key, when the unit keys its functions.
    key: Option<[u8; 32]>,
    ctx: codegen::Context,
}

/// Cranelift's compile of the IR in `ctx` into machine code, which stays in
/// `ctx` for [`UnitBuilder::define_compiled`]. It reads nothing but `ctx` and
/// the ISA, so it runs on any thread. `name` names the function in an error.
fn compile_body(
    isa: &dyn codegen::isa::TargetIsa,
    ctx: &mut codegen::Context,
    name: &str,
) -> Result<(), CodegenError> {
    let mut control = codegen::control::ControlPlane::default();
    ctx.compile(isa, &mut control)
        .map(|_| ())
        .map_err(|error| CodegenError::Cranelift {
            function: name.to_owned(),
            source: Box::new(ModuleError::from(error)),
        })
}

impl<M: Backend> UnitBuilder<M> {
    /// The tables every backend shares, around a module only that backend's
    /// own constructor knows how to build.
    fn around(
        mut module: M,
        isa: codegen::isa::OwnedTargetIsa,
        desc_symbols: Option<Arc<Mutex<FxHashMap<String, usize>>>>,
        disasm: Option<String>,
    ) -> Self {
        let sigs = Signatures::new(module.module());
        Self {
            ctx: module.module().make_context(),
            fn_ctx: FunctionBuilderContext::new(),
            spare: Vec::new(),
            isa,
            module,
            sigs,
            functions: FxHashMap::default(),
            names: FxHashMap::default(),
            shapes: FxHashMap::default(),
            debug_slots: FxHashMap::default(),
            debug_sites: None,
            debug_functions: Vec::new(),
            mutant_switch: None,
            classes: Classes::default(),
            desc_symbols,
            statics: FxHashMap::default(),
            static_defaults: Vec::new(),
            constants: constants::ConstantSlots::default(),
            literals: emit::Literals::default(),
            extension_classes: Box::default(),
            copies: Box::default(),
            entries: Vec::new(),
            disasm,
            clif: None,
            hash: None,
            keys: None,
            key_names: FxHashMap::default(),
            pieces: None,
            records: None,
            emitted: 0,
            prior_layouts: pieces::Layouts::default(),
            through_table: false,
            classes_ready: false,
        }
    }

    /// Declares every function in `program`, then emits every body.
    ///
    /// The two passes are why a call can name a function declared further
    /// down the file, or itself: by the time any body is emitted, every Novis
    /// name in the unit already has a `FuncId` for `emit_call` to resolve
    /// against. Cranelift is fine with a call to a declared-but-not-yet-
    /// defined function; `finalize_definitions` is what would object if one
    /// were never defined.
    ///
    /// The emit of each body runs on this thread, and Cranelift's compile of
    /// it on [`pool`]'s threads. Each result is defined into the module in
    /// the program's function order, so the module holds the bytes a single
    /// thread writes, and the first function that fails in that order is the
    /// error, whichever thread finished first.
    fn compile_all(&mut self, program: &Program) -> Result<(), CodegenError> {
        self.compile_some(program, &|_, _| false, &pieces::Records::default())
    }

    /// [`Self::compile_all`], except that a function whose name and key `reuse`
    /// says the caller already holds is emitted and keyed but not compiled or
    /// defined. `reuse` is asked only when the unit keys its functions.
    ///
    /// A function whose record in `prior` still holds is not emitted at all
    /// ([`Self::kept_record`]).
    fn compile_some(
        &mut self,
        program: &Program,
        reuse: &dyn Fn(&str, &[u8; 32]) -> bool,
        prior: &pieces::Records,
    ) -> Result<(), CodegenError> {
        self.declare_all(program)?;
        if let Some(symbols) = &self.desc_symbols {
            symbols.lock().extend(base_symbols(program)?);
        }
        let threads = pool::threads(program.functions.len());
        let stop = pool::current_stop();
        if threads == 1 {
            for (index, function) in program.functions.iter().enumerate() {
                if pool::says_stop(stop.as_ref()) {
                    return Err(CodegenError::Stopped);
                }
                let ir = self.ir_digest(function);
                if self.kept_record(function, ir, prior, reuse) {
                    continue;
                }
                self.compile_function(function, ir, reuse)?;
                #[cfg(test)]
                if index == 0 {
                    failpoint::hit()?;
                }
                #[cfg(not(test))]
                let _ = index;
            }
            if pool::says_stop(stop.as_ref()) {
                return Err(CodegenError::Stopped);
            }
            return Ok(());
        }
        let isa = self.isa.clone();
        pool::run(
            threads,
            stop,
            |mut job: Emitted<'_>| {
                let compiled = compile_body(&*isa, &mut job.ctx, job.name);
                (job, compiled)
            },
            |lanes| {
                // A job's number counts the functions submitted, so a function
                // whose key is reused takes none.
                let mut defined = 0;
                let mut submitted = 0;
                let mut stopped = None;
                for function in &program.functions {
                    // A newer change outdated this compile. The functions in
                    // flight finish on their threads and are dropped with
                    // the pool, and nothing more is defined.
                    if lanes.stopped() {
                        return Err(CodegenError::Stopped);
                    }
                    while lanes.full() {
                        self.define_next(lanes, &mut defined)?;
                    }
                    let ir = self.ir_digest(function);
                    if self.kept_record(function, ir, prior, reuse) {
                        continue;
                    }
                    let mut ctx = self
                        .spare
                        .pop()
                        .unwrap_or_else(|| self.module.module().make_context());
                    match self.emit_body(function, ir, &mut ctx) {
                        Ok(id) => {
                            let key = self.last_key();
                            if key.is_some_and(|key| reuse(&function.name, &key)) {
                                self.module.module().clear_context(&mut ctx);
                                self.spare.push(ctx);
                                continue;
                            }
                            lanes.submit(
                                submitted,
                                Emitted {
                                    name: &function.name,
                                    id,
                                    key,
                                    ctx,
                                },
                            );
                            submitted += 1;
                        }
                        Err(error) => {
                            stopped = Some(error);
                            break;
                        }
                    }
                }
                while defined < submitted {
                    self.define_next(lanes, &mut defined)?;
                }
                // The last stop point before the code is placed.
                if stopped.is_none() && lanes.stopped() {
                    return Err(CodegenError::Stopped);
                }
                stopped.map_or(Ok(()), Err)
            },
        )
    }

    /// Waits for the compile of function `*defined`, defines it into the
    /// module and counts it.
    fn define_next<'p>(
        &mut self,
        lanes: &mut pool::Lanes<Emitted<'p>, (Emitted<'p>, Result<(), CodegenError>)>,
        defined: &mut usize,
    ) -> Result<(), CodegenError> {
        let (mut job, compiled) = lanes
            .take(*defined)
            .ok_or_else(|| emit::internal("a code-generation job that was never submitted"))?;
        let result =
            compiled.and_then(|()| self.define_compiled(job.name, job.id, job.key, &job.ctx));
        self.module.module().clear_context(&mut job.ctx);
        self.spare.push(job.ctx);
        result?;
        #[cfg(test)]
        if *defined == 0 {
            failpoint::hit()?;
        }
        *defined += 1;
        Ok(())
    }

    /// Everything [`Self::compile_all`] does before the first body: the
    /// class tables, the statics, and a declaration of every function.
    fn declare_all(&mut self, program: &Program) -> Result<(), CodegenError> {
        self.extension_classes = extension_classes(program);
        self.copies = program.copies.clone().into_boxed_slice();
        if !std::mem::take(&mut self.classes_ready) {
            self.classes = Classes::build(
                &program.classes,
                &program.shape_codecs,
                &program.enums,
                &self.prior_layouts,
            );
        }
        // Publish every descriptor before any body is emitted, for the same
        // reason the function declarations below come first: a lowering may
        // name a class declared further down, and by relocation time every
        // name a body relocated against has to resolve or the JIT panics.
        // `expose_provenance` rather than `addr`, because this address is
        // about to be written into machine code and dereferenced there.
        if let Some(symbols) = &self.desc_symbols {
            let mut symbols = symbols.lock();
            for (label, desc) in self.classes.descriptors() {
                symbols.insert(class_desc_symbol(label), desc.expose_provenance());
            }
            // And every wire contract beside them, for the same reason and on
            // the same terms: a body naming one has to find it at relocation
            // time or the JIT panics.
            for (key, codec) in self.classes.shape_codecs() {
                symbols.insert(shape_codec_symbol(key), codec.expose_provenance());
            }
        }
        // The slot number *is* the position in `Program::statics`, which
        // `nvs_ir::lower` already sorted; nothing here reorders it, because
        // the vector handed to `nvs_runtime::Ctx::install_statics` has to be
        // indexed by the very numbers baked into the code below.
        for (slot, prop) in program.statics.iter().enumerate() {
            let slot = u32::try_from(slot)
                .map_err(|_| emit::internal("a unit declaring more than 2^32 statics"))?;
            self.statics
                .entry(prop.class.clone())
                .or_default()
                .insert(prop.name.clone(), slot);
            let default = prop
                .default_value
                .as_ref()
                .and_then(|default| self.classes.link_default(default));
            self.static_defaults.push(default);
        }
        self.constants =
            constants::ConstantSlots::of(program, |recipe| self.classes.link_constant(recipe));
        self.names =
            FxHashMap::with_capacity_and_hasher(program.functions.len(), rustc_hash::FxBuildHasher);
        for (index, function) in program.functions.iter().enumerate() {
            self.names.insert(Arc::clone(&function.name), index);
        }
        // Code that calls through the call table needs no callee's id, so a function is
        // declared only when its body is emitted (`Self::emit_body`). Every other unit
        // declares every function first, because a direct call names its callee's id.
        if !self.through_table {
            for (index, function) in program.functions.iter().enumerate() {
                self.declare(index, function)?;
            }
        }
        self.publish_debug_sites(program);
        self.publish_mutant_switch(program);
        Ok(())
    }

    /// Declares the program's function `function`, at `index`, and records its id, its
    /// shape and its debug slots under its name.
    fn declare(
        &mut self,
        index: usize,
        function: &nvs_ir::Function,
    ) -> Result<cranelift_module::FuncId, CodegenError> {
        let symbol = function_symbol(index, &function.name);
        let id = self
            .module
            .module()
            .declare_function(&symbol, Linkage::Local, &self.sigs.helper)
            .map_err(|source| CodegenError::Cranelift {
                function: function.name.to_string(),
                source: Box::new(source),
            })?;
        nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Declared);
        self.functions.insert(function.name.to_string(), id);
        if self.keys.is_some() {
            self.key_names.insert(id, function.name.to_string());
        }
        self.shapes.insert(
            function.name.to_string(),
            MethodShape::of_function(function),
        );
        if let Some(slots) = &function.debug_slots {
            self.debug_slots
                .insert(function.name.to_string(), slots.clone());
        }
        Ok(id)
    }

    /// For a mutation run's schema, makes the unit's active-mutant word, at 0,
    /// and publishes its address as [`MUTANT_SWITCH_SYMBOL`] for every
    /// `MutantOn` test to relocate against. Does nothing for any other
    /// program.
    ///
    /// **What it spends:** one word per schema unit.
    fn publish_mutant_switch(&mut self, program: &Program) {
        if !program.mutant_switch {
            return;
        }
        let word = Arc::new(std::sync::atomic::AtomicU32::new(0));
        if let Some(symbols) = &self.desc_symbols {
            symbols
                .lock()
                .insert(MUTANT_SWITCH_SYMBOL.to_owned(), Arc::as_ptr(&word).addr());
        }
        self.mutant_switch = Some(word);
    }

    /// Under the debug switch, makes the unit's stop-site table, one byte per
    /// statement in the program, and publishes its address as
    /// [`DEBUG_SITES_SYMBOL`] for the stop sites to relocate against. Records
    /// every function's name by index beside it. Does nothing for a program
    /// lowered without the switch.
    ///
    /// **What it spends:** one byte per statement and one name per function,
    /// per debug unit.
    fn publish_debug_sites(&mut self, program: &Program) {
        if program.functions.iter().all(|f| f.debug_slots.is_none()) {
            return;
        }
        let sites = program.functions.iter().map(|f| f.stmt_spans.len()).sum();
        let table = Arc::new(nvs_runtime::SiteTable::new(sites));
        if let Some(symbols) = &self.desc_symbols {
            symbols
                .lock()
                .insert(DEBUG_SITES_SYMBOL.to_owned(), table.base());
        }
        self.debug_sites = Some(table);
        self.debug_functions = program
            .functions
            .iter()
            .map(|f| f.name.to_string())
            .collect();
    }

    /// Emits, compiles and defines one already-declared function on this
    /// thread, which is what [`Self::compile_all`] does for each function when
    /// it generates code on one thread.
    /// A function whose key `reuse` says the caller holds is emitted and
    /// keyed only.
    fn compile_function(
        &mut self,
        function: &nvs_ir::Function,
        ir: Option<[u8; 32]>,
        reuse: &dyn Fn(&str, &[u8; 32]) -> bool,
    ) -> Result<(), CodegenError> {
        let mut ctx = std::mem::replace(&mut self.ctx, codegen::Context::new());
        let result = self.emit_body(function, ir, &mut ctx).and_then(|id| {
            let key = self.last_key();
            if key.is_some_and(|key| reuse(&function.name, &key)) {
                return Ok(());
            }
            compile_body(&*self.isa, &mut ctx, &function.name)?;
            self.define_compiled(&function.name, id, key, &ctx)
        });
        self.module.module().clear_context(&mut ctx);
        self.ctx = ctx;
        result
    }

    /// Emits one already-declared function's body into `ctx` as Cranelift IR,
    /// and returns the function's id. Its program-wide numbers are relocations
    /// against its [`Base`] symbols, so the IR does not depend on its place.
    ///
    /// This half writes the unit's literals and reads its declarations, so it
    /// runs on the compiling thread. [`compile_body`] is the half that may run
    /// on another. On an error `ctx` is cleared.
    ///
    /// With records kept, `ir` is the function's [`Self::ir_digest`], and the
    /// function's [`pieces::Record`] is written beside its key.
    fn emit_body(
        &mut self,
        function: &nvs_ir::Function,
        ir: Option<[u8; 32]>,
        ctx: &mut codegen::Context,
    ) -> Result<cranelift_module::FuncId, CodegenError> {
        if function.is_stub() {
            return Err(CodegenError::NotLowered(function.name.to_string()));
        }
        let id = match self.functions.get(&*function.name) {
            Some(id) => *id,
            // With the call table, a function is declared when its body is first emitted.
            None => match self.names.get(&*function.name) {
                Some(index) => self.declare(*index, function)?,
                None => {
                    return Err(CodegenError::UnknownTarget {
                        caller: "<unit>".to_owned(),
                        target: function.name.to_string(),
                    });
                }
            },
        };

        ctx.func.signature = self.sigs.helper.clone();
        // Must be set per function: `Module::clear_context` resets it along
        // with the rest of the context.
        ctx.set_disasm(self.disasm.is_some());
        let mut reads = Vec::new();
        let recording = self.records.is_some() && ir.is_some();
        let result = emit::emit_function(
            self.module.module(),
            ctx,
            &mut self.fn_ctx,
            emit::UnitTables {
                sigs: &self.sigs,
                functions: &self.functions,
                names: &self.names,
                classes: &self.classes,
                statics: &self.statics,
                constants: &self.constants,
                literals: &mut self.literals,
                reads: recording.then_some(&mut reads),
                through_table: self.through_table,
            },
            function,
        );
        if let Err(error) = result {
            self.module.module().clear_context(ctx);
            return Err(error);
        }
        self.emitted += 1;
        self.collect_clif(&function.name, ctx);
        if self.keys.is_some() {
            let key = self.function_key(&mut ctx.func);
            if let Some(keys) = self.keys.as_mut() {
                keys.push((Arc::clone(&function.name), key));
            }
            if let (Some(records), Some(ir)) = (self.records.as_mut(), ir) {
                records.insert(
                    Arc::clone(&function.name),
                    pieces::Record {
                        ir,
                        key,
                        reads: reads.into(),
                    },
                );
            }
        }
        Ok(id)
    }

    /// With records kept, BLAKE3 over the target, its settings and `function`'s
    /// lowered IR as its `Debug` form prints it. The emit reads the function
    /// through nothing else, so two functions with one digest emit alike against
    /// the same declarations. The emit reads no [`nvs_diagnostics::Span`], so
    /// each one prints as `_` ([`nvs_diagnostics::with_spans_hidden`]): an edit
    /// that moves the text before a function leaves its digest as it was. A
    /// site's base line prints as `_` too (`nvs_ir::ir::SitePart`), and every
    /// line the emit bakes into the code is added after the IR
    /// ([`emit::line_is_placed`]). Under the call table a site of the
    /// function's own part bakes no line, so a line added above the function
    /// leaves its digest as it was.
    ///
    /// What it spends: one formatting of the function's IR, streamed into the
    /// hasher, so nothing is allocated for it. A stub formats nothing.
    fn ir_digest(&self, function: &nvs_ir::Function) -> Option<[u8; 32]> {
        /// A `fmt::Write` that feeds BLAKE3.
        struct Feed(blake3::Hasher);
        impl std::fmt::Write for Feed {
            fn write_str(&mut self, text: &str) -> std::fmt::Result {
                self.0.update(text.as_bytes());
                Ok(())
            }
        }
        self.records.as_ref()?;
        // A stub carries the digest its function had when it was lowered.
        if let Some(stub) = &function.stub {
            return Some(stub.ir);
        }
        let mut feed = Feed(blake3::Hasher::new());
        feed.0.update(b"nvs function ir 1\n");
        feed.0
            .update(format!("{}\n{}\n", self.isa.triple(), self.isa.flags()).as_bytes());
        for flag in self.isa.isa_flags() {
            feed.0.update(format!("{flag}\n").as_bytes());
        }
        nvs_diagnostics::with_spans_hidden(|| {
            std::fmt::Write::write_fmt(&mut feed, format_args!("{function:?}"))
        })
        .ok()?;
        for site in function.sites() {
            if !emit::line_is_placed(self.through_table, function, site) {
                feed.0.update(&site.line().to_le_bytes());
            }
        }
        Some(*feed.0.finalize().as_bytes())
    }

    /// Whether `function` keeps its key from `prior` without an emit: its IR
    /// digest `ir` is the one recorded, every read recorded gets the same
    /// answer from this unit's tables, and `reuse` says the caller holds the
    /// code under that key. When it does, the key and the record are this
    /// unit's too.
    fn kept_record(
        &mut self,
        function: &nvs_ir::Function,
        ir: Option<[u8; 32]>,
        prior: &pieces::Records,
        reuse: &dyn Fn(&str, &[u8; 32]) -> bool,
    ) -> bool {
        let Some(ir) = ir else {
            return false;
        };
        let Some(record) = prior.get(&*function.name) else {
            return false;
        };
        if record.ir != ir || !reuse(&function.name, &record.key) {
            return false;
        }
        let tables = emit::Reading::new(
            &self.functions,
            &self.names,
            &self.classes,
            &self.statics,
            &self.constants,
            false,
        );
        if !record.reads.iter().all(|read| tables.holds(read)) {
            return false;
        }
        if let Some(keys) = self.keys.as_mut() {
            keys.push((Arc::clone(&function.name), record.key));
        }
        if let Some(records) = self.records.as_mut() {
            records.insert(Arc::clone(&function.name), record.clone());
        }
        true
    }

    /// The key [`Self::emit_body`] wrote last, when the unit keys its
    /// functions.
    fn last_key(&self) -> Option<[u8; 32]> {
        self.keys
            .as_ref()
            .and_then(|keys| keys.last())
            .map(|(_, key)| *key)
    }

    /// The key of the function just emitted into `func`: BLAKE3 over the
    /// target and its settings, the optimisation level among them, then the
    /// Cranelift IR the emit wrote, then the name of each target that IR
    /// relocates against.
    ///
    /// The record of what the emit read is the IR it wrote. Every slot
    /// offset, static slot, statement number and callee is an operand or a
    /// relocation in it, so a declaration the emit read moves the key exactly
    /// when it moves the code, and no list beside the emit can forget one.
    /// Cranelift compiles the same IR to the same bytes, so two functions
    /// with one key have one machine code.
    ///
    /// A target is named so that its place in the program does not move the
    /// key: a function of the unit by its Novis name, a literal by the digest
    /// of its contents ([`emit::Literals`]), and a runtime entry, a class
    /// descriptor or a codec by its symbol. While the IR is printed, each
    /// target's entry is renumbered by its first use in this function, and
    /// then put back as it was. The environment hash is the caller's to fold
    /// in, because this crate does not know the extension set.
    ///
    /// What it spends: one printing of the function's IR and one BLAKE3 pass
    /// over it, on the compiling thread, only when keys were asked for.
    fn function_key(&mut self, func: &mut codegen::ir::Function) -> [u8; 32] {
        let module: &dyn Module = self.module.module();
        let declarations = module.declarations();
        let targets: Vec<(
            codegen::ir::UserExternalNameRef,
            codegen::ir::UserExternalName,
        )> = func
            .params
            .user_named_funcs()
            .iter()
            .map(|(reference, name)| (reference, name.clone()))
            .collect();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"nvs function key 1\n");
        hasher.update(format!("{}\n{}\n", self.isa.triple(), self.isa.flags()).as_bytes());
        for flag in self.isa.isa_flags() {
            hasher.update(format!("{flag}\n").as_bytes());
        }
        // `cranelift-module` names a function in namespace 0 and a data
        // object in namespace 1. The renumbered entries use namespaces from
        // `RENUMBERED` up, which no module uses, so no entry ever collides with
        // one not yet renumbered.
        const RENUMBERED: u32 = 0x100;
        for (local, (reference, name)) in (0_u32..).zip(&targets) {
            func.params.reset_user_func_name(
                *reference,
                codegen::ir::UserExternalName::new(RENUMBERED + name.namespace, local),
            );
        }
        hasher.update(func.to_string().as_bytes());
        for (reference, name) in &targets {
            func.params.reset_user_func_name(*reference, name.clone());
        }
        for (_, name) in &targets {
            let target = cranelift_module::ModuleRelocTarget::User {
                namespace: name.namespace,
                index: name.index,
            };
            let line = match name.namespace {
                0 => {
                    let id = cranelift_module::FuncId::from_u32(name.index);
                    self.key_names.get(&id).map_or_else(
                        || {
                            let declared = declarations.get_function_decl(id).name.clone();
                            format!("import {}", declared.unwrap_or_else(|| format!("{name}")))
                        },
                        |novis| format!("function {novis}"),
                    )
                }
                _ => self.literals.data_key_name(&target, module),
            };
            hasher.update(line.as_bytes());
            hasher.update(b"\n");
        }
        *hasher.finalize().as_bytes()
    }

    /// Defines the machine code [`compile_body`] left in `ctx` as function
    /// `id`, with its relocations, and records what a disassembly or a hash
    /// asked for. The bytes, alignment and relocations are the ones
    /// `Module::define_function` would define after compiling `ctx` itself.
    ///
    /// When the unit records pieces ([`compile_pieces`]), it records this
    /// function's piece under `key` too.
    fn define_compiled(
        &mut self,
        name: &str,
        id: cranelift_module::FuncId,
        key: Option<[u8; 32]>,
        ctx: &codegen::Context,
    ) -> Result<(), CodegenError> {
        if self.pieces.is_some() {
            let piece = pieces::piece_of(
                name,
                key.unwrap_or_default(),
                id,
                ctx,
                self.module.module(),
                &self.key_names,
                self.literals.digests.as_ref(),
            )
            .ok_or_else(|| emit::internal("a function recorded before it was compiled"))?;
            if let Some(pieces) = self.pieces.as_mut() {
                pieces.push(piece);
            }
        }
        let code = ctx
            .compiled_code()
            .ok_or_else(|| emit::internal("a function defined before it was compiled"))?;
        let relocs: Vec<cranelift_module::ModuleReloc> = code
            .buffer
            .relocs()
            .iter()
            .map(|reloc| cranelift_module::ModuleReloc::from_mach_reloc(reloc, &ctx.func, id))
            .collect();
        self.module
            .module()
            .define_function_bytes(
                id,
                u64::from(code.buffer.min_alignment),
                code.buffer.data(),
                &relocs,
            )
            .map_err(|source| CodegenError::Cranelift {
                function: name.to_owned(),
                source: Box::new(source),
            })?;
        self.collect_disasm(name, ctx);
        self.hash_compiled(ctx);
        self.entries.push((name.to_owned(), id));
        Ok(())
    }

    /// Appends the just-emitted function's Cranelift IR, if one was asked for.
    ///
    /// Called before the compile, which is what turns that IR into machine
    /// code: what this renders is the shape the emitter wrote.
    fn collect_clif(&mut self, name: &str, ctx: &codegen::Context) {
        let Some(buffer) = self.clif.as_mut() else {
            return;
        };
        buffer.push_str("; ");
        buffer.push_str(name);
        buffer.push('\n');
        buffer.push_str(&ctx.func.to_string());
        buffer.push('\n');
        // Cranelift prints an import as `fn3 = u0:17`, so each one's symbol
        // follows on a `;; fn3 = nvs_str_retain` line. A test can then check
        // which runtime entries a function calls. The doubled `;` keeps the
        // line apart from the `; <name>` head of the next function.
        let func = &ctx.func;
        for (fref, data) in func.dfg.ext_funcs.iter() {
            let codegen::ir::ExternalName::User(user) = &data.name else {
                continue;
            };
            let Some(target) = func.params.user_named_funcs().get(*user) else {
                continue;
            };
            // `cranelift-module` names a function in namespace 0 and a data
            // object in namespace 1.
            if target.namespace != 0 {
                continue;
            }
            let id = cranelift_module::FuncId::from_u32(target.index);
            let module = self.module.module();
            let decl = module.declarations().get_function_decl(id);
            buffer.push_str(";; ");
            buffer.push_str(&fref.to_string());
            buffer.push_str(" = ");
            buffer.push_str(decl.name.as_deref().unwrap_or("?"));
            buffer.push('\n');
        }
    }

    /// Feeds the just-compiled function's machine code and its relocations to
    /// [`Self::hash`], if a hash was asked for. A relocation is fed by its
    /// offset, kind, addend and the *name* of its target, so two compiles in
    /// two modules compare equal when they call the same functions.
    fn hash_compiled(&mut self, ctx: &codegen::Context) {
        let Some(hasher) = self.hash.as_mut() else {
            return;
        };
        let Some(code) = ctx.compiled_code() else {
            return;
        };
        let bytes = code.buffer.data();
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
        let params = &ctx.func.params;
        let module = self.module.module();
        let declarations = module.declarations();
        for reloc in code.buffer.relocs() {
            let target = match &reloc.target {
                codegen::RelocTarget::ExternalName(codegen::ir::ExternalName::User(user)) => {
                    let name = &params.user_named_funcs()[*user];
                    // `cranelift-module` names a function in namespace 0 and a
                    // data object in namespace 1.
                    let declared = match name.namespace {
                        0 => declarations
                            .get_function_decl(cranelift_module::FuncId::from_u32(name.index))
                            .name
                            .clone(),
                        1 => declarations
                            .get_data_decl(cranelift_module::DataId::from_u32(name.index))
                            .name
                            .as_deref()
                            .map(|name| self.literals.hashed_name(name)),
                        _ => None,
                    };
                    declared.unwrap_or_else(|| format!("{name:?}"))
                }
                other => format!("{other:?}"),
            };
            let line = format!(
                "{} {:?} {} {target}\n",
                reloc.offset, reloc.kind, reloc.addend
            );
            hasher.update(line.as_bytes());
        }
    }

    /// Appends the just-compiled function's disassembly, if one was asked for.
    ///
    /// Called between the definition and `clear_context`, which is the only
    /// window the compiled code is still attached to the context.
    fn collect_disasm(&mut self, name: &str, ctx: &codegen::Context) {
        let Some(buffer) = self.disasm.as_mut() else {
            return;
        };
        let vcode = ctx.compiled_code().and_then(|code| code.vcode.as_deref());
        buffer.push_str("; ");
        buffer.push_str(name);
        buffer.push('\n');
        match vcode {
            // Cranelift has no disassembler for every backend it can emit
            // for; saying so beats printing an empty section.
            None => buffer.push_str(";   <no disassembly available on this target>\n"),
            Some(text) => {
                buffer.push_str(text);
                if !text.ends_with('\n') {
                    buffer.push('\n');
                }
            }
        }
        buffer.push('\n');
    }
}

impl UnitBuilder<JitPages> {
    /// Finalizes the unit into callable code — the JIT's own ending, and the
    /// reason it is not on the shared impl: `finalize_definitions` resolves
    /// every relocation against an address in *this* process, which is exactly
    /// what an object file must not do.
    ///
    /// Publishing the pages is [`make_executable`]'s step, and `cranelift-jit`
    /// takes it from inside that same call out of the same implementation — so
    /// this path and the loader's are one sequence, not two, and that function
    /// is where it is stated.
    fn finish(mut self) -> Result<Unit, CodegenError> {
        self.module
            .module()
            .finalize_definitions()
            .map_err(|source| CodegenError::Cranelift {
                function: "<unit>".to_owned(),
                source: Box::new(source),
            })?;
        self.bind_method_tables();
        let entries = self
            .entries
            .iter()
            .map(|(name, id)| {
                (
                    name.clone(),
                    self.module.module().get_finalized_function(*id),
                )
            })
            .collect();
        // Every address is read, so the module's heap goes and its pages stay.
        self.module.shed();
        // The stop-site table and the mutant switch live as long as the pages
        // whose code reads them.
        self.classes.table.keep_code(Arc::new((
            self.module,
            self.debug_sites.clone(),
            self.mutant_switch.clone(),
        )));
        // Every `Core\Reflect` description, built once here and never on a
        // request: `nvs_stdlib::reflect`'s module doc.
        nvs_stdlib::build_descriptions(&mut self.classes.table);
        Ok(Unit {
            classes: std::sync::Arc::new(self.classes.table),
            functions: Functions::Jit {
                entries,
                shapes: self.shapes,
            },
            statics: self.static_defaults.into(),
            constant_arrays: Arc::clone(self.constants.recipes()),
            calls: None,
            debug_slots: self.debug_slots,
            debug_sites: self.debug_sites,
            debug_functions: self.debug_functions,
            mutant_switch: self.mutant_switch,
            extension_classes: self.extension_classes,
            copies: self.copies,
        })
    }

    /// Hands every runtime `ClassDesc` the compiled addresses of the methods
    /// its class answers — what `nvs_ir::ir::InstKind::CallVirtual` and
    /// `InstKind::NewDynamic` dispatch through.
    ///
    /// Runs only after `finalize_definitions`, because that is the first
    /// moment a compiled function has an address at all. A `(method,
    /// declaring class)` pair naming a function the unit does not define is
    /// skipped rather than being an error: the same treatment `Classes::define`
    /// gives a `conforms` entry it cannot resolve, and for the same reason —
    /// the front end has already reported whatever left it behind, and
    /// `nvs_class_method`'s fallback keeps the call correct regardless.
    fn bind_method_tables(&mut self) {
        for entry in self.classes.by_label.values() {
            // A JIT unit shares no descriptor; a shared one is never written.
            if entry.shared {
                continue;
            }
            let methods = entry
                .methods
                .iter()
                .filter_map(
                    |(method, declaring, public, protected, params, param_types)| {
                        let label = format!("{declaring}::{method}");
                        let id = self.functions.get(&label)?;
                        // The shape is recorded under the very label the address
                        // is, in the one pass that saw the function, so the two
                        // halves of a row cannot describe two different callees.
                        let shape = self.shapes.get(&label).cloned().unwrap_or_default();
                        Some(nvs_runtime::MethodRow {
                            name: Arc::clone(method),
                            code: self.module.module().get_finalized_function(*id),
                            arity: shape.arity,
                            param_tags: shape.param_tags,
                            // The AOT binder's join exactly, off the same roster.
                            param_names: Arc::clone(params),
                            param_types: Arc::clone(param_types),
                            public: *public,
                            protected: *protected,
                            // Every row here is a compiled Novis function, which
                            // owns its parameters — `nvs-stdlib` is the only
                            // producer of a native one.
                            native: false,
                            param_classes: shape.param_classes,
                            param_checks: shape.param_checks,
                            is_static: shape.is_static,
                            by_reference: shape.by_reference,
                            // The declaring class's id in this unit's table, so
                            // `Core\Reflect\MethodInfo::declaringClass` can name it.
                            declaring: self.classes.ids.get(&**declaring).copied(),
                        })
                    },
                )
                .collect();
            #[expect(
                unsafe_code,
                reason = "each address is a function this unit compiled from the declaration \
                          the row describes, and the unit owns the code and the table \
                          together"
            )]
            unsafe {
                self.classes.table.set_methods(entry.id, methods);
            }
            // The accessors, on the AOT binder's terms exactly — the label a
            // hook's function was compiled under is the label the roster
            // carries, so nothing is assembled here.
            let hooks = entry
                .hooks
                .iter()
                .filter_map(|(property, label, set)| {
                    let id = self.functions.get(label)?;
                    Some(nvs_runtime::HookRow {
                        property: property.clone(),
                        set: *set,
                        code: self.module.module().get_finalized_function(*id),
                    })
                })
                .collect();
            #[expect(
                unsafe_code,
                reason = "each address is a function this unit compiled from the declaration \
                          the row describes, and the unit owns the code and the table \
                          together"
            )]
            unsafe {
                self.classes.table.set_hooks(entry.id, hooks);
            }
        }
    }
}

impl Signatures {
    /// Every signature this unit calls through, built from whichever `Module`
    /// is finalizing it — `make_signature` only asks the target's own calling
    /// convention, so the answers are the same either way.
    fn new(module: &dyn Module) -> Self {
        let ptr = types::I64;

        let mut helper = module.make_signature();
        helper.params.push(AbiParam::new(ptr)); // ctx
        helper.params.push(AbiParam::new(ptr)); // args
        helper.params.push(AbiParam::new(ptr)); // out
        helper.returns.push(AbiParam::new(types::I32)); // status

        let mut helper_variadic = module.make_signature();
        helper_variadic.params.push(AbiParam::new(ptr)); // ctx
        helper_variadic.params.push(AbiParam::new(ptr)); // args
        helper_variadic.params.push(AbiParam::new(ptr)); // argc
        helper_variadic.params.push(AbiParam::new(ptr)); // out
        helper_variadic.returns.push(AbiParam::new(types::I32)); // status

        let mut safepoint = module.make_signature();
        safepoint.params.push(AbiParam::new(ptr));
        safepoint.returns.push(AbiParam::new(types::I32));

        let mut debug_site = module.make_signature();
        debug_site.params.push(AbiParam::new(ptr));
        debug_site.returns.push(AbiParam::new(types::I32));

        let mut debug_return = module.make_signature();
        debug_return.params.push(AbiParam::new(ptr));
        debug_return.params.push(AbiParam::new(ptr)); // out
        debug_return.params.push(AbiParam::new(types::I32)); // secret

        let mut debug_throw = module.make_signature();
        debug_throw.params.push(AbiParam::new(ptr));
        debug_throw.params.push(AbiParam::new(types::I32)); // status
        debug_throw.returns.push(AbiParam::new(types::I32));

        let mut stack_check = module.make_signature();
        stack_check.params.push(AbiParam::new(ptr));
        stack_check.params.push(AbiParam::new(types::I64));
        stack_check.returns.push(AbiParam::new(types::I32));

        let mut deprecated = module.make_signature();
        deprecated.params.push(AbiParam::new(ptr));
        for _ in 0..4 {
            deprecated.params.push(AbiParam::new(types::I64));
        }
        deprecated.returns.push(AbiParam::new(types::I32));

        let mut probe = module.make_signature();
        probe.params.push(AbiParam::new(ptr));
        probe.params.push(AbiParam::new(types::I32));

        let mut probe_call = module.make_signature();
        probe_call.params.push(AbiParam::new(ptr));
        probe_call.params.push(AbiParam::new(ptr));
        probe_call.params.push(AbiParam::new(ptr));

        let mut probe_call_exit = probe_call.clone();
        probe_call_exit.params.push(AbiParam::new(types::I32));

        let mut trace_push_line = probe_call.clone();
        trace_push_line.params.push(AbiParam::new(types::I64));
        trace_push_line.params.push(AbiParam::new(types::I32));

        let mut copy_count = module.make_signature();
        copy_count.params.push(AbiParam::new(ptr)); // ctx
        copy_count.params.push(AbiParam::new(types::I32)); // site
        copy_count.params.push(AbiParam::new(types::I32)); // kind
        copy_count.params.push(AbiParam::new(ptr)); // before
        copy_count.params.push(AbiParam::new(ptr)); // after

        let mut revoke = module.make_signature();
        revoke.params.push(AbiParam::new(ptr)); // object
        revoke.params.push(AbiParam::new(ptr)); // site
        let mut is_revoked = module.make_signature();
        is_revoked.params.push(AbiParam::new(ptr)); // object
        is_revoked.returns.push(AbiParam::new(types::I8));
        let mut throw_revoked = module.make_signature();
        throw_revoked.params.push(AbiParam::new(ptr)); // ctx
        throw_revoked.params.push(AbiParam::new(ptr)); // object
        throw_revoked.params.push(AbiParam::new(ptr)); // site
        throw_revoked.returns.push(AbiParam::new(types::I32));

        let mut str_concat = module.make_signature();
        str_concat.params.push(AbiParam::new(ptr));
        str_concat.params.push(AbiParam::new(ptr));
        str_concat.returns.push(AbiParam::new(ptr));
        let mut str_append_parts = module.make_signature();
        str_append_parts.params.push(AbiParam::new(ptr)); // target
        str_append_parts.params.push(AbiParam::new(ptr)); // parts
        str_append_parts.params.push(AbiParam::new(ptr)); // count
        str_append_parts.returns.push(AbiParam::new(ptr));

        let mut ptr_eq = module.make_signature();
        ptr_eq.params.push(AbiParam::new(ptr));
        ptr_eq.params.push(AbiParam::new(ptr));
        ptr_eq.returns.push(AbiParam::new(types::I8));

        let mut array_constant = module.make_signature();
        array_constant.params.push(AbiParam::new(ptr));
        array_constant.params.push(AbiParam::new(types::I64));
        array_constant.returns.push(AbiParam::new(ptr));

        let mut float_pow = module.make_signature();
        float_pow.params.push(AbiParam::new(types::F64));
        float_pow.params.push(AbiParam::new(types::F64));
        float_pow.returns.push(AbiParam::new(types::F64));

        let mut refcount = module.make_signature();
        refcount.params.push(AbiParam::new(ptr));

        let mut value_refcount = module.make_signature();
        value_refcount.params.push(AbiParam::new(types::I64));
        value_refcount.params.push(AbiParam::new(types::I64));

        let mut ptr_to_ptr = module.make_signature();
        ptr_to_ptr.params.push(AbiParam::new(ptr));
        ptr_to_ptr.returns.push(AbiParam::new(ptr));

        let mut raise = module.make_signature();
        raise.params.push(AbiParam::new(ptr)); // ctx
        raise.params.push(AbiParam::new(ptr)); // the exception object
        raise.params.push(AbiParam::new(ptr)); // the throw site's carrier, or zero

        let mut raise_new = module.make_signature();
        raise_new.params.push(AbiParam::new(ptr)); // ctx
        raise_new.params.push(AbiParam::new(ptr)); // class descriptor
        raise_new.params.push(AbiParam::new(ptr)); // message bytes
        raise_new.params.push(AbiParam::new(ptr)); // message length
        raise_new.params.push(AbiParam::new(ptr)); // the raise's own carrier, or zero

        let mut raise_site = module.make_signature();
        raise_site.params.push(AbiParam::new(ptr)); // ctx
        raise_site.params.push(AbiParam::new(ptr)); // the failing statement's carrier, or zero

        let mut class_test = module.make_signature();
        class_test.params.push(AbiParam::new(ptr)); // object
        class_test.params.push(AbiParam::new(ptr)); // class descriptor
        class_test.returns.push(AbiParam::new(types::I8));

        let mut class_method = module.make_signature();
        class_method.params.push(AbiParam::new(ptr)); // class descriptor
        class_method.params.push(AbiParam::new(ptr)); // method name bytes
        class_method.params.push(AbiParam::new(ptr)); // method name length
        class_method.params.push(AbiParam::new(ptr)); // fallback address
        class_method.returns.push(AbiParam::new(ptr));

        let mut slot_get = module.make_signature();
        slot_get.params.push(AbiParam::new(ptr)); // ctx
        slot_get.params.push(AbiParam::new(ptr)); // receiver, by address
        slot_get.params.push(AbiParam::new(ptr)); // field name bytes
        slot_get.params.push(AbiParam::new(ptr)); // field name length
        slot_get.params.push(AbiParam::new(types::I64)); // slot hint
        slot_get.params.push(AbiParam::new(ptr)); // out
        slot_get.returns.push(AbiParam::new(types::I32));

        let mut slot_probe = module.make_signature();
        slot_probe.params.push(AbiParam::new(ptr)); // receiver, by address
        slot_probe.params.push(AbiParam::new(ptr)); // field name bytes
        slot_probe.params.push(AbiParam::new(ptr)); // field name length
        slot_probe.params.push(AbiParam::new(types::I64)); // slot hint
        slot_probe.returns.push(AbiParam::new(types::I8));

        let mut slot_set = module.make_signature();
        slot_set.params.push(AbiParam::new(ptr)); // ctx
        slot_set.params.push(AbiParam::new(ptr)); // receiver, by address
        slot_set.params.push(AbiParam::new(ptr)); // field name bytes
        slot_set.params.push(AbiParam::new(ptr)); // field name length
        slot_set.params.push(AbiParam::new(types::I64)); // slot hint
        slot_set.params.push(AbiParam::new(types::I8)); // erased
        slot_set.params.push(AbiParam::new(ptr)); // value
        slot_set.params.push(AbiParam::new(ptr)); // out
        slot_set.returns.push(AbiParam::new(types::I32));

        let mut key_get = module.make_signature();
        key_get.params.push(AbiParam::new(ptr)); // ctx
        key_get.params.push(AbiParam::new(ptr)); // receiver, by address
        key_get.params.push(AbiParam::new(ptr)); // key, by address
        key_get.params.push(AbiParam::new(ptr)); // out
        key_get.returns.push(AbiParam::new(types::I32));

        let mut key_set = module.make_signature();
        key_set.params.push(AbiParam::new(ptr)); // ctx
        key_set.params.push(AbiParam::new(ptr)); // receiver, by address
        key_set.params.push(AbiParam::new(ptr)); // key, by address
        key_set.params.push(AbiParam::new(ptr)); // value, by address
        key_set.params.push(AbiParam::new(ptr)); // out
        key_set.returns.push(AbiParam::new(types::I32));

        let mut array_new = module.make_signature();
        array_new.returns.push(AbiParam::new(ptr));

        let mut array_set = module.make_signature();
        array_set.params.push(AbiParam::new(ptr)); // array
        array_set.params.push(AbiParam::new(ptr)); // key
        array_set.params.push(AbiParam::new(ptr)); // value
        array_set.returns.push(AbiParam::new(ptr));

        // Spelled out rather than cloned from the key-taking one: the middle
        // parameter is an `i64` index in the Rust signature, and only happens
        // to share `ptr`'s machine type on every target this crate builds for.
        let mut array_set_index = module.make_signature();
        array_set_index.params.push(AbiParam::new(ptr)); // array
        array_set_index.params.push(AbiParam::new(types::I64)); // index
        array_set_index.params.push(AbiParam::new(ptr)); // value
        array_set_index.returns.push(AbiParam::new(ptr));

        let mut array_append = module.make_signature();
        array_append.params.push(AbiParam::new(ptr)); // ctx
        array_append.params.push(AbiParam::new(ptr)); // array
        array_append.params.push(AbiParam::new(ptr)); // value
        array_append.params.push(AbiParam::new(ptr)); // out
        array_append.returns.push(AbiParam::new(types::I32));

        let mut array_spread = module.make_signature();
        array_spread.params.push(AbiParam::new(ptr)); // ctx
        array_spread.params.push(AbiParam::new(ptr)); // array
        array_spread.params.push(AbiParam::new(ptr)); // subject
        array_spread.params.push(AbiParam::new(ptr)); // out
        array_spread.returns.push(AbiParam::new(types::I32));

        let mut array_unset = module.make_signature();
        array_unset.params.push(AbiParam::new(ptr)); // array
        array_unset.params.push(AbiParam::new(ptr)); // key
        array_unset.returns.push(AbiParam::new(ptr));

        let mut array_next_slot = module.make_signature();
        array_next_slot.params.push(AbiParam::new(ptr)); // array
        array_next_slot.params.push(AbiParam::new(types::I64)); // from
        array_next_slot.returns.push(AbiParam::new(types::I64));

        let mut array_key_at = module.make_signature();
        array_key_at.params.push(AbiParam::new(ptr)); // array
        array_key_at.params.push(AbiParam::new(types::I64)); // slot
        array_key_at.returns.push(AbiParam::new(ptr));

        let mut array_value_at = module.make_signature();
        array_value_at.params.push(AbiParam::new(ptr)); // array
        array_value_at.params.push(AbiParam::new(types::I64)); // slot
        array_value_at.params.push(AbiParam::new(ptr)); // out

        Self {
            helper,
            helper_variadic,
            safepoint,
            debug_site,
            debug_return,
            debug_throw,
            stack_check,
            deprecated,
            probe,
            probe_call,
            probe_call_exit,
            trace_push_line,
            copy_count,
            revoke,
            is_revoked,
            throw_revoked,
            str_concat,
            str_append_parts,
            ptr_eq,
            array_constant,
            float_pow,
            refcount,
            value_refcount,
            ptr_to_ptr,
            raise,
            raise_new,
            raise_site,
            class_test,
            class_method,
            slot_get,
            slot_probe,
            slot_set,
            key_get,
            key_set,
            array_new,
            array_set,
            array_set_index,
            array_append,
            array_spread,
            array_unset,
            array_next_slot,
            array_key_at,
            array_value_at,
        }
    }
}

/// The name this backend gives the function at `index` in
/// `nvs_ir::Program::functions`.
///
/// The one home of that spelling, and every caller of it is deliberate:
/// [`UnitBuilder::compile_all`] declares every function under it, and
/// [`Descriptors::of`] derives it again from the same walk over the same
/// program so a loader can ask a placed payload for a method's address. Both
/// ends index the very `nvs_ir::Program` a warm hit's front end just lowered
/// (`rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`), so the index they hand in is the same one.
/// The per-file artifact cache places stored pieces by Novis name and answers
/// [`Placed::address_of`] under this name, so it is `pub`.
#[must_use]
pub fn function_symbol(index: usize, label: &str) -> String {
    // `index` only disambiguates the symbol name: an Novis function name is not
    // a valid symbol (`<script>` is the first counter-example), and two classes
    // may declare the same method name.
    format!("nvs{index}_{}", sanitize(label))
}

/// Whether `symbol` is the name this backend gave the function `label`.
///
/// A function is emitted as `nvs<index>_<sanitize(label)>` — the index only
/// because [`sanitize`] can collide, and it is handed out by the walk over
/// `nvs_ir::Program::functions` rather than by anything a reader of the file
/// holds. So a loader cannot *derive* a function's symbol name the way
/// [`class_desc_symbol`] lets it derive a descriptor's; it can only recognise
/// one, which is what this answers, and it is `pub` for exactly the reason that
/// one is: the object backend's loader lives in another crate and a name two
/// crates must spell identically is a function one of them exports.
///
/// `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header` names `nvs_ir::lower::ENTRY_SCRIPT_LABEL` as the label the
/// entry frame carries, and that is the only `label` any caller outside this
/// crate has a reason to ask about.
#[must_use]
pub fn is_function_symbol(symbol: &str, label: &str) -> bool {
    let Some(rest) = symbol.strip_prefix("nvs") else {
        return false;
    };
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return false;
    }
    rest[digits..]
        .strip_prefix('_')
        .is_some_and(|tail| tail == sanitize(label))
}

/// The symbol name a class descriptor's address is relocated against.
///
/// **This is a mangling scheme, unlike [`sanitize`]**, and it has to be: both
/// ends of the relocation derive the name from the label alone — the emitter
/// declaring the import, and whoever resolves it, which under `JITModule` is
/// [`UnitBuilder::compile_all`]'s table and under an object backend is the loader
/// reading the file in another process. There is no index to disambiguate
/// with, so two different labels must never collide. `sanitize` would collide
/// `Foo\Bar` with `Foo_Bar`; escaping every non-alphanumeric byte as `_xx`
/// cannot, because an escape's introducer is itself escaped.
///
/// It is `pub` for that second end. The loader `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable` describes is in
/// another crate, and a name two crates must spell identically is a function
/// one of them exports rather than a rule both restate — a second
/// implementation of this loop is a mangling scheme that agrees with this one
/// only until someone edits one of them.
pub fn class_desc_symbol(label: &str) -> String {
    mangled("nvs_class_desc_", label)
}

/// The symbol a debug unit's stop sites relocate against: the base of its
/// [`nvs_runtime::SiteTable`]. Only the JIT resolves it, because a debug unit
/// is never written to the artifact cache.
pub(crate) const DEBUG_SITES_SYMBOL: &str = "nvs_debug_sites";

/// The symbol a mutation run's schema relocates its `MutantOn` tests against:
/// the address of its [`Unit::set_active_mutant`] word. Only the JIT resolves
/// it, because a schema is never written to the artifact cache.
pub(crate) const MUTANT_SWITCH_SYMBOL: &str = "nvs_mutant_switch";

/// Every `Core` class descriptor a unit may relocate against, under
/// [`class_desc_symbol`]'s name and at the address this process leaked it at.
///
/// A hole-free `` html`…` `` folds to a `Core\Html\Markup` constant in the
/// unit's own data section (`rule:core-classes/html-template`), and the class
/// word of that constant is a relocation like any other — but against a
/// descriptor `nvs_stdlib` owns for the whole process rather than one this unit
/// built, so [`Classes`] holds no row for it and the symbol is an import the
/// unit never defines. Both ends that resolve a descriptor read this:
/// [`UnitBuilder::new`]'s symbol table, and [`Descriptors::resolve`], which is
/// what a warm cache hit relocates a stored payload against.
fn core_desc_symbols() -> impl Iterator<Item = (String, *const u8)> {
    nvs_stdlib::class_descriptors()
        .into_iter()
        .map(|(label, desc)| (class_desc_symbol(label), desc.cast::<u8>()))
}

/// The symbol name an inline shape's `nvs_runtime::ShapeCodec` address is
/// relocated against — [`class_desc_symbol`]'s twin for the contract a call
/// site carries beside the descriptor, and mangled by the same scheme for the
/// same reason: both ends of the relocation derive the name from the key alone.
///
/// The key is `nvs_ir::ir::ShapeCodec::key`, which renders the contract itself,
/// so two units that wrote the same shape mint the same symbol and one that
/// wrote `{ n: string }` where another wrote `{ n: int }` cannot collide with it.
#[must_use]
pub fn shape_codec_symbol(key: &str) -> String {
    mangled("nvs_shape_codec_", key)
}

/// What every table slot symbol starts with ([`table_slot_symbol`]).
pub const TABLE_SLOT_PREFIX: &str = "nvs_slot_";

/// The symbol code placed per source file relocates against to find `symbol`'s slot in the
/// program version's call table ([`compile_pieces_placed`]). The placer writes the slot's byte
/// offset into the table as the relocation's value, and keeps one slot per name for every
/// version of a program, so the code that reads it is the same in every version. `symbol` is a
/// class descriptor's, a wire contract's or a base number's symbol, each of which starts with
/// `nvs_`.
#[must_use]
pub fn table_slot_symbol(symbol: &str) -> String {
    format!("{TABLE_SLOT_PREFIX}{symbol}")
}

/// [`table_slot_symbol`] for the function the program names `name`: the slot holds its
/// address. Mangled as [`class_desc_symbol`] is, so it never starts with `nvs_slot_nvs_`.
#[must_use]
pub fn table_function_symbol(name: &str) -> String {
    mangled(TABLE_FUNCTION_PREFIX, name)
}

/// `f` given [`table_function_symbol`]`(name)`, spelled into a buffer this thread reuses, so a
/// lookup by that name allocates nothing after the first.
pub fn with_table_function_symbol<T>(name: &str, f: impl FnOnce(&str) -> T) -> T {
    thread_local! {
        static BUFFER: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    BUFFER.with(|buffer| {
        // A reentrant call gets a buffer of its own, never a panic.
        let Ok(mut buffer) = buffer.try_borrow_mut() else {
            return f(&table_function_symbol(name));
        };
        buffer.clear();
        mangle_into(&mut buffer, TABLE_FUNCTION_PREFIX, name);
        f(&buffer)
    })
}

/// What every [`table_function_symbol`] starts with, and no [`table_slot_symbol`] does.
pub const TABLE_FUNCTION_PREFIX: &str = "nvs_slot_fn_";

/// The symbol code placed per source file relocates against for the base line of the function
/// the program names `name` (`nvs_ir::ir::Function::first_line`). The loader gives the line as
/// the symbol's value, so a site's line is the relocation's value plus the site's offset, and
/// neither the code's bytes nor its key carry the line. Declined: a call-table slot for the base
/// line, which needed every site blob reader to take the context and an add at each record.
#[must_use]
pub fn line_symbol(name: &str) -> String {
    mangled("nvs_line_", name)
}

/// What every [`line_symbol`] starts with.
pub const LINE_SYMBOL_PREFIX: &str = "nvs_line_";

/// `prefix` followed by `label` with every non-alphanumeric byte escaped as
/// `_xx` — the one mangling scheme, shared by the two symbol families that need
/// a name both ends of a relocation can derive. [`class_desc_symbol`]'s docs
/// own why an escape rather than [`sanitize`].
fn mangled(prefix: &str, label: &str) -> String {
    let mut out = String::new();
    mangle_into(&mut out, prefix, label);
    out
}

/// The label [`mangled`] wrote after its prefix as `mangled`, or `None` where `mangled` is not
/// a spelling [`mangled`] writes.
fn unmangled(mangled: &str) -> Option<String> {
    let hex = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(mangled.len());
    let mut bytes = mangled.bytes();
    while let Some(byte) = bytes.next() {
        if byte.is_ascii_alphanumeric() {
            out.push(byte);
        } else if byte == b'_' {
            let decoded = hex(bytes.next()?)? << 4 | hex(bytes.next()?)?;
            if decoded.is_ascii_alphanumeric() {
                return None;
            }
            out.push(decoded);
        } else {
            return None;
        }
    }
    String::from_utf8(out).ok()
}

/// [`mangled`], appended to `out`.
fn mangle_into(out: &mut String, prefix: &str, label: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push_str(prefix);
    for byte in label.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(char::from(byte));
        } else {
            out.push('_');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0xf)]));
        }
    }
}

/// Reduces an Novis function name to something a linker symbol may contain.
///
/// Not a mangling scheme: [`UnitBuilder::compile_function`]'s index already supplies
/// uniqueness, so this only has to keep the name readable in a disassembly.
fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list a cache key folds in has every flag the code of this host is compiled under, with
    /// its value. So a feature a new version of the code generator starts to use is in the key.
    #[test]
    fn the_host_flags_are_those_the_code_is_compiled_under() {
        let isa = host_isa(OptLevel::Speed).expect("a host the code generator supports");
        let flags = host_flags();
        let listed: Vec<&str> = flags.split(' ').collect();
        let used: Vec<String> = isa.isa_flags().iter().map(ToString::to_string).collect();
        assert!(!used.is_empty(), "this host has flags of its own");
        assert_eq!(listed, used);
    }
    use cranelift_module::FuncOrDataId;
    use nvs_diagnostics::{Diagnostics, SourceMap};
    use nvs_ir::Ty;
    use nvs_ir::lower::FN_PARAM_TAG_ANY;

    /// A base symbol is resolved by decoding its function's name, so the decode must give
    /// back every name the mangling wrote, and nothing for a spelling it never writes.
    #[test]
    fn unmangled_reverses_mangled() {
        for name in [
            "main",
            "App\\Blog::render",
            "Café::ünïcode",
            "a_b",
            "x$1",
            "",
        ] {
            let symbol = mangled("nvs_base_stmt_", name);
            let rest = symbol
                .strip_prefix("nvs_base_stmt_")
                .expect("the prefix is written first");
            assert_eq!(unmangled(rest).as_deref(), Some(name), "{symbol}");
        }
        assert_eq!(
            unmangled("_41"),
            None,
            "an escaped letter is not a spelling `mangled` writes"
        );
        assert_eq!(unmangled("_4"), None, "an escape needs two digits");
        assert_eq!(unmangled("_4G"), None, "an escape is lowercase hex");
    }

    /// The whole front end over `source`, lowered but not compiled.
    ///
    /// `tests/common/mod.rs` has the same helper for the end-to-end binaries.
    /// This copy exists because the tests below assert on [`UnitBuilder`]'s *private*
    /// tables — what the module declared, and what a symbol resolves to — and
    /// nothing outside this file can reach those.
    fn lower(source: &str) -> Program {
        let mut map = SourceMap::new();
        let id = map.add("test.nvs", source);
        let src = map.file(id);

        let mut diags = Diagnostics::new();
        let stmts = nvs_syntax::parse_file(src, &mut diags);
        let module = nvs_hir::resolve_file(&stmts, src, &mut diags);
        let mut interner = nvs_types::TypeInterner::new();
        let mut exprs = nvs_types::ExprTypeTable::new();
        let files = [nvs_types::ProgramFile { src, stmts: &stmts }];
        let enums =
            nvs_types::check_program(&files, &module, &mut interner, &mut exprs, &mut diags);
        assert!(
            !diags.has_errors(),
            "the fixture does not type-check: {:?}",
            diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
        );

        let layouts = nvs_types::build_class_layouts(&files, &module.graph);
        nvs_ir::lower::lower_file(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            &stmts,
            src,
            &exprs,
            &interner,
            &enums,
            &layouts,
        )
    }

    /// A helper reads its own arity and is told no count. So a call of a
    /// runtime helper or of a `Core` member that has one argument fewer, or
    /// one more, does not compile, and the call as it was lowered does.
    #[test]
    fn a_helper_call_with_another_number_of_arguments_does_not_compile() {
        use nvs_ir::ir::InstKind;

        let source = "<?nvs\nfloat $x = 1.5;\necho $x as string, Core\\Str::repeat(\"a\", 3);\n";
        compile(&lower(source)).expect("the lowered calls have their helpers' arity");

        for core in [false, true] {
            for longer in [false, true] {
                let mut program = lower(source);
                let blocks = program
                    .functions
                    .iter_mut()
                    .flat_map(|function| &mut function.blocks);
                let mut changed = 0;
                for block in blocks {
                    let mut insts = block.insts.to_vec();
                    for inst in &mut insts {
                        let args = match &mut inst.kind {
                            InstKind::HelperCall { args, .. } if !core => args,
                            InstKind::CoreCall { args, .. } if core => args,
                            _ => continue,
                        };
                        let count = args.len();
                        *args = if longer {
                            args.iter().copied().chain([args[0]]).collect()
                        } else {
                            args.iter().copied().take(count - 1).collect()
                        };
                        changed += 1;
                    }
                    block.insts = insts.into();
                }
                assert!(changed > 0, "the program has both kinds of call");
                let refused = compile(&program)
                    .expect_err("a call with another count does not compile")
                    .to_string();
                assert!(refused.contains("and the helper reads"), "{refused}");
            }
        }
    }

    /// `rule:core-classes/html-template`'s folded constant names a descriptor no
    /// unit builds, so the two ends that resolve one both answer for it out of
    /// [`core_desc_symbols`]: a unit declaring no class at all still resolves
    /// the carrier, and [`Classes::desc`] is the door that stays shut.
    #[test]
    fn the_markup_carrier_resolves_for_a_unit_that_declares_no_class() {
        let name = class_desc_symbol(nvs_runtime::CARRIER_HTML_MARKUP);
        let published = core_desc_symbols()
            .find(|(symbol, _)| *symbol == name)
            .expect("the carrier's descriptor is published")
            .1;
        assert!(!published.is_null());

        let program = lower("<?nvs\nint $x = 1;\n");
        assert_eq!(Descriptors::of(&program).resolve(&name), Some(published));
        assert!(
            Classes::build(
                &program.classes,
                &program.shape_codecs,
                &program.enums,
                &pieces::Layouts::default()
            )
            .desc(nvs_runtime::CARRIER_HTML_MARKUP)
            .is_none(),
            "the unit's own table answers for the carrier, so the import is not one"
        );
    }

    /// Every value the checker folds a class constant or a payload field to
    /// reaches the descriptor as a value, and none of them as `Opaque`. A
    /// `class<T>` constant is a link to `T`'s own descriptor in the same table.
    // covers: Core\Reflect\ClassInfo::constant
    // covers: Core\Reflect\AttributeInfo::fields
    #[test]
    fn every_folded_constant_has_a_constant_value() {
        let program = lower(
            "<?nvs
namespace App;

enum Mode: int {
    Fast = 1,
    Slow = 2,
}

class Limits {
    public const int MAX = 9;
    public const array<int> ROWS = [1, 2];
}

class Target {}

class Holder {
    public const int LIMIT = Limits::MAX;
    public const Mode MODE = Mode::Slow;
    public const array<int> TABLE = Limits::ROWS;
    public const uint BIG = 3;
    public const decimal VAT = 0.19;
    public const class<Target> KIND = Target::class;
}

attribute Plan on class { mode: Mode, limit: int, target: string, steps: array<int>, extra: { on: bool } }

#[Plan(mode: Mode::Fast, limit: Limits::MAX, target: Target::class, steps: [1, 2], extra: { on: true })]
class Job {}
",
        );
        let classes = Classes::build(
            &program.classes,
            &program.shape_codecs,
            &program.enums,
            &pieces::Layouts::default(),
        );
        let table = &classes.table;
        let holder = table
            .desc_of("App\\Holder")
            .expect("Holder has a descriptor");
        let target = table
            .desc_of("App\\Target")
            .expect("Target has a descriptor");
        let value = |name: &str| {
            holder
                .constants()
                .iter()
                .find(|c| c.name == name)
                .unwrap_or_else(|| panic!("Holder declares {name}"))
                .value
                .clone()
        };
        use nvs_runtime::ConstantValue as V;
        #[expect(unsafe_code, reason = "the table outlives every address of this test")]
        let class_addr = |desc: &nvs_runtime::ClassDesc| unsafe {
            nvs_runtime::ClassAddr::of(std::ptr::from_ref(desc))
        };
        assert_eq!(value("LIMIT"), V::Int(9));
        assert_eq!(value("MODE"), V::EnumInt(2));
        assert_eq!(
            value("TABLE"),
            V::Array(vec![
                ("0".to_owned(), V::Int(1)),
                ("1".to_owned(), V::Int(2))
            ])
        );
        assert_eq!(value("BIG"), V::Uint(3));
        assert!(matches!(value("VAT"), V::Decimal(_)), "VAT is a decimal");
        assert_eq!(value("KIND"), V::Class(class_addr(target)));

        let job = table.desc_of("App\\Job").expect("Job has a descriptor");
        let [plan] = job.attributes() else {
            panic!("Job has one attribute");
        };
        let fields: Vec<_> = plan.fields.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(fields, ["mode", "limit", "target", "steps", "extra"]);
        assert!(
            plan.fields.iter().all(|(_, value)| *value != V::Opaque),
            "every payload field has a value: {:?}",
            plan.fields
        );
        // The program writes no `{ on: … }` literal, so the class is the one
        // `nvs-ir` registers for the payload.
        let shape = table
            .desc_of("$shape{on}")
            .expect("the payload's anonymous object has a class");
        assert_eq!(
            plan.fields[4].1,
            V::Object(class_addr(shape), vec![("on".to_owned(), V::Bool(true))])
        );
    }

    /// `Gate::less` with `op` as its comparison. `before` is written on the
    /// class's own line, ahead of it, so a test can put other functions before
    /// the method and keep its line numbers, which its backtrace data holds.
    fn gate(before: &str, op: &str) -> Program {
        lower(&format!(
            "<?nvs
{before}class Gate {{
    public static function less(int $a, int $b): bool {{
        if ($a {op} $b) {{
            echo \"less\";
        }}
        return $a {op} $b;
    }}
}}
echo Gate::less(1, 2);
"
        ))
    }

    fn code_hash(program: &Program) -> [u8; 32] {
        function_code_hash(program, "Gate::less")
            .expect("the function compiles")
            .expect("the program has `Gate::less`")
    }

    /// `rule:testing/mutation-testing`'s equivalence test: one function
    /// compiled alone gives one hash, with or without other functions and
    /// their statements before it in the program.
    #[test]
    fn a_function_compiled_alone_gives_the_same_bytes_twice() {
        let first = gate("", "<");
        assert_eq!(code_hash(&first), code_hash(&first));
        let moved = gate(
            "class Before { public static function run(int $n): int { if ($n > 0) { echo \"x\"; } return $n; } } echo Before::run(3); ",
            "<",
        );
        assert_eq!(
            code_hash(&first),
            code_hash(&moved),
            "functions before this one do not change its code"
        );
        assert_eq!(
            function_code_hash(&first, "Gate::missing").ok().flatten(),
            None
        );
    }

    /// Hashed in one call after another function that uses the same string,
    /// a function gives the hash it gives alone: its literals are named from
    /// 0 and none is shared with the function before it.
    #[test]
    fn functions_hashed_together_give_the_hashes_each_gives_alone() {
        let moved = gate(
            "class Before { public static function run(int $n): int { if ($n > 0) { echo \"less\"; } return $n; } } echo Before::run(3); ",
            "<",
        );
        let together = function_code_hashes(&moved, &["Before::run", "Gate::less", "Gate::gone"])
            .expect("the functions compile");
        assert_eq!(
            together,
            vec![
                function_code_hash(&moved, "Before::run").expect("the function compiles"),
                Some(code_hash(&gate("", "<"))),
                None,
            ]
        );
    }

    /// A function's key names each literal by its contents, never by its
    /// number. `Gate::less` reuses the `"less"` that `Before::run` defined
    /// first, or defines its own when `Before::run` prints `"more"`, and its
    /// key is the same both times. `Before::run`'s key follows its string,
    /// and a changed comparison moves `Gate::less`'s.
    #[test]
    fn a_key_names_a_literal_by_its_contents() {
        let key = |program: &Program, name: &str| {
            function_keys(program)
                .expect("the functions emit")
                .into_iter()
                .find(|(function, _)| **function == *name)
                .map(|(_, key)| key)
                .expect("the program has the function")
        };
        let before = |text: &str, op: &str| {
            gate(
                &format!(
                    "class Before {{ public static function run(int $n): int {{ if ($n > 0) {{ echo \"{text}\"; }} return $n; }} }} echo Before::run(3); "
                ),
                op,
            )
        };
        let shared = before("less", "<");
        let own = before("more", "<");
        assert_eq!(key(&shared, "Gate::less"), key(&shared, "Gate::less"));
        assert_eq!(key(&shared, "Gate::less"), key(&own, "Gate::less"));
        assert_ne!(key(&shared, "Before::run"), key(&own, "Before::run"));
        assert_ne!(
            key(&shared, "Gate::less"),
            key(&before("less", "<="), "Gate::less")
        );
    }

    /// The other half: a changed comparison compiles to other bytes, so the
    /// hash tells a real mutant from the original.
    #[test]
    fn a_function_with_a_changed_comparison_gives_different_bytes() {
        assert_ne!(code_hash(&gate("", "<")), code_hash(&gate("", "<=")));
        assert_ne!(code_hash(&gate("", "<")), code_hash(&gate("", ">")));
    }

    /// A poll's status goes through the one status check, which needs an
    /// error edge. A lowering that dropped the entry poll's edge would let a
    /// stop leave the frame without releasing its arguments
    /// (`rule:errors/stack-depth`), so the unit does not compile.
    #[test]
    fn codegen_refuses_a_poll_with_no_error_edge() {
        let mut program = lower(
            "<?nvs
class Holder {
    public static function take(string $s): string {
        return $s . \"!\";
    }
}
echo Holder::take(\"a\");
",
        );
        let take = program
            .functions
            .iter_mut()
            .find(|f| &*f.name == "Holder::take")
            .expect("the fixture lowers `Holder::take`");
        let entry = take.entry;
        let block = take
            .blocks
            .iter()
            .position(|b| b.id == entry)
            .expect("`Holder::take` has its entry block");
        let poll = take.blocks[block]
            .insts
            .iter()
            .position(|inst| matches!(inst.kind, nvs_ir::ir::InstKind::Safepoint))
            .expect("`Holder::take` polls at its entry");
        take.edit_inst((block, poll), |poll| {
            assert!(
                poll.on_error.is_some(),
                "the lowering gave the poll an edge"
            );
            poll.on_error = None;
        });

        let mut jit = UnitBuilder::new(None).expect("this host has a Cranelift backend");
        let err = jit
            .compile_all(&program)
            .expect_err("a poll with no error edge compiled");
        assert!(
            format!("{err:?}").contains("no error edge"),
            "the unit failed for another reason: {err:?}"
        );
    }

    /// Compiles `source` and hands back the JIT with its tables intact —
    /// stopping short of [`UnitBuilder::finish`], which consumes them.
    fn compiled(source: &str) -> UnitBuilder<JitPages> {
        let program = lower(source);
        let mut jit = UnitBuilder::new(None).expect("this host has a Cranelift backend");
        jit.compile_all(&program).expect("the fixture compiles");
        jit
    }

    /// Asserts that `label`'s descriptor reached the code as a relocation, and
    /// that the relocation resolves to the address the table holds.
    ///
    /// The first half is the property: an **imported** symbol is one this unit
    /// declared and did not define, so every use of it leaves a relocation
    /// record — which is the whole of what `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`'s object payload needs
    /// and the whole of what an `iconst` immediate destroys. The second is the
    /// promise that comes with it: under `JITModule` the record resolves to
    /// the very address the table holds, so nothing on the hot path pays for
    /// the indirection.
    fn assert_relocated(jit: &mut UnitBuilder<JitPages>, label: &str) {
        let name = class_desc_symbol(label);
        let module = jit.module.module();
        let declarations = module.declarations();
        let Some(FuncOrDataId::Data(id)) = declarations.get_name(&name) else {
            panic!("no code relocated against `{name}`, so `{label}`'s address was baked in");
        };
        assert_eq!(
            declarations.get_data_decl(id).linkage,
            Linkage::Import,
            "`{name}` is defined by this unit, so its uses carry no relocation"
        );

        let published = jit
            .desc_symbols
            .as_ref()
            .expect("a JIT unit publishes its symbols")
            .lock();
        let expected = jit
            .classes
            .desc(label)
            .expect("the unit declares the class")
            .expose_provenance();
        assert_eq!(
            published.get(&name).copied(),
            Some(expected),
            "`{name}` does not resolve to `{label}`'s descriptor, so the JIT path moved"
        );
    }

    #[test]
    fn two_class_labels_never_share_a_descriptor_symbol() {
        // Both ends of the relocation derive the name from the label and
        // nothing else, so a collision is not a readability problem: it is one
        // class resolving to another's descriptor. `sanitize` collides these
        // two; the escape does not, and the escaped `_` is why.
        assert_eq!(class_desc_symbol("Foo\\Bar"), "nvs_class_desc_Foo_5cBar");
        assert_eq!(class_desc_symbol("Foo_Bar"), "nvs_class_desc_Foo_5fBar");
        assert_eq!(class_desc_symbol("Point"), "nvs_class_desc_Point");
    }

    #[test]
    fn the_entry_frame_s_symbol_is_recognised_and_no_other_is() {
        // `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable`'s loader finds the frame to enter by walking the symbol
        // table, because the index in the name is the emitter's and not
        // derivable. What it must not do is accept a *helper* the payload leaves
        // undefined, or the frame of some other function whose sanitized name
        // happens to start the same way.
        let entry = nvs_ir::lower::ENTRY_SCRIPT_LABEL;
        assert!(is_function_symbol(
            &format!("nvs0_{}", sanitize(entry)),
            entry
        ));
        assert!(is_function_symbol(
            &format!("nvs17_{}", sanitize(entry)),
            entry
        ));
        assert!(!is_function_symbol("nvs_echo_str", entry));
        assert!(!is_function_symbol(&class_desc_symbol("Point"), entry));
        assert!(!is_function_symbol("nvs0_Widget__g", entry));
        assert!(is_function_symbol("nvs0_Widget__g", "Widget::g"));
    }

    #[test]
    fn a_class_descriptor_address_is_a_relocation_not_an_immediate() {
        let mut jit = compiled(
            "<?nvs
class Point {
    public int $x = 1;
}

var $p = new Point();
echo $p->x;
",
        );
        assert_relocated(&mut jit, "Point");
    }

    #[test]
    fn a_class_test_target_is_a_relocation_not_an_immediate() {
        // `Circle` is never constructed here, so the class test is the only
        // lowering that could have asked for its descriptor: the import below
        // is that site's relocation and no other's.
        let mut jit = compiled(
            "<?nvs
class Shape {
    public int $sides = 0;
}

class Circle extends Shape {
}

var $s = new Shape();
if ($s is Circle) { echo \"circle\"; }
",
        );
        assert_relocated(&mut jit, "Circle");
    }

    /// The programs both backends are asked for, one per lowering family a
    /// [`Module`] gets a say in: a descriptor address, a class test, a
    /// statically resolved call, a string literal's data object, a branch and a
    /// loop. Those are the sites where an object file needs a relocation and a
    /// JIT needs an address, so they are where two walks would first disagree.
    const BOTH_BACKENDS: &[(&str, &str)] = &[
        (
            "a class, its field and its method",
            "<?nvs
class Point {
    public int $x = 1;

    public function shifted(int $by): int {
        return $this->x + $by;
    }
}

var $p = new Point();
echo $p->shifted(2);
",
        ),
        (
            "a class test against a class never constructed",
            "<?nvs
class Shape {
    public int $sides = 0;
}

class Circle extends Shape {
}

var $s = new Shape();
if ($s is Circle) { echo \"circle\"; }
",
        ),
        (
            "a statically resolved call and a string literal",
            "<?nvs
class Tag {
    public static function of(int $n): string {
        return \"tag\";
    }
}

echo Tag::of(3);
",
        ),
        (
            "a branch inside a loop",
            "<?nvs
var $total = 0;
var $i = 0;
while ($i < 10) {
    if ($i > 4) {
        $total = $total + $i;
    }
    $i = $i + 1;
}
echo $total;
",
        ),
    ];

    /// `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`'s keystone: the object backend is a second [`Module`] behind
    /// the one lowering walk, so every program the JIT emits, it emits too.
    ///
    /// A failure here is not "the object file came out wrong". It is that the
    /// two products no longer come from the same walk, which is the one thing
    /// the goal's standing decision forbids outright — a second lowering is a
    /// second semantics.
    #[test]
    fn the_object_module_emits_every_program_the_jit_module_does() {
        for (what, source) in BOTH_BACKENDS {
            let program = lower(source);

            let mut jit = UnitBuilder::new(None).expect("this host has a Cranelift backend");
            jit.compile_all(&program)
                .unwrap_or_else(|err| panic!("the JIT does not emit {what}: {err}"));

            let object = compile_object(&program)
                .unwrap_or_else(|err| panic!("the object module does not emit {what}: {err}"));
            assert!(
                object.len() > 64,
                "the object module answered {} bytes for {what}, which is no unit at all",
                object.len()
            );
        }
    }

    /// Every symbol a module was asked to declare, in one comparable form:
    /// what it is, the name it carries into a linker, and its linkage.
    ///
    /// This is the whole of what a `Module` is told by the walk, which is why
    /// comparing it compares the walks rather than the products — two backends
    /// that were handed the same declarations in the same order ran the same
    /// code to produce them.
    fn declared(module: &dyn Module) -> Vec<String> {
        let decls = module.declarations();
        let mut out: Vec<String> = decls
            .get_functions()
            .map(|(id, decl)| format!("fn {} {:?}", decl.linkage_name(id), decl.linkage))
            .chain(
                decls
                    .get_data_objects()
                    .map(|(id, decl)| format!("data {} {:?}", decl.linkage_name(id), decl.linkage)),
            )
            .collect();
        out.sort();
        out
    }

    /// The other half of the keystone: not just that both backends *finish*,
    /// but that they were told the same thing on the way there.
    ///
    /// Their machine code cannot be compared — the JIT's holds this process's
    /// addresses where the object's holds zeroes and a relocation — and
    /// comparing it would be the wrong claim anyway. What must match is the walk's own output: every function and
    /// every literal, under the same name and the same linkage, in one shared
    /// pass over [`BOTH_BACKENDS`].
    #[test]
    fn the_two_modules_answer_the_same_for_every_lowering_fixture() {
        for (what, source) in BOTH_BACKENDS {
            let program = lower(source);

            let mut jit = UnitBuilder::new(None).expect("this host has a Cranelift backend");
            jit.compile_all(&program)
                .expect("the JIT emits the fixture");
            let mut object = UnitBuilder::for_object().expect("this host has a Cranelift backend");
            object
                .compile_all(&program)
                .expect("the object module emits the fixture");

            assert_eq!(
                declared(jit.module.module()),
                declared(&object.module),
                "the two modules were handed different declarations for {what}, so one walk \
                 has become two"
            );
        }
    }

    /// A call to a function this unit defines reaches the code as a relocation
    /// against the callee's symbol, not as a baked address.
    ///
    /// Under `JITModule` it always is — `func_addr` against a `FuncId` is a
    /// relocation whichever module finalizes it — so the claim is only
    /// *readable* on the object product, where the relocation table survives
    /// finalization. That is what this reads: a `nvs_class_desc_*` import proves
    /// nothing about a call, and a call site is the other half of what `rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`
    /// 's loader has to place.
    #[test]
    fn a_statically_resolved_call_target_is_a_relocation_not_an_immediate() {
        use object::{Object, ObjectSection, ObjectSymbol};

        let program = lower(
            "<?nvs
class Tag {
    public static function of(int $n): string {
        return \"tag\";
    }
}

echo Tag::of(3);
",
        );
        let mut unit = UnitBuilder::for_object().expect("this host has a Cranelift backend");
        unit.compile_all(&program).expect("the fixture compiles");
        let id = *unit
            .functions
            .get("Tag::of")
            .expect("the unit defines the callee");
        let callee = unit
            .module
            .declarations()
            .get_function_decl(id)
            .linkage_name(id)
            .into_owned();
        let bytes = unit.finish_object().expect("the object is written");

        let file = object::File::parse(&*bytes).expect("cranelift wrote a readable object");
        // Mach-O prefixes every linker-visible name with `_` and ELF and COFF do not, so a
        // relocation names the callee in the object format's spelling rather than in the one
        // `linkage_name` hands back. Deriving what to look for from the object's own format is
        // what keeps this a claim about the *symbol* on every host.
        let wanted = match file.format() {
            object::BinaryFormat::MachO => format!("_{callee}"),
            _ => callee,
        };
        let mut targets = Vec::new();
        for section in file.sections() {
            for (_, reloc) in section.relocations() {
                if let object::RelocationTarget::Symbol(index) = reloc.target()
                    && let Ok(symbol) = file.symbol_by_index(index)
                    && let Ok(name) = symbol.name()
                {
                    targets.push(name.to_owned());
                }
            }
        }
        assert!(
            targets.contains(&wanted),
            "nothing in the object relocates against `{wanted}`, so the call to it was baked \
             in as an address this process alone could use. Relocations found: {targets:?}"
        );
    }

    /// The row a descriptor carries describes what a **call site** writes, and
    /// `nvs_ir::ir::Function::params` describes what the *callee* declares —
    /// the two differ by the implicit receiver in slot 0, and [`MethodShape`]
    /// is the one place that difference is taken. Getting it wrong is not a
    /// wrong count but a shifted one: every nibble would then judge the
    /// argument beside the one it describes, which is the security hole the
    /// word exists to close, arrived at from inside the compiler.
    #[test]
    fn a_method_shape_subtracts_the_receiver_and_packs_the_rest() {
        // `$this`, then `string`, then `int` — nibbles 5 and 2 (`param_tag_nibble`).
        let shape = MethodShape::of(&[Ty::Object, Ty::Str, Ty::Int]);
        assert_eq!(shape.arity, 2);
        assert_eq!(shape.param_tags, 0x25);

        // A `mixed` parameter is the one nibble that is not a tag.
        let tagged = MethodShape::of(&[Ty::Object, Ty::Tagged]);
        assert_eq!(tagged.arity, 1);
        assert_eq!(tagged.param_tags, u64::from(FN_PARAM_TAG_ANY));

        // A receiver and nothing else, and a frame with no receiver at all —
        // a script body — both answer zero rather than underflowing.
        assert_eq!(MethodShape::of(&[Ty::Object]).arity, 0);
        assert_eq!(MethodShape::of(&[]).arity, 0);
        assert_eq!(MethodShape::of(&[]).param_tags, 0);
    }

    /// What `nvs-cli`'s unit cache publishes has to be shareable, or "compile
    /// exactly once" becomes "compile once per core" — see [`Unit`]'s own
    /// function table for why the two auto traits are sound there.
    ///
    /// A compile-time assertion: removing either impl stops this building
    /// rather than leaving a green test over a cache that quietly split.
    #[test]
    fn a_unit_crosses_a_core_boundary_behind_an_arc() {
        const fn crosses<T: Send + Sync>() {}
        crosses::<Unit>();
        crosses::<std::sync::Arc<Unit>>();
        // The loader's half is bounded by the trait rather than vouched for,
        // so a `Placed` implementation that is not shareable fails at *its*
        // definition and not here.
        crosses::<Box<dyn Placed>>();
        // The JIT's half is vouched for, and this is the one clause of that
        // argument a dependency can take away: the pages' `Send` rests on the
        // last handle being able to drop a `JITModule` on any core. `Sync` is
        // deliberately not asserted — the module memoizes symbol lookups
        // through a `RefCell`, and the argument is that nothing can reach it.
        const fn sends<T: Send>() {}
        sends::<JITModule>();
    }

    /// How many `call` instructions in `text`, which [`clif`] printed, call
    /// `symbol`, summed over every function.
    fn calls_to(text: &str, symbol: &str) -> usize {
        text.split("\n; ")
            .map(|section| {
                let suffix = format!(" = {symbol}");
                section
                    .lines()
                    .filter_map(|line| line.strip_prefix(";; ")?.strip_suffix(suffix.as_str()))
                    .map(|fref| {
                        let call = format!("call {fref}(");
                        section.lines().filter(|line| line.contains(&call)).count()
                    })
                    .sum::<usize>()
            })
            .sum()
    }

    /// A truthiness test of an `int`, a `uint` or a `float` calls nothing. A
    /// widening converts inline and calls its helper only outside the range,
    /// once per site, and a constant in range calls nothing at all
    /// (`rule:testing/perf-two-mechanisms`: the count is the check).
    #[test]
    fn a_known_scalar_test_and_widening_call_no_helper() {
        let text = clif(&lower(
            "<?nvs
class Scalars {
    public static function truthy(int $i, uint $u, float $f): bool {
        if ($i) { return true; }
        if ($u) { return true; }
        if ($f) { return true; }
        return false;
    }
    public static function widen(int $i, uint $u): float {
        uint $a = $i as uint;
        int $b = $u as int;
        float $c = $i as float;
        float $d = $u as float;
        return $c + $d;
    }
    public static function constant(): float {
        return 7 as float;
    }
}
echo Scalars::truthy(1, 2, 3.0) ? \"y\" : \"n\";
echo Scalars::widen(1, 2);
echo Scalars::constant();
",
        ))
        .expect("the fixture compiles");

        for truthy in ["nvs_int_truthy", "nvs_uint_truthy", "nvs_float_truthy"] {
            assert_eq!(
                calls_to(&text, truthy),
                0,
                "a scalar test called `{truthy}`"
            );
        }
        for widening in [
            "nvs_int_to_uint",
            "nvs_uint_to_int",
            "nvs_int_to_float",
            "nvs_uint_to_float",
        ] {
            assert_eq!(
                calls_to(&text, widening),
                1,
                "`{widening}` is not the slow path of exactly one site"
            );
        }
        assert!(
            text.contains("fcvt_from_sint") && text.contains("fcvt_from_uint"),
            "a widening to `float` did not convert inline:\n{text}"
        );
    }

    /// A loop that copies a string, an array and an object, each made before
    /// it, into a second variable `rows` times. Each copy is a retain, and the
    /// copy it replaces is a release that leaves the count at one.
    #[cfg(debug_assertions)]
    fn shared_rows(rows: u32) -> String {
        format!(
            r#"<?nvs
class Box {{
    public int $n = 1;
}}
int $k = 7;
string $s = "row {{$k}}";
array<int> $a = [$k, $k];
Box $o = new Box();
var $i = 0;
int $total = 0;
string $t = "";
array<int> $b = [];
Box $p = new Box();
while ($i < {rows}) {{
    $t = $s;
    $b = $a;
    $p = $o;
    $total = $total + $b[0] + $p->n;
    $i = $i + 1;
}}
echo $t;
echo $total;
"#
        )
    }

    /// How many typed refcount helpers the run of `source` enters, and what
    /// it printed. Compilation happens outside the window.
    #[cfg(debug_assertions)]
    fn refcount_calls_of_run(source: &str) -> (usize, String) {
        let unit = compile(&lower(source)).expect("the fixture compiles");
        let mut ctx = nvs_runtime::Ctx::buffered();
        unit.install_in(&mut ctx);
        let entry = unit.script().expect("the script frame was compiled");
        let before = nvs_runtime::budget::refcount_calls();
        entry.call(&mut ctx).expect("the script ran to completion");
        let calls = nvs_runtime::budget::refcount_calls() - before;
        let out = ctx.take_buffered_output().expect("a buffered context");
        (calls, String::from_utf8_lossy(&out).into_owned())
    }

    /// A release that leaves a string's, an array's or an object's count
    /// above zero is inline, so a loop of them enters no refcount helper. The
    /// helper stays the slow path of each release site, and the run prints
    /// what the values held (`rule:testing/perf-two-mechanisms`: the count is
    /// the check).
    #[cfg(debug_assertions)]
    #[test]
    fn a_release_that_frees_nothing_calls_no_helper() {
        let text = clif(&lower(&shared_rows(1))).expect("the fixture compiles");
        for release in ["nvs_str_release", "nvs_array_release", "nvs_object_release"] {
            assert!(
                calls_to(&text, release) > 0,
                "no release site keeps `{release}` as its slow path"
            );
        }

        let (small, small_out) = refcount_calls_of_run(&shared_rows(2_000));
        let (large, large_out) = refcount_calls_of_run(&shared_rows(4_000));
        assert_eq!(small_out, "row 716000");
        assert_eq!(large_out, "row 732000");
        assert_eq!(
            small, large,
            "2,000 rows entered a refcount helper {small} times and 4,000 rows {large} times"
        );
    }

    /// Compiles a small program that stops at the failpoint after its first
    /// function, on one code-generation thread and then on four, and checks
    /// the unit's pages are counted while it is built and freed once the
    /// compile has ended.
    fn stops_and_unmaps(stop: failpoint::Stop) {
        for threads in [1, 4] {
            pool::with_compile_threads(threads, || stops_and_unmaps_on(stop));
        }
    }

    fn stops_and_unmaps_on(stop: failpoint::Stop) {
        let program = lower(
            "<?nvs\nclass Pair {\n    public static function a(): int {\n        return 1;\n    }\n    public static function b(): int {\n        return 2;\n    }\n}\necho Pair::a() + Pair::b();\n",
        );
        let before = failpoint::MAPPED_HERE.with(std::cell::Cell::get);
        failpoint::SEEN.with(|seen| seen.set(None));
        failpoint::STOP.with(|s| s.set(Some(stop)));
        let ended =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compile(&program).map(drop)));
        failpoint::STOP.with(|s| s.set(None));
        match (stop, &ended) {
            (failpoint::Stop::Error, Ok(Err(CodegenError::Internal(_))))
            | (failpoint::Stop::Panic, Err(_)) => {}
            _ => panic!("the compile did not stop at the failpoint: {ended:?}"),
        }
        assert_eq!(
            failpoint::SEEN.with(std::cell::Cell::get),
            Some(before + 1),
            "the unit's pages are counted from the moment they are mapped"
        );
        assert_eq!(
            failpoint::MAPPED_HERE.with(std::cell::Cell::get),
            before,
            "the stopped compile left its pages mapped"
        );
    }

    #[test]
    fn a_unit_whose_codegen_fails_unmaps_its_pages() {
        stops_and_unmaps(failpoint::Stop::Error);
    }

    #[test]
    fn a_unit_whose_codegen_panics_unmaps_its_pages() {
        stops_and_unmaps(failpoint::Stop::Panic);
    }
}
