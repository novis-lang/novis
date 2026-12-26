//! Lowers one already-checked method body to a [`crate::ir::Function`] — see
//! the crate's own module docs for which statement and expression shapes are
//! covered, and why this trusts its input rather than re-checking it.
//!
//! # Layout
//!
//! One `impl Lowering` split across this directory, which Rust allows for an
//! inherent impl inside a single crate. Each module's methods are
//! `pub(crate)`, reaching exactly as far as `lower/` and no further. The split
//! is for collision surface: `for`, `switch`, `match`, `$fn(...)` and `rule:classes/no-traits`'s
//! `by`-delegation all land here, and two sessions adding two of them should
//! not conflict.
//!
//! | module | holds |
//! |---|---|
//! | this one | the [`Lowering`] struct, the `lower_*` entry points, the `emit_*` primitives, the refcount helpers, and the declared-type lowering |
//! | [`stmt`] | statement dispatch, assignment, `unset` |
//! | [`expr`] | expression dispatch, conversions, truthiness, short-circuiting operators |
//! | [`control`] | `if`, `while`, both `foreach` shapes, `break`/`continue`, the env merge |
//! | [`exception`] | `throw`, `try`/`catch`, the landing blocks, the synthesized `Throwable` constructor |
//! | [`generator`] | `rule:iteration/generators`'s state machine — the frame, the spills, the synthesized methods |
//! | [`call`] | argument ownership, options-bag flattening, an `inout $x` argument staged and written back |
//! | [`checked`] | the checked build's type test after each typed read, behind [`check_types`] |
//! | [`anon_fn`] | `rule:types/anonymous-function`'s anonymous functions, method references and their captured-environment class |
//! | [`mutate`] | `rule:testing/mutation-testing`'s mutants: the survey of every site, and the one change an armed lowering makes |
//! | [`reuse`] | a reload's link of the unchanged files' stubs with the files lowered again |
//!
//! # Control flow (`if`/`while`)
//!
//! [`Lowering`] builds a function's basic blocks incrementally: at any point
//! there is exactly one "current" block still open (not yet given a
//! [`Terminator`]), threaded through the recursive lowering calls as
//! `cur: &mut BlockId`. Lowering a plain statement appends to that block;
//! lowering `if`/`while` seals it with a [`Terminator::Branch`] and hands
//! back a new current block — the merge point (`if`) or the loop's exit
//! (`while`) — for whatever comes next. Every block created along the way is
//! guaranteed to eventually get sealed: either by a `return` inside it, by an
//! explicit `Jump` back to a merge/loop point once its own statements are
//! lowered, or, for the one block still open when the whole method body is
//! done, by [`lower_method`]'s own fallback `return;`.
//!
//! `if`'s join and `while`'s loop-header join are each a single, hand-rolled
//! two-predecessor (or, for a loop header, pre-loop/back-edge) SSA merge —
//! not a general dominance-based phi-placement algorithm, since a structured
//! `if`/`while` only ever has that one shape of join point. A local that
//! keeps the same [`ValueId`] on every incoming edge needs no phi at all
//! (SSA value numbering falls out for free, same as the straight-line
//! slice); one that differs gets a fresh [`crate::ir::InstKind::Phi`] in the
//! join block. Only a local already bound *before* the `if`/`while` can ever
//! need a phi — a name that is missing from some incoming environment (e.g.
//! declared only inside one branch) never reaches the merge, because
//! `nvs_types::check_program` already required it to be definitely assigned
//! on every path before this slice's input is trusted; using it after would
//! already have been rejected there. Such a name still owes a *release* on
//! the edges that do bind it, which is why the merge walks the union of every
//! incoming environment's names rather than the first one's — a local
//! declared inside a `try` body is bound on the landing edges taken after its
//! declaration and not on the ones taken before it, in either order.
//!
//! A `while` loop's header phis are seeded before the body is lowered (their
//! back-edge incoming value isn't known yet) and patched afterwards once the
//! body's exit environment is known — see [`Lowering::lower_while`]. Which
//! locals need a header phi at all is decided by a syntactic pre-scan
//! ([`Lowering::collect_reassigned_locals`]), not a second type-check: it
//! only has to be a safe *over-approximation* of "might be reassigned",
//! since a spurious phi is merely redundant, never wrong.
//!
//! [`Lowering::emit_safepoint`] emits a [`crate::ir::InstKind::Safepoint`]
//! at function entry, after the last parameter ([`lower_method`]), and on a
//! `while`'s actual back edge (the last thing appended to the body block
//! before it jumps to the header). Each poll has the frame's landing block as
//! its error edge.

use nvs_diagnostics::{SourceFile, Span, code};
use nvs_syntax::ast::{
    AnonObjectField, ArrayItem, AssignOp, BinaryOp, Block, CallArgs, CatchArm, CatchClause,
    ClassMemberKind, DestructureElement, DestructureTarget, Expr, ExprKind, FnBody, FnExpr,
    ForInit, ForeachBinding, ForeachBindingTy, IncDecOp, MatchArm, MemberName, MethodMember,
    Modifier, NamespaceDecl, NewTarget, SpawnOption, SpawnOptionKey, Stmt, StmtKind, StringPart,
    SwitchCase, TestOperand, Type, TypeAtom, TypeKind, UnaryOp as AstUnaryOp,
};
use nvs_types::EnumTable;
use nvs_types::expr_table::{
    ArgSlot, ChangeCall, ChangeEquality, ExprInfo, ExprTypeTable, ForeachDrive, ObserverCalls,
    ResolvedCall,
};
use nvs_types::layout::ClassLayoutTable;
use nvs_types::ty::{Ty as CheckedTy, TypeId, TypeInterner};
use std::borrow::Cow;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ids::{BlockId, EdgeId, IdGen, ValueId};
use crate::ir::{
    AbsentKey, BasicBlock, BinOp, ConcatPart, Function, Helper, Inst, InstKind, PartKind, Prepared,
    SlotCheck, Terminator, TestedClass, UnOp,
};
use crate::ty::{EnumRepr, Ty};
use crate::{span_text, strip_sigil};

/// Panics because a shape the front end already refuses reached lowering
/// anyway, naming the diagnostic that refuses it.
///
/// `guarded_by!(code::E_ELEMENT_WRITE_ROOT_NOT_A_PLACE, "…")` panics as
/// `E0700: …`. The code comes first so that a backtrace names the guarantee
/// before the sentence describing it, and the message takes `format!`
/// arguments like any other panic.
///
/// **The spelling is the claim.** A plain `panic!` naming a shape says the gap
/// is open: `bun nv holes` counts it and `crates/nvs-ir/tests/refusals.rs`
/// ratchets the total down, so it is owed a lowering or a diagnostic. This
/// macro says the opposite — the shape never arrives, because the code it
/// names refuses it where it is written. That test holds the claim to a
/// conformance case expecting the code, so the guarantee is checked rather
/// than asserted. The crate's own § *Known gaps* preamble contrasts the two.
macro_rules! guarded_by {
    ($code:expr, $($message:tt)+) => {
        panic!("{}: {}", $code.as_str(), format_args!($($message)+))
    };
}

// One `impl Lowering` split across this directory — see each module's own
// header. Rust allows that for an inherent impl inside one crate; the methods
// there are `pub(crate)`, which reaches exactly as far as `lower/` and no
// further.
pub(crate) mod anon_fn;
pub(crate) mod by_file;
pub(crate) mod call;
pub(crate) mod checked;
pub(crate) mod control;
pub(crate) mod convert;
pub(crate) mod exception;
pub(crate) mod expr;
pub(crate) mod generator;
pub(crate) mod mutate;
pub(crate) mod operand;
pub(crate) mod operator;
pub(crate) mod reuse;
pub(crate) mod stmt;

pub use by_file::{Warned, warnings_by_file};
pub use reuse::{Reusable, lower_program_reusing};

// `call`, `control`, `expr` and `stmt` only add methods to the one
// `impl Lowering` below, so they export nothing to import. The ones named
// here also carry free items this module and its siblings call.
pub use self::checked::{check_types, is_checking_types};
pub use self::mutate::{
    Mutant, Mutated, Operator, lower_fixed, lower_mutant, lower_schema, mutants,
};
pub use self::operand::OperandSite;
pub(crate) use self::operand::{Later, OperandOwner};
use self::{anon_fn::*, call::delegation_forward, exception::*, generator::*};

/// A local's current SSA binding: which value it holds, and at what
/// representation type.
///
/// A name is a shared string, so a clone of an environment, which every
/// branch and loop makes, copies no name. [`Bind::bind`] rebinds a name
/// already bound in place, so an assignment to a known local allocates
/// nothing, and a new key comes from the thread's pool of names
/// ([`local_name`]). **Cost:** a 16-byte count header per distinct name a
/// thread binds, in place of none.
type Env = FxHashMap<Rc<str>, (ValueId, Ty)>;

thread_local! {
    /// The refcounted locals [`Lowering::release_all_locals`] releases, sorted by name. It
    /// is empty between calls and keeps its room, so a thread allocates it once.
    ///
    /// **What it spends:** per thread that lowers, one pointer and one id per refcounted
    /// local of the largest exit it lowered.
    static RELEASE_ORDER: std::cell::RefCell<Vec<(Rc<str>, ValueId)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// How many freed environments [`Lowering::fork_env`] may reuse at once.
const ENV_POOL: usize = 8;
/// The most locals a kept environment may have room for.
const ENV_ROOM: usize = 256;

thread_local! {
    /// Empty environments earlier functions freed, with their room kept. A function's
    /// lowering takes them at its start and gives them back at [`Lowering::finish`], so its
    /// first branch copies into one instead of allocating a new map.
    ///
    /// **What it spends:** at most [`ENV_POOL`] maps of room for at most [`ENV_ROOM`]
    /// locals each, per thread that lowers: at most 2,048 empty entries of a name and a
    /// value.
    static ENV_MAPS: std::cell::RefCell<Vec<Env>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The thread's kept environments, for a function's lowering to fork into.
fn pooled_envs() -> Vec<Env> {
    ENV_MAPS.with(|maps| std::mem::take(&mut *maps.borrow_mut()))
}

/// Gives a finished function's kept environments back to [`ENV_MAPS`].
fn give_back_envs(mut envs: Vec<Env>) {
    ENV_MAPS.with(|maps| {
        let mut maps = maps.borrow_mut();
        if maps.is_empty() {
            *maps = envs;
            return;
        }
        let room = ENV_POOL.saturating_sub(maps.len());
        maps.extend(envs.drain(..).take(room));
    });
}

/// A local's binding after a join: its value on every edge, or a phi of them,
/// or `None` when the join drops it.
type Joined = Option<(ValueId, Ty)>;

/// Binds a local in an [`Env`] by its text.
trait Bind {
    /// Binds `name` to `value`, making a key only for a name not yet bound.
    fn bind(&mut self, name: &str, value: (ValueId, Ty));
}

impl Bind for Env {
    fn bind(&mut self, name: &str, value: (ValueId, Ty)) {
        if let Some(slot) = self.get_mut(name) {
            *slot = value;
        } else {
            self.insert(local_name(name), value);
        }
    }
}

thread_local! {
    /// The local names earlier binds on this thread made. A name bound again, in
    /// another branch or another function, shares the key made first: `this`, a
    /// common parameter, a loop's `foreach#0$cursor`.
    ///
    /// **What it spends:** at most [`NAME_POOL`] names of at most [`NAME_POOL_LEN`]
    /// bytes each, per thread that lowers: about 100 KB at most. A name past either
    /// limit gets a key of its own, as before.
    static LOCAL_NAMES: std::cell::RefCell<FxHashSet<Rc<str>>> =
        std::cell::RefCell::new(FxHashSet::default());
}

/// The most names [`LOCAL_NAMES`] keeps.
const NAME_POOL: usize = 1024;
/// The longest name [`LOCAL_NAMES`] keeps, in bytes.
const NAME_POOL_LEN: usize = 64;

/// A key for the local `name`: the pooled one when an earlier bind made it.
fn local_name(name: &str) -> Rc<str> {
    if name.len() > NAME_POOL_LEN {
        return Rc::from(name);
    }
    LOCAL_NAMES.with(|pool| {
        let mut pool = pool.borrow_mut();
        if let Some(kept) = pool.get(name) {
            return Rc::clone(kept);
        }
        let made: Rc<str> = Rc::from(name);
        if pool.len() < NAME_POOL {
            pool.insert(Rc::clone(&made));
        }
        made
    })
}

/// An environment one edge brings to a join: owned, or shared with the edges
/// beside it that carry the same bindings.
pub(crate) trait EdgeEnv {
    /// The bindings this edge carries.
    fn env(&self) -> &Env;
    /// The bindings as an owned map, copied only while another edge shares them.
    fn into_env(self) -> Env;
    /// Whether [`Self::into_env`] returns the map with no copy.
    fn owns_its_map(&self) -> bool;
    /// The map, when no other edge shares it, so a join can keep its room.
    fn into_owned(self) -> Option<Env>;
}

impl EdgeEnv for Env {
    fn env(&self) -> &Env {
        self
    }
    fn into_env(self) -> Env {
        self
    }
    fn owns_its_map(&self) -> bool {
        true
    }
    fn into_owned(self) -> Option<Env> {
        Some(self)
    }
}

impl EdgeEnv for Rc<Env> {
    fn env(&self) -> &Env {
        self
    }
    fn into_env(self) -> Env {
        Rc::unwrap_or_clone(self)
    }
    fn owns_its_map(&self) -> bool {
        Rc::strong_count(self) == 1
    }
    fn into_owned(self) -> Option<Env> {
        Rc::into_inner(self)
    }
}

/// One block while its function is lowered: its id, its instructions so far,
/// and its terminator once it is sealed.
struct Building {
    id: BlockId,
    insts: Vec<Inst>,
    term: Option<Terminator>,
}

thread_local! {
    /// Empty instruction lists that earlier functions built in, with their room kept. A new
    /// block takes one, so its list does not grow from nothing again, and [`give_back_list`]
    /// returns it once [`Lowering::finish`] has moved its instructions into the function's list.
    ///
    /// **What it spends:** at most [`POOL_LISTS`] lists of at most [`POOL_LIST_ROOM`]
    /// instructions each, per thread that lowers: about 1.2 MB at most, and far less for
    /// a program of small functions.
    static INST_LISTS: std::cell::RefCell<Vec<Vec<Inst>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The most empty lists [`INST_LISTS`] keeps.
const POOL_LISTS: usize = 128;
/// The most room a list [`INST_LISTS`] keeps may have, in instructions.
const POOL_LIST_ROOM: usize = 64;

/// An empty list for a new block: one an earlier block gave back, or a new one with no room.
fn pooled_list() -> Vec<Inst> {
    INST_LISTS
        .with(|lists| lists.borrow_mut().pop())
        .unwrap_or_default()
}

/// Gives an emptied block's list back to [`INST_LISTS`], if it has room and is not too large
/// to keep.
fn give_back_list(building: Vec<Inst>) {
    if building.capacity() == 0 || building.capacity() > POOL_LIST_ROOM {
        return;
    }
    INST_LISTS.with(|lists| {
        let mut lists = lists.borrow_mut();
        if lists.len() < POOL_LISTS {
            lists.push(building);
        }
    });
}

thread_local! {
    /// Empty block lists that earlier functions built in, with their room kept, so a new
    /// function's blocks do not grow from nothing again. [`Lowering::finish`] gives each back.
    ///
    /// **What it spends:** at most [`POOL_BLOCK_LISTS`] lists of at most
    /// [`POOL_BLOCK_ROOM`] blocks of at most 200 bytes each, per thread that lowers: under
    /// 200 KB.
    static BLOCK_LISTS: std::cell::RefCell<Vec<Vec<Building>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The most empty lists [`BLOCK_LISTS`] keeps: one per function being lowered at once.
const POOL_BLOCK_LISTS: usize = 8;
/// The most room a list [`BLOCK_LISTS`] keeps may have, in blocks.
const POOL_BLOCK_ROOM: usize = 128;
const _: () = assert!(std::mem::size_of::<Building>() <= 200);

/// An empty block list for a new function: one an earlier function gave back, or a new one.
fn pooled_blocks() -> Vec<Building> {
    BLOCK_LISTS
        .with(|lists| lists.borrow_mut().pop())
        .unwrap_or_default()
}

/// Gives an emptied block list back to [`BLOCK_LISTS`], if it is not too large to keep.
fn give_back_blocks(list: Vec<Building>) {
    debug_assert!(list.is_empty(), "a block list goes back empty");
    if list.capacity() == 0 || list.capacity() > POOL_BLOCK_ROOM {
        return;
    }
    BLOCK_LISTS.with(|lists| {
        let mut lists = lists.borrow_mut();
        if lists.len() < POOL_BLOCK_LISTS {
            lists.push(list);
        }
    });
}

/// A function's emptied instruction list, in its `Arc`, and its emptied block list.
type FunctionLists = (Vec<std::sync::Arc<Vec<Inst>>>, Vec<Vec<BasicBlock>>);

thread_local! {
    /// The emptied lists of functions a pass of the check lowered and freed
    /// ([`give_back_part`]), each with its room kept. [`Lowering::finish`] fills the smallest
    /// one that fits, so a function's instructions, its `Arc` and its blocks make no new
    /// allocation. A function finished from one keeps that room until it is freed.
    ///
    /// **What it spends:** at most [`POOL_FUNCTIONS`] instruction lists of at most
    /// [`POOL_FUNCTION_ROOM`] instructions of 144 bytes, and as many block lists of at most
    /// [`POOL_BLOCK_ROOM`] blocks, per thread that lowers: about 1.5 MB at most. Only the
    /// check's per-file passes give lists back, so a thread that never checks keeps none.
    static FUNCTION_LISTS: std::cell::RefCell<FunctionLists> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

/// The most lists of each kind [`FUNCTION_LISTS`] keeps.
const POOL_FUNCTIONS: usize = 16;
/// The most room an instruction list [`FUNCTION_LISTS`] keeps may have, in instructions.
const POOL_FUNCTION_ROOM: usize = 512;

/// The position in `rooms` of the least room of at least `needed`, else of the most room.
fn best_fit(rooms: impl Iterator<Item = usize>, needed: usize) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (at, room) in rooms.enumerate() {
        let better = match best {
            None => true,
            Some((_, kept)) if kept >= needed => room >= needed && room < kept,
            Some((_, kept)) => room > kept,
        };
        if better {
            best = Some((at, room));
        }
    }
    best.map(|(at, _)| at)
}

/// An empty instruction list in its own `Arc`, with room for `insts`, and an empty block list
/// with room for `blocks`: pooled ones where [`FUNCTION_LISTS`] has them.
fn pooled_function_lists(
    insts: usize,
    blocks: usize,
) -> (std::sync::Arc<Vec<Inst>>, Vec<BasicBlock>) {
    let (all, list) = FUNCTION_LISTS.with(|pool| {
        let mut pool = pool.borrow_mut();
        let all = best_fit(pool.0.iter().map(|all| all.capacity()), insts)
            .map(|at| pool.0.swap_remove(at));
        let list =
            best_fit(pool.1.iter().map(Vec::capacity), blocks).map(|at| pool.1.swap_remove(at));
        (all, list)
    });
    let mut all = all.unwrap_or_else(|| std::sync::Arc::new(Vec::with_capacity(insts)));
    std::sync::Arc::get_mut(&mut all)
        .expect("a pooled list is shared with nothing")
        .reserve_exact(insts);
    let mut list = list.unwrap_or_default();
    list.reserve_exact(blocks);
    (all, list)
}

/// Gives the lists of every function of `part` back to [`FUNCTION_LISTS`], for a pass that is
/// done with the file's IR.
fn give_back_part(mut part: FilePart) {
    for function in part.methods.drain(..).chain(part.script.drain(..)) {
        give_back_function(function);
    }
    let lists = (part.methods, part.script);
    if lists.0.capacity() > POOL_PART_ROOM || lists.1.capacity() > POOL_PART_ROOM {
        return;
    }
    PART_LISTS.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < POOL_PARTS {
            pool.push(lists);
        }
    });
}

thread_local! {
    /// The emptied method and script lists of file parts a pass of the check freed
    /// ([`give_back_part`]), with their room kept, so the next file's lowering does not grow
    /// them from nothing again.
    ///
    /// **What it spends:** at most [`POOL_PARTS`] pairs of lists of at most
    /// [`POOL_PART_ROOM`] functions of under 1 KB each, per thread that lowers: about 256 KB at
    /// most.
    static PART_LISTS: std::cell::RefCell<Vec<(Vec<Function>, Vec<Function>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The most pairs of lists [`PART_LISTS`] keeps.
const POOL_PARTS: usize = 2;
/// The most room a list [`PART_LISTS`] keeps may have, in functions.
const POOL_PART_ROOM: usize = 128;

/// An empty file part, with the lists a freed part gave back where [`PART_LISTS`] has them.
fn pooled_part() -> FilePart {
    let (methods, script) = PART_LISTS
        .with(|pool| pool.borrow_mut().pop())
        .unwrap_or_default();
    FilePart {
        methods,
        script,
        ..FilePart::default()
    }
}

/// Gives `function`'s emptied instruction and block lists back to [`FUNCTION_LISTS`], unless
/// another holder still shares its instructions or a list is too large to keep.
fn give_back_function(mut function: Function) {
    let mut blocks = std::mem::take(&mut function.blocks);
    let shared = blocks
        .iter()
        .find_map(|block| block.insts.shared().cloned());
    blocks.clear();
    crate::ids::give_back_spans(std::mem::take(&mut function.stmt_spans));
    crate::ids::give_back_spans(std::mem::take(&mut function.edge_spans));
    give_back_params(std::mem::take(&mut function.params));
    drop(function);
    FUNCTION_LISTS.with(|pool| {
        let mut pool = pool.borrow_mut();
        if let Some(mut all) = shared
            && pool.0.len() < POOL_FUNCTIONS
            && let Some(list) = std::sync::Arc::get_mut(&mut all)
            && (1..=POOL_FUNCTION_ROOM).contains(&list.capacity())
        {
            list.clear();
            pool.0.push(all);
        }
        if pool.1.len() < POOL_FUNCTIONS && (1..=POOL_BLOCK_ROOM).contains(&blocks.capacity()) {
            pool.1.push(blocks);
        }
    });
}

thread_local! {
    /// The emptied parameter type lists of functions a pass of the check freed
    /// ([`give_back_function`]), so the next method's lowering takes one with no allocation.
    ///
    /// **What it spends:** at most [`POOL_PARAMS`] lists of at most [`POOL_PARAM_ROOM`] types,
    /// per thread that lowers: a few KB at most.
    static PARAM_LISTS: std::cell::RefCell<Vec<Vec<Ty>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// The file name [`shared_file_name`] shared last.
    static LAST_FILE_NAME: std::cell::RefCell<Option<std::sync::Arc<str>>> =
        const { std::cell::RefCell::new(None) };
}

/// Frees every list, map and name this thread's lowerings keep.
pub(crate) fn free_spares() {
    RELEASE_ORDER.take();
    ENV_MAPS.take();
    LOCAL_NAMES.take();
    INST_LISTS.take();
    BLOCK_LISTS.take();
    FUNCTION_LISTS.take();
    PART_LISTS.take();
    PARAM_LISTS.take();
    LAST_FILE_NAME.take();
}

/// The most lists [`PARAM_LISTS`] keeps.
const POOL_PARAMS: usize = 16;
/// The most room a list [`PARAM_LISTS`] keeps may have, in types.
const POOL_PARAM_ROOM: usize = 16;

/// An empty parameter type list with room for `bound` types: a pooled one where
/// [`PARAM_LISTS`] has one.
fn pooled_params(bound: usize) -> Vec<Ty> {
    let mut list = PARAM_LISTS
        .with(|pool| pool.borrow_mut().pop())
        .unwrap_or_default();
    list.reserve_exact(bound);
    list
}

/// Gives `params` back to [`PARAM_LISTS`], emptied, unless its room is too large to keep.
fn give_back_params(mut params: Vec<Ty>) {
    if !(1..=POOL_PARAM_ROOM).contains(&params.capacity()) {
        return;
    }
    params.clear();
    PARAM_LISTS.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < POOL_PARAMS {
            pool.push(params);
        }
    });
}

/// One loop's exit points, gathered while its body is lowered.
/// [`Lowering::lower_while`]/[`Lowering::lower_foreach`] push one of these
/// onto [`Lowering::loop_stack`] before lowering the body and pop it back off
/// once lowering returns; [`Lowering::lower_break`]/[`Lowering::lower_continue`]
/// read the top frame's `after_block`/`continue_target` and record their own
/// `(block, env)` pair into it. The loop then folds `continue_edges` in
/// alongside the body's own fall-through exit when patching the header's
/// phis, and `break_edges` in alongside the condition's false edge when
/// building the loop's own after-block environment — see
/// [`Lowering::lower_while`]'s own doc comment for exactly how both are
/// combined.
///
/// A `switch` pushes one too ([`Lowering::lower_switch`]) — it is a `break`
/// target without being a loop, which is exactly what `continue_target: None`
/// says.
struct LoopFrame {
    /// Where a `continue` jumps: the loop header, re-running the condition —
    /// except in a `for`, where it is the step block that runs the header's
    /// third clause and *then* reaches the header ([`Lowering::lower_for`]).
    ///
    /// `None` on a `switch`'s frame, which owns a `break` but not a
    /// `continue`: [`Lowering::lower_continue`] walks past it to the innermost
    /// frame that has one, so `continue` inside a `switch` continues the
    /// enclosing **loop**. PHP instead treats a `switch` as a looping
    /// structure there, making a bare `continue` mean `break` and warning that
    /// you probably meant `continue 2` — [`Lowering::lower_switch`]'s own doc
    /// comment records why Novis takes the meaning PHP's own warning points at.
    continue_target: Option<BlockId>,
    /// Where a `break` jumps — the block right after the loop.
    after_block: BlockId,
    /// One `(block, env)` pair per `continue` lowered inside this loop's
    /// body, in source order.
    continue_edges: Vec<(BlockId, Env)>,
    /// One `(block, env)` pair per `break` lowered inside this loop's body,
    /// in source order.
    break_edges: Vec<(BlockId, Env)>,
    /// The locals a `foreach` header rebinds at the top of every iteration —
    /// its key and value bindings, each holding one owned reference for the
    /// length of *that* iteration and no longer. Empty for a `while` loop,
    /// which has no such binding.
    ///
    /// Every point one iteration ends releases them: the body's own
    /// fall-through back edge and a `continue`'s back edge alike (the next
    /// iteration rebinds both from scratch), and a `break`, which ends the
    /// last one. A `return` or a throw needs nothing here — those go through
    /// [`Lowering::release_all_locals`], which sweeps the whole `Env` these
    /// names are ordinary members of.
    iteration_owned: Vec<String>,
    /// Every name the loop *header* binds — everything that existed before the
    /// loop, plus the header phis seeded over it. On a `switch`'s frame it is
    /// simply the environment the `switch` was entered with, so the set a
    /// [`Lowering::end_iteration`] releases is "whatever a case body declared".
    ///
    /// A name in the body's environment that is **not** here was declared
    /// inside the body, so it lives for exactly one iteration and this frame
    /// owns its reference: the next iteration starts from the header
    /// environment again and would never see it, and the loop's exit
    /// environment is built from the header's too. Releasing it is therefore
    /// the same obligation [`Self::iteration_owned`] states for a `foreach`
    /// header's key and value, arrived at from the other direction — see
    /// [`Lowering::end_iteration`], which discharges both.
    carried: FxHashSet<Rc<str>>,
    /// The reserved `Env` names a `foreach` keeps its own bookkeeping under
    /// that own no reference, such as its position. They are dropped from a
    /// `break` edge's recorded environment so nothing after the loop can see
    /// them; see [`Lowering::lower_foreach`] for why they live in the `Env`
    /// at all. The one name that does own a reference, the array, the cursor
    /// object or a `switch`'s subject, stays on every edge, and the join
    /// releases it ([`Lowering::release_held`]).
    loop_private: Vec<String>,
    /// How deep [`Lowering::try_stack`] was when this loop's body started
    /// lowering — the boundary a `break`/`continue` unwinds down to.
    ///
    /// Every frame *above* it is a protected region the jump leaves, so each
    /// one's `finally` runs first, innermost out
    /// ([`Lowering::run_finallys_above`]). Frames at or below it enclose the
    /// whole loop and are not left at all, which is what separates this from
    /// [`Lowering::run_pending_finallys`]'s "pop everything" — a `return`
    /// leaves the function, a `break` leaves one loop.
    try_depth: usize,
}

/// The reference an element write or `unset` consumes of the array it is
/// given, and so what [`Lowering::write_back_array`] owes after the store.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RootRef {
    /// A reference of the write's own, retained before it. The store releases
    /// the slot's old value, unless the ownership pass lends the slot.
    Retained,
    /// The slot's own reference, with an [`InstKind::ReleaseHold`] on until
    /// the slot has the new array.
    Held,
    /// The holder's own reference, where no old element can run program code
    /// or no program code can reach the holder.
    Taken,
}

/// Who owns a call argument's reference once the call runs.
///
/// The two conventions Novis has, and the one thing that differs between
/// lowering an [`InstKind::Call`] and an [`InstKind::CoreCall`] beyond which
/// instruction is emitted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ArgOwnership {
    /// The callee owns it — an Novis method or constructor, whose parameter is
    /// bound into its own `Env` like a local and released at its exit sweep.
    /// The caller therefore retains an aliasing refcounted argument first, so
    /// the pair balances.
    Transferred,
    /// The callee borrows it — every `rule:errors/propagation` helper, including a `Core`
    /// member, which receives a `&[Value]` and releases nothing. No retain,
    /// and the caller keeps owning what it passed; `nvs_stdlib`'s own docs own
    /// why `rule:core-api/shape-rules`'s purity rule is what makes that safe.
    Borrowed,
}

/// One `try` statement's protected region, gathered while its body is lowered.
///
/// [`Lowering::lower_try`] pushes one before lowering the body and pops it
/// back off after, exactly the way [`LoopFrame`] brackets a loop's body.
/// [`Lowering::landing_block`] reads the top frame to decide whether a failing
/// call in this region propagates onward or branches to a `catch`, and records
/// its own `(landing block, env)` pair here when it is the latter — which
/// [`Lowering::lower_try`] then folds into the handler's phis through the same
/// [`Lowering::merge_envs`] machinery a `break` edge already uses.
/// Where a `catch` clause's body goes when it finishes, and what it takes
/// with it — [`Lowering::lower_try`]'s half of the dispatch it hands
/// [`Lowering::lower_catch_clauses`].
pub(crate) struct CatchJoin<'e> {
    /// The block after the whole `try`, which every completed clause jumps to.
    after_block: BlockId,
    /// The environment at the dispatch block, after its phis — every clause
    /// body starts from a clone of this.
    dispatch_env: Env,
    /// The `(block, env)` pairs `lower_try` will merge into `after_block`'s
    /// own phis; each completed clause appends one.
    after_incoming: &'e mut Vec<(BlockId, Env)>,
}

struct TryFrame<'a> {
    /// Where a failure inside this region goes: the `catch` dispatch block, or
    /// — for a `try`/`finally` with no clauses — the block that runs the
    /// `finally` body and re-raises.
    ///
    /// For the frame pushed around a `catch` clause's *own body* it is that
    /// region's finally-and-re-raise block
    /// ([`Lowering::lower_finally_and_reraise`]) rather than the dispatch the
    /// clause was selected by: the body owes this region's `finally` on the
    /// way out however it leaves, but the clause list it is already running
    /// does not catch what it raises. `None` where that region has no
    /// `finally` at all — nothing is owed, so [`Lowering::landing_block`]
    /// looks straight past the frame and the throw reaches the enclosing
    /// region directly.
    handler: Option<BlockId>,
    /// One `(landing block, env)` pair per protected call site lowered inside
    /// this region's body, in source order.
    ///
    /// Two edges with no rebinding between them carry equal bindings, so they
    /// share one map ([`Lowering::landing_block`]). **Cost:** a 16-byte count
    /// header per distinct map, in place of a whole map per fallible call.
    edges: Vec<(BlockId, Rc<Env>)>,
    /// This region's `finally` body, if it has one.
    ///
    /// Held as the *AST* block rather than a lowered one because every exit
    /// out of the protected region lowers its own copy — see
    /// [`Lowering::run_pending_finallys`] for why duplication is the shape
    /// chosen over a subroutine.
    finally: Option<&'a Block>,
    /// Under the debug switch, the classes this region's `catch` clauses
    /// name. Empty without the switch, and for a frame around a clause body
    /// or a `finally`, which catch nothing.
    catches: Vec<String>,
    /// How much was in flight when this region was entered.
    entered: InFlight,
}

/// The heights of the two stacks of values an expression holds while it is
/// being lowered: [`Lowering::owned_temporaries`] and
/// [`Lowering::pending_refs`].
///
/// A region records them as it is entered ([`TryFrame::entered`]). An entry
/// below them was staged by an expression *around* the region, such as an
/// earlier argument of the call a `catch` expression is an argument of. That
/// expression goes on after the handler, so the edge into the handler must
/// leave the entry alone, and only an edge that leaves the frame releases it.
#[derive(Clone, Copy, Default)]
struct InFlight {
    temporaries: usize,
    refs: usize,
}

/// The class labelled `label`'s armed field slots, resolved against its own
/// flattened slot order — [`crate::ir::Class::defaults`].
///
/// Two kinds of entry, which [`nvs_types::FieldDefault::Unset`] owns the
/// sharing of: a declared `= expr` default, and `rule:classes/an-unwritten-property-read-throws`'s never-written
/// marker on a `lateinit` slot (`rule:classes/lateinit`). The two cannot collide — `rule:classes/lateinit-restrictions`'s `lateinit` is what a property with no initializer declares — but the
/// join below is written so that a default wins anyway, since a slot may only
/// be armed once and a written initializer is the one the author can see.
///
/// Its own class first and then every ancestor, so a subclass redeclaring a
/// property wins the slot the two share; a name the layout has no slot for is
/// skipped rather than mis-indexed, exactly as the codec join above skips one.
/// The constant is translated here rather than in `nvs-codegen` because
/// `nvs_types::ConstArg` is everything a *signature* can carry and
/// `nvs_types::FieldDefault` is only what a written property declaration can
/// reach, which [`field_default`] maps.
fn property_defaults(
    label: &str,
    layout: &nvs_types::ClassLayout,
    exprs: &ExprTypeTable,
) -> Vec<(usize, crate::ir::PropertyDefault)> {
    use crate::ir::PropertyDefault;
    use nvs_types::FieldDefault;

    let mut image: Vec<Option<PropertyDefault>> = vec![None; layout.fields.len()];
    let chain = std::iter::once(label).chain(layout.conforms.iter().map(String::as_str));
    for owner in chain {
        for (property, value) in exprs.property_defaults(owner) {
            let Some(slot) = layout.slot_of(property) else {
                continue;
            };
            if image[slot].is_some() {
                continue;
            }
            image[slot] = field_default(value);
        }
        for property in exprs.lateinit_properties(owner) {
            let Some(slot) = layout.slot_of(property) else {
                continue;
            };
            if image[slot].is_some() {
                continue;
            }
            image[slot] = Some(PropertyDefault::Value(FieldDefault::Unset));
        }
    }
    // The slots a constructor of this class may leave unset while an
    // observer, a guard or a hook runs (`ExprTypeTable::pipeline_armed`).
    // Flattened, so asked of the label alone, and after every default so a
    // written default still wins its slot.
    for property in exprs.pipeline_armed(label) {
        if let Some(slot) = layout.slot_of(property)
            && image[slot].is_none()
        {
            image[slot] = Some(PropertyDefault::Value(FieldDefault::Unset));
        }
    }
    image
        .into_iter()
        .enumerate()
        .filter_map(|(slot, value)| Some((slot, value?)))
        .collect()
}

/// Whether each of the class labelled `label`'s flattened slots is declared
/// `lateinit` by the class or by an ancestor, aligned to `layout.fields`.
///
/// Read off the checker's own-only lists over the same chain
/// [`property_defaults`] walks, and kept apart from its `Unset` entries,
/// because those also arm a slot that is not `lateinit`
/// ([`ExprTypeTable::pipeline_armed`]). Empty when no slot is `lateinit`.
fn lateinit_fields(
    label: &str,
    layout: &nvs_types::ClassLayout,
    exprs: &ExprTypeTable,
) -> Vec<bool> {
    let mut bits = vec![false; layout.fields.len()];
    let chain = std::iter::once(label).chain(layout.conforms.iter().map(String::as_str));
    for owner in chain {
        for property in exprs.lateinit_properties(owner) {
            if let Some(slot) = layout.slot_of(property) {
                bits[slot] = true;
            }
        }
    }
    if bits.contains(&true) {
        bits
    } else {
        Vec::new()
    }
}

/// One evaluated constant, as the runtime's own smaller vocabulary spells it,
/// or `None` where that vocabulary has no member for it.
///
/// `ConstArg::Null` gives `FieldDefault::Null`, at a property, a `static` and a
/// codec field alike, so a `?T $x = null` constructor parameter's field fills
/// an absent key with `null` (`rule:core-api/required-optional-and-nullable`).
/// Every `None` arm is a constant `nvs_types::defaults` does not accept as a
/// written property default, which the comments on the arms below name one by
/// one. A class reference keeps its class's label, which `nvs-codegen` links
/// to the descriptor ([`crate::ir::PropertyDefault`]).
fn field_default(value: &nvs_types::ConstArg) -> Option<crate::ir::PropertyDefault> {
    use crate::ir::PropertyDefault;

    if let nvs_types::ConstArg::ClassRef(class) = value {
        return Some(PropertyDefault::Class(class.to_string()));
    }
    value_default(value).map(PropertyDefault::Value)
}

/// [`field_default`] for every constant but a class reference.
fn value_default(value: &nvs_types::ConstArg) -> Option<nvs_types::FieldDefault> {
    use nvs_types::{ConstArg, FieldDefault};

    match value {
        ConstArg::Bool(v) => Some(FieldDefault::Bool(*v)),
        ConstArg::Int(v) => Some(FieldDefault::Int(*v)),
        ConstArg::Uint(v) => Some(FieldDefault::Uint(*v)),
        ConstArg::EnumInt(v) => Some(FieldDefault::EnumInt(*v)),
        ConstArg::EnumUint(v) => Some(FieldDefault::EnumUint(*v)),
        ConstArg::Float(v) => Some(FieldDefault::Float(*v)),
        ConstArg::Decimal {
            negative,
            mantissa,
            scale,
        } => FieldDefault::decimal(*negative, *mantissa, *scale),
        ConstArg::Str(s) => Some(FieldDefault::Str(s.clone())),
        ConstArg::EmptyArray => Some(FieldDefault::EmptyArray),
        // A folded table, such as `array<Priority> $order = [Priority::High]`. An
        // element with no recipe, a class reference among them, leaves the whole
        // default unlowered, as `eval_property_default` never folds one there.
        ConstArg::Array(entries) => entries
            .iter()
            .map(|(key, value)| Some((key.clone(), value_default(value)?)))
            .collect::<Option<Vec<_>>>()
            .map(FieldDefault::Array),
        ConstArg::Null => Some(FieldDefault::Null),
        ConstArg::Bytes(_)
        // Handled by `field_default`, before this is called.
        | ConstArg::ClassRef(_)
        // Not a value at all, and a `Core` bag's omission fill besides — a
        // property slot already starts in this state without a default.
        | ConstArg::NeverWritten
        // Neither is one value: a bag and `rule:core-api/shape-flattens-at-the-abi`'s shape are a fill list
        // apiece, and no property declaration has a `Core` parameter's type.
        | ConstArg::Options(_)
        | ConstArg::RequiredShape(_)
        | ConstArg::Built { .. }
        // `rule:attributes/retrieval-folds-while-checking`'s folded retrieval, which is an expression's value and
        // never a written property default.
        | ConstArg::Shape(_) => None,
    }
}

/// Every `static` property the unit declares, in the order that fixes each
/// one's slot number — [`crate::ir::Program::statics`].
///
/// Sorted by `(class, name)` for the reason `lower_program` sorts its classes:
/// the layout table behind `layouts` is a hash map, and a slot number that
/// moved between runs would make every snapshot of a lowered program — and
/// every compiled unit's agreement with the context it is installed in —
/// depend on iteration order.
///
/// Never flattened along the class graph, unlike [`property_defaults`]: a
/// static's storage belongs to the class that *declares* it, and that is the
/// label the checker already resolved every access to.
fn static_props(
    layouts: &ClassLayoutTable,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> Vec<crate::ir::StaticProp> {
    let mut statics: Vec<crate::ir::StaticProp> = layouts
        .iter()
        .flat_map(|(label, _)| {
            exprs
                .static_properties(label)
                .iter()
                .map(move |(name, default)| crate::ir::StaticProp {
                    class: label.to_owned(),
                    name: name.clone(),
                    // The same fallback `field_slots` takes, for the same
                    // reason: a property the checker recorded no type for is
                    // `Ty::Tagged`, which reads and writes the whole 16 bytes
                    // rather than a payload half it cannot name.
                    repr: exprs
                        .property_types(label)
                        .iter()
                        .find(|(property, _)| **property == **name)
                        .map_or(Ty::Tagged, |(_, ty)| erase_checked_ty(*ty, checked_types)),
                    default_value: default.as_ref().and_then(field_default),
                })
        })
        .collect();
    statics.sort_by(|a, b| (&a.class, &a.name).cmp(&(&b.class, &b.name)));
    statics
}

/// The two things each of `label`'s field slots' *declared* type is asked, in
/// slot order — [`crate::ir::Class::field_reprs`] and
/// [`crate::ir::Class::secret_fields`], answered in one join because they are
/// one walk over one table and two walks could disagree about which
/// declaration won a slot.
///
/// The representation is the whole of what `rule:types/erased-member-access`'s erased **write**
/// check has to go on; the `secret` bit is the whole of what `rule:errors/record-transformations`'s
/// redaction row has, `nvs_types::expr::type_is_secret` deciding it at the one
/// end where the qualifier still exists.
///
/// The join is [`property_defaults`]'s exactly: own class first, then every
/// ancestor, so a subclass redeclaring a property wins the slot the two
/// share. What differs is the fallback. A default a class does not write is
/// simply absent, but every slot needs a *representation* for the vector to
/// stay aligned with [`nvs_types::ClassLayout::fields`], so a slot nothing
/// claims — a class whose signature never reached
/// [`ExprTypeTable::property_types`], or a type this crate does not represent
/// — is [`Ty::Tagged`], which `nvs-codegen` maps to "unchecked" rather than
/// to a tag that would refuse a legal write. A slot nothing claims is not
/// `secret` either, which is the safe direction only because the fallback is
/// reached by a class the checker never typed at all: a declared `secret`
/// property always reaches [`ExprTypeTable::property_types`].
/// `rule:core-classes/derive-attribute`'s field list joined
/// to `layout`'s slot order — the one place both tables are in hand, and the
/// same join for either format ([`crate::ir::Class::codec`] and
/// [`crate::ir::Class::db_codec`] differ in which table they come out of and in
/// nothing else).
///
/// A field the layout has no slot for is dropped rather than mis-indexed, and
/// so is one whose declaration named no constructor parameter:
/// `nvs_types::derive` has already reported the declaration that caused either,
/// and guessing a position here would write this field's value under another
/// property's key or pass it as another parameter.
fn codec_fields(
    codec: Option<&nvs_types::derive::DerivedCodec>,
    layout: &nvs_types::ClassLayout,
) -> Vec<nvs_types::CodecField> {
    codec.map_or_else(Vec::new, |codec| {
        codec
            .fields
            .iter()
            .filter_map(|field| {
                Some(nvs_types::CodecField {
                    key: field.key.clone(),
                    slot: layout.slot_of(&field.property)?,
                    // `None` only for a class that writes its own `fromJson`,
                    // whose fields still reach the generated `toJson`.
                    param: field.param,
                    ty: field.ty,
                    element: field.element.clone(),
                    // The label rides down untouched; `nvs-codegen` is the
                    // first place every descriptor exists, so it is the one
                    // that can resolve it.
                    class: field.class.clone(),
                    // The enum roster rides down untouched too, and needs no
                    // resolution at all: it is already the values themselves.
                    cases: field.cases.clone(),
                    // So does a set of allowed values, for the same reason.
                    allowed: field.allowed.clone(),
                    // The second label a shape field needs, rendered here
                    // rather than carried down: a contract's key is this
                    // crate's own spelling, and `nvs_types` holds the contract
                    // it renders.
                    shape: nested_shape_key(field),
                    nullable: field.nullable,
                    // `rule:core-api/required-optional-and-nullable`'s first
                    // column, already read off the constructor parameter's
                    // default by `nvs_types::derive`. The slot order this join
                    // computes says nothing about it, so it rides down
                    // untouched like the two above.
                    required: field.required,
                    // And the constant that default evaluates to, in the
                    // runtime's own vocabulary: the door
                    // `nvs_runtime::CodecField::default` opens is a decoder
                    // with no call site to emit it from. A `class<T>` field is
                    // no wire type, so no class reference reaches it.
                    default: field.default.as_ref().and_then(value_default),
                })
            })
            .collect()
    })
}

/// Each slot's representation, `secret` bit and admitted classes, in the slot
/// order `layout` fixed — `crate::ir::Class::field_reprs`,
/// `crate::ir::Class::secret_fields` and `crate::ir::Class::field_classes`,
/// read off one join of the layout against the checker's property types.
fn field_slots(
    label: &str,
    layout: &nvs_types::ClassLayout,
    layouts: &ClassLayoutTable,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> FieldSlots {
    let scope = SlotScope {
        layouts,
        exprs,
        checked_types,
        enums,
    };
    type Slot = (
        Ty,
        bool,
        Option<Vec<std::sync::Arc<str>>>,
        Option<SlotCheck>,
    );
    let mut image: Vec<Option<Slot>> = vec![None; layout.fields.len()];
    let chain = std::iter::once(label).chain(layout.conforms.iter().map(String::as_str));
    for owner in chain {
        for (property, ty) in exprs.property_types(owner) {
            let Some(slot) = layout.slot_of(property) else {
                continue;
            };
            if image[slot].is_some() {
                continue;
            }
            image[slot] = Some((
                erase_checked_ty(*ty, checked_types),
                nvs_types::expr::type_contains_secret(*ty, checked_types),
                admitted_classes(*ty, layouts, checked_types),
                deep_check(*ty, &scope),
            ));
        }
    }
    let mut slots = FieldSlots::default();
    for (repr, is_secret, admitted, check) in image
        .into_iter()
        .map(|slot| slot.unwrap_or((Ty::Tagged, false, None, None)))
    {
        slots.reprs.push(repr);
        slots.secret.push(is_secret);
        slots.classes.push(admitted);
        slots.checks.push(check);
    }
    slots
}

/// What [`field_slots`] reads off its join, one entry per slot in each list.
#[derive(Default)]
struct FieldSlots {
    reprs: Vec<Ty>,
    secret: Vec<bool>,
    classes: Vec<Option<Vec<std::sync::Arc<str>>>>,
    checks: Vec<Option<SlotCheck>>,
}

/// What [`slot_check`] reads a declared type against: the run's layouts, its
/// typed-expression table for a written signature's marker class, its type
/// interner and its enum table.
struct SlotScope<'a> {
    layouts: &'a ClassLayoutTable,
    exprs: &'a ExprTypeTable,
    checked_types: &'a TypeInterner,
    enums: &'a EnumTable,
}

/// `crate::ir::Class::field_checks`' entry for declared type `id`: its
/// [`slot_check`], or `None` when the slot's one tag or its
/// [`admitted_classes`] already check all of it. A [`SlotCheck::ClassRef`] is
/// always kept, because a slot's tag cannot tell one class value from another.
///
/// The admitted classes cover a class arm only when every class in the type
/// has a layout. A `Core` class, `callable` and a written signature have none,
/// so their class arm stays in the check.
fn deep_check(id: TypeId, scope: &SlotScope<'_>) -> Option<SlotCheck> {
    let check = slot_check(id, scope);
    let covered = admitted_classes(id, scope.layouts, scope.checked_types).is_some();
    let shallow = |arm: &SlotCheck| match arm {
        SlotCheck::Class(_) => covered,
        SlotCheck::Repr(Ty::Null) => true,
        _ => false,
    };
    match &check {
        SlotCheck::Any | SlotCheck::Repr(_) => None,
        SlotCheck::Class(_) if covered => None,
        SlotCheck::AnyOf(arms) if arms.iter().all(shallow) => None,
        _ => Some(check),
    }
}

/// Declared type `id` as a [`SlotCheck`]: what a value written into a slot of
/// that type must be. It tests what `$x is T` tests
/// ([`expr::test_shape`]) for every kind but four.
///
/// A `class<T>` becomes [`SlotCheck::ClassRef`], so a class value written
/// by an erased path or a decode names `T` or a class that extends it.
///
/// A type the run time cannot compare a value against becomes
/// [`SlotCheck::Any`], so the check never refuses a write the checker accepted.
/// That covers `mixed`, `iterable`, an intersection and a class with no layout
/// of its own that is not a `Core` class with instances, whose label no
/// descriptor carries. A single-value `string` keeps the `string` tag alone,
/// because its value is not a payload a list can hold.
///
/// A written signature is tested by its marker class. One the checker recorded
/// no marker for becomes a [`SlotCheck::Generic`], which admits no value nobody
/// compared: the object tag alone would let a function read an argument as
/// another type.
///
/// An enum admits its own case values under its own tag, which is all the
/// identity a case in a tagged value has (`rule:enums/representation`). So a
/// case of another enum with the same backing passes when this enum has a
/// case of that value, and is this enum's case from then on.
///
/// A class with type arguments becomes [`SlotCheck::Generic`], because an
/// object does not carry them. The exception is an iteration interface with
/// `mixed` for each one, whose reader checks each value (`rule:types/type-test`).
///
/// **What it spends:** one sorted list of case values per enum-typed slot,
/// once per process, and one binary search per enum value written by name.
fn slot_check(id: TypeId, scope: &SlotScope<'_>) -> SlotCheck {
    let checked_types = scope.checked_types;
    // Whether a class value's arguments are ones no object can show.
    let unproven = |iteration: bool, args: &[TypeId]| {
        let only_mixed = args
            .iter()
            .all(|&arg| matches!(checked_types.get(arg), CheckedTy::Mixed));
        !(only_mixed && (args.is_empty() || iteration))
    };
    match checked_types.get(id) {
        CheckedTy::Class(name, args) => {
            let class = if scope.layouts.get(name.as_str()).is_some() {
                SlotCheck::Class(name.shared())
            } else if let Some(implementors) = nvs_types::core_interface_implementors(name) {
                SlotCheck::AnyOf(
                    implementors
                        .iter()
                        .map(|class| SlotCheck::Class((*class).into()))
                        .collect(),
                )
            } else if nvs_types::expr::testable_core_class(name) {
                SlotCheck::Class(name.shared())
            } else {
                SlotCheck::Repr(Ty::Object)
            };
            if unproven(name.is_reserved_global_interface(), args) {
                SlotCheck::Generic(Box::new(class))
            } else {
                class
            }
        }
        CheckedTy::Callable => SlotCheck::Class(CALLABLE_MARKER.into()),
        CheckedTy::ClassRef(argument) => match checked_types.get(*argument) {
            CheckedTy::Class(name, args) if unproven(name.is_reserved_global_interface(), args) => {
                SlotCheck::Generic(Box::new(SlotCheck::ClassRef(name.shared())))
            }
            CheckedTy::Class(name, _) => SlotCheck::ClassRef(name.shared()),
            _ => SlotCheck::Any,
        },
        CheckedTy::CallableSig { .. } => scope.exprs.callable_sig_marker(id).map_or_else(
            || SlotCheck::Generic(Box::new(SlotCheck::Repr(Ty::Object))),
            |marker| SlotCheck::Class(marker.into()),
        ),
        CheckedTy::Enum(qname, backing) => match scope.enums.get(qname) {
            Some(info) => {
                let mut values: Vec<u64> = info.cases.values().map(|v| enum_bits(*v)).collect();
                values.sort_unstable();
                values.dedup();
                SlotCheck::Values(expr::enum_repr(*backing), values)
            }
            None => SlotCheck::Repr(erase_checked_ty(id, checked_types)),
        },
        CheckedTy::EnumCase(qname, backing, case) => match scope.enums.case(qname, case) {
            Some(value) => SlotCheck::Values(expr::enum_repr(*backing), vec![enum_bits(value)]),
            None => SlotCheck::Repr(erase_checked_ty(id, checked_types)),
        },
        CheckedTy::SingleValueInt(value) => SlotCheck::Values(Ty::Int, vec![value.cast_unsigned()]),
        CheckedTy::True => SlotCheck::Values(Ty::Bool, vec![1]),
        CheckedTy::False => SlotCheck::Values(Ty::Bool, vec![0]),
        CheckedTy::Array(element, _) => match slot_check(*element, scope) {
            SlotCheck::Any => SlotCheck::Repr(Ty::Array),
            element => SlotCheck::Array(Box::new(element)),
        },
        CheckedTy::Shape(fields) => SlotCheck::Shape(
            fields
                .iter()
                .map(|field| {
                    let check = slot_check(field.ty, scope);
                    (field.name.clone(), field.required, check)
                })
                .collect(),
        ),
        CheckedTy::Union(members) => {
            let arms: Vec<SlotCheck> = members
                .iter()
                .map(|member| slot_check(*member, scope))
                .collect();
            if arms.contains(&SlotCheck::Any) {
                SlotCheck::Any
            } else {
                SlotCheck::AnyOf(arms)
            }
        }
        CheckedTy::Null => SlotCheck::Repr(Ty::Null),
        _ => match erase_checked_ty(id, checked_types) {
            Ty::Tagged | Ty::Void | Ty::ClassDesc => SlotCheck::Any,
            repr => SlotCheck::Repr(repr),
        },
    }
}

/// An enum case's value as the raw payload a tagged value carries.
const fn enum_bits(value: nvs_types::EnumValue) -> u64 {
    match value {
        nvs_types::EnumValue::Int(n) => n.cast_unsigned(),
        nvs_types::EnumValue::Uint(n) => n,
    }
}

/// The labels of the classes a value of declared type `id` may be an instance
/// of, when every member of `id` other than `null` names a class or interface
/// `layouts` holds — `crate::ir::Class::field_classes`' `Some`.
///
/// `None` for any other type, so a slot that admits a scalar, an array, an
/// enum case or `mixed` keeps the tag check alone. A class with no layout of
/// its own, a `Core` class among them, also answers `None`: its descriptor's
/// name is not one this table spelled, and a label no descriptor carries would
/// refuse a write the checker accepted.
fn admitted_classes(
    id: TypeId,
    layouts: &ClassLayoutTable,
    checked_types: &TypeInterner,
) -> Option<Vec<std::sync::Arc<str>>> {
    let members = match checked_types.get(id) {
        CheckedTy::Union(members) => &**members,
        _ => std::slice::from_ref(&id),
    };
    let mut admitted = 0;
    for &member in members {
        match checked_types.get(member) {
            CheckedTy::Null => {}
            CheckedTy::Class(name, _) => {
                layouts.get(name.as_str())?;
                admitted += 1;
            }
            _ => return None,
        }
    }
    if admitted == 0 {
        return None;
    }
    let mut labels = Vec::with_capacity(admitted);
    for &member in members {
        if let CheckedTy::Class(name, _) = checked_types.get(member) {
            labels.push(name.shared());
        }
    }
    Some(labels)
}

/// The name of the **entry** script frame: the top-level statements the
/// runtime enters, which are `files[0]`'s ([`lower_program_reusing`]).
///
/// [`lower_program_reusing`] and [`lower_file`] take that name as a parameter rather
/// than reading it here, so a caller lowering one file on its own can pick its
/// own — but this is the spelling every caller in this workspace passes, and
/// this constant is its **one home**. It has to have one, because the name is a
/// contract between two crates: this one compiles the frame under it and an
/// embedder looks the compiled function back up under the same string
/// (`nvs_codegen::Unit::script`), with nothing in between to notice a typo but
/// a `None` at run time.
///
/// `<` and `>` are what keep it out of a program's reach, the same job `#` and
/// `$` do in [`file_script_label`]: neither is an identifier character, so no
/// `Class::method` label a source declaration can produce collides with it.
pub const ENTRY_SCRIPT_LABEL: &str = "<script>";

/// The name of the script frame holding a file's own top-level statements:
/// every file's but the entry's, whose frame keeps the name
/// [`lower_program_reusing`]'s caller handed it.
///
/// Its one home is `nvs_types`, because the check's table records each
/// `require` site's target by this name. [`lower_program_reusing`] names the
/// function from `ProgramFile::src`, and `Lowering::lower_expr_stmt`'s
/// `Require` arm calls the name `nvs_types::ExprTypeTable::require_target`
/// gives. The name holds in every process, so a stored lowered part names
/// the same frame in the next one.
pub use nvs_types::expr_table::{file_script_label, is_file_script_label};

/// The label `Class::member` as one shared string, in one allocation. Text
/// of up to 256 bytes is joined on the stack first, because a `String`
/// turned into an `Arc<str>` is copied into a second allocation.
pub(crate) fn member_label(class: &str, member: &str) -> std::sync::Arc<str> {
    const STACK: usize = 256;
    let len = class.len() + 2 + member.len();
    if len > STACK {
        return std::sync::Arc::from([class, "::", member].concat());
    }
    let mut buf = [0u8; STACK];
    buf[..class.len()].copy_from_slice(class.as_bytes());
    buf[class.len()..class.len() + 2].copy_from_slice(b"::");
    buf[class.len() + 2..len].copy_from_slice(member.as_bytes());
    std::sync::Arc::from(std::str::from_utf8(&buf[..len]).expect("joined text is UTF-8"))
}

/// Lowers a whole checked **program**: every class method that has a body in
/// any of `files`, plus each file's own top-level statements as its own
/// script frame — the entry's named `script`, the rest [`file_script_label`].
///
/// **Test code is left out.** A method `nvs_types` recorded as test code
/// (`rule:testing/tests-never-reach-a-build`) is not lowered, and no class's method table
/// names it, so nothing a run compiles can reach a test. This is what `nvs run`, its reload and
/// `nvs build` lower. `nvs test` lowers with [`Tests::Lower`] instead. The
/// checker refuses a call into test code from other code (`E0889`), so no lowered function
/// calls one that is left out.
///
/// This is what a caller with a resolved `require`/`autoload` graph wants —
/// [`lower_file`] is the one-file spelling, and [`lower_method`] and
/// [`lower_script`] stay public for the narrower "lower exactly this one
/// thing" cases the tests use.
///
/// **Every file gets a script frame, and `files[0]`'s is the one the runtime
/// enters.** The entry's is named `script`; every other file's is
/// [`file_script_label`], which the `require` site that named the file calls
/// (`lower_expr_stmt`'s `Require` arm), so a top-level statement written in a
/// required file runs where the `require` is written rather than not at all.
/// N files cannot share one name, and they must not share one *frame*
/// either: `nvs_types::locals` checks each file's top-level body on its own,
/// so a required file's `$x` is not the caller's — declarations cross a
/// `require` and variables do not (`rule:statements/a-required-file-shares-declarations-not-locals`).
/// `nvs_hir::resolve_program`'s entry-first order is what makes indexing
/// position zero right.
///
/// Each method is named with the `Class::method` label
/// `nvs_types::expr_table::ExprTypeTable::method_label` recorded for its
/// declaration, which is the *same* label a call's
/// [`InstKind::Call::target`](crate::ir::InstKind::Call) is rendered from —
/// see that accessor's own doc comment for why the label is spelled in
/// `nvs-types` rather than here. A method whose declaration has no recorded
/// label is skipped: nothing can call it by a name that was never resolved,
/// so lowering it would only produce an unreachable function.
///
/// Enums are not walked; interfaces are, because an `interface` method may
/// carry a body
/// (`rule:classes/interface-default-methods`) and a default is an ordinary compiled method under the interface's own
/// label. `rule:classes/delegation-by-property`'s `implements I by $field;` forwards
/// have no declaration to walk
/// at all — one is synthesized per `nvs_types::Delegation` at the end of this
/// function, beside the method-table row that makes it reachable.
///
/// # Panics
///
/// If `files` is empty — a program is its entry file plus whatever that
/// reached, so there is always at least one. Otherwise the same way
/// [`lower_method`]/[`lower_script`] do, naming the shape this slice does not
/// lower. See [`lower_method`]'s own note.
#[must_use]
pub(crate) fn lower_program(
    script: &str,
    files: &[nvs_types::ProgramFile<'_>],
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
) -> crate::ir::Program {
    lower_program_as(
        script,
        files,
        exprs,
        checked_types,
        enums,
        layouts,
        Tests::Omit,
    )
}

/// Whether a program's lowering includes its test code: `nvs test` lowers it, and every other
/// command omits it (`rule:testing/tests-never-reach-a-build`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tests {
    /// No test method is lowered, and no `#[TestOnly]` type gets a class row.
    Omit,
    /// Every test method and test-only type is lowered too.
    Lower,
}

impl Tests {
    /// Whether the method or property hook labelled `label` is lowered. A label whose first
    /// segment names a test-only type is left out with its type, which covers its hooks and the
    /// methods of an enum it declares.
    /// The same answer for method `name` of `owner`, building the label only for a
    /// program that has test code.
    fn lowers_member(self, exprs: &ExprTypeTable, owner: &str, name: &str) -> bool {
        self == Self::Lower
            || !(exprs.is_test_only_type(owner)
                || (exprs.has_test_code() && exprs.is_test_code(&[owner, "::", name].concat())))
    }

    fn lowers(self, exprs: &ExprTypeTable, label: &str) -> bool {
        self == Self::Lower
            || !(exprs.is_test_code(label)
                || label
                    .split("::")
                    .next()
                    .is_some_and(|owner| exprs.is_test_only_type(owner)))
    }

    /// Whether the class, interface or enum labelled `label` gets a class row, a descriptor and
    /// a layout: always under `nvs test`, and only when it is not `#[TestOnly]` otherwise.
    fn keeps_type(self, exprs: &ExprTypeTable, label: &str) -> bool {
        self == Self::Lower || !exprs.is_test_only_type(label)
    }
}

thread_local! {
    /// Whether this thread is lowering with in-place changes switched off.
    /// Set only inside [`without_in_place`].
    static IN_PLACE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `lower` with in-place changes switched off: the ownership pass is
/// skipped, so no value is moved or lent, and every owning call and every
/// concatenation sees a shared subject and builds its result
/// (`rule:types/a-replaced-value-is-changed-in-place`). It exists for the
/// differential checks alone, which run every case both ways and compare
/// the output; `nvs run`, `nvs test` and `nvs serve` reach it through their
/// hidden `--no-in-place`.
///
/// Scoped to this thread and to the call, as [`with_debug_slots`] is. The
/// program it returns says so ([`crate::ir::Program::in_place`]), so the
/// artifact cache neither writes nor reads it.
pub fn without_in_place<R>(lower: impl FnOnce() -> R) -> R {
    /// Puts the switch back as it was, on a return and on a panic.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            IN_PLACE_OFF.with(|off| off.set(self.0));
        }
    }
    let _restore = Restore(IN_PLACE_OFF.with(|off| off.replace(true)));
    lower()
}

/// Whether this thread lowers with in-place changes on: false only inside
/// [`without_in_place`].
fn in_place_on() -> bool {
    !IN_PLACE_OFF.with(std::cell::Cell::get)
}

thread_local! {
    /// Whether this thread is lowering with the cheaper forms switched off.
    /// Set only inside [`without_cheaper_forms`].
    static CHEAPER_FORMS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `lower` with the table of cheaper forms switched off: every form is
/// compiled as written, and no row of [`crate::forms::ROWS`] is applied
/// (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`).
/// It exists for the differential checks alone, which run every case both
/// ways and compare the output; `nvs run`, `nvs test` and `nvs serve` reach it
/// through their hidden `--no-cheaper-forms`.
///
/// Scoped to this thread and to the call, as [`without_in_place`] is. The
/// program it returns says so ([`crate::ir::Program::cheaper_forms`]), so the
/// artifact cache neither writes nor reads it.
pub fn without_cheaper_forms<R>(lower: impl FnOnce() -> R) -> R {
    /// Puts the switch back as it was, on a return and on a panic.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            CHEAPER_FORMS_OFF.with(|off| off.set(self.0));
        }
    }
    let _restore = Restore(CHEAPER_FORMS_OFF.with(|off| off.replace(true)));
    lower()
}

/// Whether this thread lowers with the cheaper forms on: false only inside
/// [`without_cheaper_forms`]. Each row's site asks it before it applies the
/// row: a `Core` call (`Lowering::lower_core_call`) and a null test
/// (`Lowering::lower_null_tested_match`).
pub(crate) fn cheaper_forms_on() -> bool {
    !CHEAPER_FORMS_OFF.with(std::cell::Cell::get)
}

thread_local! {
    /// Whether this thread is lowering under the debug switch. Set only
    /// inside [`with_debug_slots`].
    static DEBUG_SLOTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `lower` with the debug switch on: every function it lowers gives each
/// variable a described slot ([`crate::ir::Function::debug_slots`]) and stores
/// the variables in scope at every statement
/// ([`crate::ir::InstKind::DebugLocals`]), as
/// `rule:testing/a-debugged-program-is-compiled-with-a-debug-switch` says.
///
/// Scoped to this thread and to the call, so a debug session switches it for
/// the units it compiles and no other lowering sees it. A lowering outside the
/// call emits nothing for it.
pub fn with_debug_slots<R>(lower: impl FnOnce() -> R) -> R {
    /// Puts the switch back as it was, on a return and on a panic.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            DEBUG_SLOTS.with(|on| on.set(self.0));
        }
    }
    let _restore = Restore(DEBUG_SLOTS.with(|on| on.replace(true)));
    lower()
}

/// What [`Lowering::finish`] gives: the blocks, the statement and edge spans,
/// the debug slots and the debug catches of one function.
pub(crate) type Finished = (
    Vec<BasicBlock>,
    Vec<Span>,
    Vec<Span>,
    Option<Vec<crate::ir::DebugSlot>>,
    Vec<crate::ir::DebugCatch>,
);

/// One function's debug slots while it is lowered: the table
/// [`crate::ir::Function::debug_slots`] receives, and each name's index in it.
#[derive(Default)]
pub(crate) struct DebugSlots {
    slots: Vec<crate::ir::DebugSlot>,
    index: FxHashMap<String, u32>,
    /// Whether the function's written return type shows it never returns a
    /// `secret` value. False until a lowering that reads the type sets it.
    plain_return: bool,
    /// The table [`crate::ir::Function::debug_catches`] receives.
    catches: Vec<crate::ir::DebugCatch>,
}

impl DebugSlots {
    /// `name`'s slot, given one the first time the name is seen. `secret`
    /// is asked only then.
    fn slot(&mut self, name: &str, ty: Ty, secret: impl FnOnce() -> bool) -> u32 {
        if let Some(&slot) = self.index.get(name) {
            return slot;
        }
        let slot = u32::try_from(self.slots.len()).expect("a function with 2^32 variables");
        self.slots.push(crate::ir::DebugSlot {
            name: name.to_owned(),
            ty,
            secret: secret(),
        });
        self.index.insert(name.to_owned(), slot);
        slot
    }
}

/// Whether a function whose written return type is `ret` may return a value
/// that contains a `secret`: the resolved type has one at any depth, or the
/// checker recorded no type for it. A debugger shows such a function's returned
/// value redacted (`rule:security/redaction-reaches-the-tools-own-renderings`).
pub(crate) fn may_return_secret(
    ret: Option<&nvs_syntax::ast::Type>,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> bool {
    ret.and_then(|ty| exprs.declared_ty(ty.span))
        .is_none_or(|id| nvs_types::expr::type_contains_secret(id, checked_types))
}

fn lower_program_as(
    script: &str,
    files: &[nvs_types::ProgramFile<'_>],
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
    tests: Tests,
) -> crate::ir::Program {
    assert!(
        !files.is_empty(),
        "a program is its entry file plus whatever that reached"
    );
    let parts = files
        .iter()
        .enumerate()
        .map(|(at, file)| {
            lower_part(
                script,
                at,
                file,
                exprs,
                checked_types,
                enums,
                layouts,
                tests,
            )
        })
        .collect();
    link(
        parts,
        files,
        exprs,
        checked_types,
        enums,
        layouts,
        tests,
        reuse::Reused::none(files.len()),
    )
    .expect("a program with no stub is never lowered again")
}

/// One source file's lowered part: the functions of its declarations, its top-level script
/// function, and the classes their lowering synthesized.
///
/// The two lists of functions stay apart so [`link`] puts every file's declarations before every
/// file's script, which is the program order the store's entries and keys were written in.
#[derive(Clone, Debug, Default)]
struct FilePart {
    /// The functions of the file's methods, hooks and added accessors, with the anonymous
    /// functions inside them.
    methods: Vec<Function>,
    /// The classes the methods' lowering synthesized.
    method_classes: Vec<crate::ir::Class>,
    /// The file's script function, with the anonymous functions inside it.
    script: Vec<Function>,
    /// The classes the script's lowering synthesized.
    script_classes: Vec<crate::ir::Class>,
    /// The file's rereads, found on its written tree. Empty in a part lowered now: [`link`]
    /// finds them for each file it lowers, and takes a kept part's.
    rereads: Vec<crate::rereads::Reread>,
    /// The file's hand-written cuts, kept and found as [`Self::rereads`] are.
    hand_cuts: Vec<crate::hand_cuts::HandCut>,
}

/// Lowers the file at position `at` of a program alone: what it reads of the other files is the
/// checker's tables, never their IR. Position zero is the entry and takes `script` as its name.
#[allow(clippy::too_many_arguments)]
fn lower_part(
    script: &str,
    at: usize,
    file: &nvs_types::ProgramFile<'_>,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
    tests: Tests,
) -> FilePart {
    #[allow(clippy::too_many_arguments)]
    fn walk(
        stmts: &[Stmt],
        src: &SourceFile,
        exprs: &ExprTypeTable,
        checked_types: &TypeInterner,
        enums: &EnumTable,
        layouts: &ClassLayoutTable,
        tests: Tests,
        out: &mut Vec<Function>,
        synthesized: &mut Vec<crate::ir::Class>,
    ) {
        let scope = SlotScope {
            layouts,
            exprs,
            checked_types,
            enums,
        };
        for stmt in stmts {
            match &stmt.kind {
                // A namespace scopes names, not storage — the label each
                // method is lowered under already carries the resolved
                // namespace, so this walk only has to reach the declarations
                // inside the block.
                StmtKind::NamespaceDecl(NamespaceDecl {
                    body: Some(block), ..
                }) => walk(
                    &block.stmts,
                    src,
                    exprs,
                    checked_types,
                    enums,
                    layouts,
                    tests,
                    out,
                    synthesized,
                ),
                // An `interface`'s default and private method bodies
                // (`rule:classes/interface-default-methods`,
                // `rule:classes/interface-private-methods`) are ordinary
                // compiled methods — the interface
                // is where they are *declared*, which is all that differs.
                // Every bodiless member is skipped by the same `m.body`
                // check an `abstract` class method already went through.
                //
                // An enum's methods (`rule:enums/an-enum-body-takes-methods-and-constants`)
                // are compiled the same way, with the case's integer as the
                // receiver: see `lower_method_of`. An enum a class or an
                // interface declares is reached through its owner's members.
                //
                // An `extend` block's methods are compiled under the block's
                // label (`rule:classes/an-extend-block-adds-members-to-a-type`),
                // with the receiver of the type they are added to. A static one
                // takes a `0` in slot 0 on every type, as an enum's does.
                StmtKind::ClassDecl(_)
                | StmtKind::InterfaceDecl(_)
                | StmtKind::EnumDecl(_)
                | StmtKind::ExtendDecl(_) => {
                    let members: &[nvs_syntax::ast::ClassMember] = match &stmt.kind {
                        StmtKind::ClassDecl(decl) => &decl.members,
                        StmtKind::InterfaceDecl(decl) => &decl.members,
                        StmtKind::EnumDecl(decl) => &decl.members,
                        StmtKind::ExtendDecl(decl) => &decl.members,
                        _ => &[],
                    };
                    let own = match &stmt.kind {
                        StmtKind::EnumDecl(decl) => Some(enum_receiver(decl, src)),
                        StmtKind::ExtendDecl(decl) => exprs
                            .extend_target(decl.name.span)
                            .and_then(|target| enums.get(target))
                            .map(|info| match info.backing {
                                nvs_types::EnumBacking::Int => EnumRepr::Int,
                                nvs_types::EnumBacking::Uint => EnumRepr::Uint,
                            }),
                        _ => None,
                    };
                    let added = matches!(stmt.kind, StmtKind::ExtendDecl(_));
                    let owned = members.iter().filter_map(|member| match &member.kind {
                        ClassMemberKind::Enum(decl) => {
                            Some((&decl.members[..], Some(enum_receiver(decl, src)), false))
                        }
                        _ => None,
                    });
                    for (members, receiver, added) in
                        std::iter::once((members, own, added)).chain(owned)
                    {
                        for member in members {
                            match &member.kind {
                                ClassMemberKind::Method(m) => {
                                    if m.body.is_none() {
                                        continue; // `abstract` — nothing to lower
                                    }
                                    let receiver = match receiver {
                                        None if added
                                            && m.modifiers.contains(&Modifier::Static) =>
                                        {
                                            Some(EnumRepr::Int)
                                        }
                                        receiver => receiver,
                                    };
                                    let Some(shared_label) = exprs.shared_method_label(m.name)
                                    else {
                                        continue;
                                    };
                                    let label: &str = shared_label;
                                    if !tests.lowers(exprs, label) {
                                        continue;
                                    }
                                    // `rule:iteration/generators`: a body containing `yield` is
                                    // a generator, and becomes a state class and
                                    // its own functions rather than one function
                                    // — see `lower_generator`.
                                    let body = m
                                        .body
                                        .as_ref()
                                        .expect("just checked this declaration has one");
                                    // `rule:testing/mutation-testing`: no mutant is
                                    // made inside test code or `#[NoMutate]` code,
                                    // and each one names this method. See
                                    // `mutate::within`.
                                    let unmutated =
                                        exprs.is_test_code(label) || exprs.is_no_mutate(label);
                                    if nvs_syntax::ast::is_generator_body(body) {
                                        assert!(
                                            receiver.is_none(),
                                            "nvs-ir: `{label}` is an enum method that uses `yield` — \
                                         the parser refuses that as `E0220`"
                                        );
                                        let (mut fns, classes) =
                                            mutate::within(label, unmutated, || {
                                                lower_generator(
                                                    label,
                                                    m,
                                                    src,
                                                    exprs,
                                                    checked_types,
                                                    enums,
                                                )
                                            });
                                        // The factory is the function a call reaches.
                                        if let Some(factory) =
                                            fns.iter_mut().find(|f| *f.name == *label)
                                        {
                                            factory.param_checks = method_param_checks(m, &scope);
                                        }
                                        out.extend(fns);
                                        synthesized.extend(classes);
                                        continue;
                                    }
                                    let mut lowered = mutate::within(label, unmutated, || {
                                        lower_method_of(
                                            shared_label,
                                            m,
                                            receiver,
                                            src,
                                            exprs,
                                            checked_types,
                                            enums,
                                        )
                                    });
                                    lowered.function.param_checks = method_param_checks(m, &scope);
                                    out.push(lowered.function);
                                    out.extend(lowered.anon_fns);
                                    synthesized.extend(lowered.classes);
                                }
                                // `rule:classes/property-hooks`'s property hooks are compiled the
                                // same way, under the label `nvs_types` recorded
                                // for the hook itself — see
                                // `lower_property_hook`. A bodiless hook (an
                                // abstract `get;`) is skipped for exactly the
                                // reason an `abstract` method is.
                                ClassMemberKind::Property(p) => {
                                    // A stored property a block adds has two
                                    // accessors of its own, which use the
                                    // object's added slot.
                                    if added && let Some(stored) = exprs.added_stored(p.name) {
                                        out.extend(lower_added_accessors(
                                            stored,
                                            p,
                                            src,
                                            exprs,
                                            checked_types,
                                            enums,
                                        ));
                                    }
                                    for hook in p.hooks.iter().flatten() {
                                        if hook.body.is_none() {
                                            continue;
                                        }
                                        let Some(label) = exprs.method_label(hook.span) else {
                                            continue;
                                        };
                                        if !tests.lowers(exprs, label) {
                                            continue;
                                        }
                                        let lowered = mutate::within(
                                            label,
                                            exprs.is_no_mutate(label),
                                            || {
                                                lower_property_hook(
                                                    label,
                                                    receiver,
                                                    p,
                                                    hook,
                                                    src,
                                                    exprs,
                                                    checked_types,
                                                    enums,
                                                )
                                            },
                                        );
                                        out.push(lowered.function);
                                        out.extend(lowered.anon_fns);
                                        synthesized.extend(lowered.classes);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut part = pooled_part();
    walk(
        file.stmts,
        file.src,
        exprs,
        checked_types,
        enums,
        layouts,
        tests,
        &mut part.methods,
        &mut part.method_classes,
    );
    // Position zero is the runtime's entry point and keeps the name it
    // was handed; every other file is entered from the `require` site
    // that named it, under the label the check recorded for that site from
    // the same file. That is also the whole of what [`ScriptRole`] asks, so
    // the two are decided together.
    let (name, role) = if at == 0 {
        (script.to_owned(), ScriptRole::Entry)
    } else {
        (
            file_script_label(file.src).to_string(),
            ScriptRole::Required,
        )
    };
    let lowered = mutate::within(&name, false, || {
        lower_script(
            &name,
            file.stmts,
            file.src,
            exprs,
            checked_types,
            enums,
            role,
        )
    });
    part.script.push(lowered.function);
    part.script.extend(lowered.anon_fns);
    part.script_classes.extend(lowered.classes);
    part
}

/// Joins the lowered parts of `files`, in the same order, into one program: the class table,
/// the delegation forwards, the cheaper forms and the ownership pass, which read every
/// function and every layout.
///
/// A part may be an unchanged file's stubs ([`reuse`]). `None` when a pass needs a stub's
/// instructions or a stub's record no longer holds, and the program is lowered again whole.
#[expect(
    clippy::too_many_arguments,
    reason = "the front end's tables, the test switch and what is reused"
)]
fn link(
    parts: Vec<FilePart>,
    files: &[nvs_types::ProgramFile<'_>],
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
    tests: Tests,
    reused: reuse::Reused,
) -> Option<crate::ir::Program> {
    let mut functions = Vec::new();
    let mut synthesized = Vec::new();
    let mut scripts = Vec::new();
    let mut script_classes = Vec::new();
    let mut shape = reuse::Shape::default();
    let mut stubbed = Vec::with_capacity(parts.len());
    let mut script_lens = Vec::with_capacity(parts.len());
    // A kept part's rereads and hand cuts, by file: its file's facts may not be decoded.
    let mut kept_rows = Vec::with_capacity(parts.len());
    for mut part in parts {
        let stub = part
            .methods
            .iter()
            .chain(&part.script)
            .any(Function::is_stub);
        stubbed.push(stub);
        kept_rows.push(stub.then(|| {
            (
                std::mem::take(&mut part.rereads),
                std::mem::take(&mut part.hand_cuts),
            )
        }));
        shape.files.push(reuse::PartShape {
            methods: functions.len()..functions.len() + part.methods.len(),
            script: 0..0,
            method_classes: part.method_classes.clone(),
            script_classes: part.script_classes.clone(),
            rereads: 0..0,
            hand_cuts: 0..0,
        });
        script_lens.push(part.script.len());
        functions.extend(part.methods);
        synthesized.extend(part.method_classes);
        scripts.extend(part.script);
        script_classes.extend(part.script_classes);
    }
    let mut at = functions.len();
    for (file, len) in shape.files.iter_mut().zip(script_lens) {
        file.script = at..at + len;
        at += len;
    }
    functions.extend(scripts);
    synthesized.extend(script_classes);
    let held = crate::ir::Held::of(reused.lowered);
    let scope = SlotScope {
        layouts,
        exprs,
        checked_types,
        enums,
    };
    // An anonymous function's and a method reference's `invoke` recorded its
    // declared types alone, because its lowering has no class layouts.
    for function in &mut functions {
        resolve_pending_checks(&mut function.param_checks, &scope);
    }
    // The functions with no source text — see
    // `synthesized_exception_constructors`. Emitted unconditionally: the
    // exception tree is in every program's class table, so a unit that omitted
    // these would be one where `new LogicError(…)` names a missing target.
    functions.extend(synthesized_exception_constructors());
    // `rule:programs/classes`' `create` methods, one per listed class and `C`.
    // Made here and never in a file's part: two files with the same pair make
    // one method, and every part's range of functions stays where it was.
    let mut creates: Vec<(String, nvs_types::MethodEntry)> = Vec::new();
    let mut made: FxHashSet<(String, String)> = FxHashSet::default();
    for maker in exprs.found_makers() {
        let class = maker.class.to_string();
        if !tests.keeps_type(exprs, &class) {
            continue;
        }
        let method = found_create_method(&maker.params, checked_types);
        if !made.insert((class.clone(), method.clone())) {
            continue;
        }
        let src = files
            .iter()
            .find(|file| file.src.id() == maker.span.file)
            .unwrap_or(&files[0])
            .src;
        let (function, shapes) =
            lower_found_create(maker, &method, src, exprs, checked_types, enums);
        functions.push(function);
        synthesized.extend(shapes);
        let entry: nvs_types::MethodEntry = (
            method.into(),
            class.as_str().into(),
            true,
            false,
            std::sync::Arc::from([]),
            std::sync::Arc::from([]),
        );
        creates.push((class, entry));
    }

    // Copied straight across rather than recomputed: `nvs-types` already
    // resolved the slot order and the supertype set against the class graph,
    // which this crate cannot see — see `crate::ir::Class`.
    // A `#[TestOnly]` type has no row outside `nvs test`, so a lookup by its name finds
    // nothing, as for a class the program never declared.
    let mut classes: Vec<crate::ir::Class> = layouts
        .iter()
        .filter(|(label, _)| tests.keeps_type(exprs, label))
        .map(|(label, layout)| {
            let slots = field_slots(label, layout, layouts, exprs, checked_types, enums);
            crate::ir::Class {
                label: label.to_owned(),
                fields: layout.fields.clone(),
                // `rule:types/erased-member-access`'s erased write reaches *any* class, not just a
                // anonymous object's synthesized one, so every layout carries its
                // slots' representations — see `field_slots`, which answers the
                // `secret` bit off the same join.
                field_reprs: slots.reprs,
                secret_fields: slots.secret,
                // The methods whose declared return carries `secret`, each
                // read off the class that declares the winning entry, so an
                // override's own return type decides.
                secret_returns: layout
                    .methods
                    .iter()
                    .filter(|(name, declaring, ..)| {
                        exprs
                            .secret_returns(declaring)
                            .iter()
                            .any(|s| **s == **name)
                    })
                    .map(|(name, ..)| name.to_string())
                    .collect(),
                // Own methods only: the one reader walks the descriptor's
                // supertypes, which reaches an interface's bodiless methods.
                secret_params: exprs.secret_params(label).to_vec(),
                // `rule:security/reflection-enforces-visibility`'s visibility bit, copied across with the slot
                // order it is aligned to — `nvs_types::layout` decided it where
                // the declaration's keyword still exists.
                public_fields: layout.public_fields.clone(),
                // The bit beside it that tells a `protected` slot from a
                // `private` one, copied for the same reason and aligned to the
                // same order.
                protected_fields: layout.protected_fields.clone(),
                // The `readonly` bit, copied for the same reason and aligned
                // to the same order.
                readonly_fields: layout.readonly_fields.clone(),
                // The `lateinit` bit, aligned to the same order — see
                // `lateinit_fields`.
                lateinit_fields: lateinit_fields(label, layout, exprs),
                // The declared type beside it, aligned to the same slot order
                // and copied for the same reason: the spelling lives where the
                // declaration does.
                field_types: layout.field_types.clone(),
                // The classes each slot admits, resolved by the same join as
                // the representations — see `admitted_classes`.
                field_classes: slots.classes,
                // And the rest of each slot's declared type, which neither the
                // tag nor the classes check — see `deep_check`.
                field_checks: slots.checks,
                // The class's constants, already flattened over its ancestors.
                // Each value is the one the checker folded in the declaring
                // class's scope, since the front end is the only layer that
                // still has the declaration's right-hand side to fold.
                constants: layout
                    .constants
                    .iter()
                    .map(|constant| {
                        let mut constant = constant.clone();
                        if let Some(value) = constant
                            .name_span
                            .and_then(|span| exprs.reflected_value(span))
                        {
                            constant.value = Some(value.clone());
                        }
                        constant.secret |= constant
                            .name_span
                            .is_some_and(|span| exprs.is_secret_constant(span));
                        constant
                    })
                    .collect(),
                // The attach sites beside them, own-only, for the same reason.
                // Each name becomes the full name of the declaration the
                // checker resolved it to, and each field the value the checker
                // folded in the attach site's scope.
                attributes: layout
                    .attributes
                    .iter()
                    .map(|attribute| {
                        let mut attribute = attribute.clone();
                        if let Some(name) = attribute
                            .name_span
                            .and_then(|span| exprs.attribute_name_at(span))
                        {
                            attribute.name = name.to_string();
                        }
                        if let Some(nvs_types::ConstArg::Shape(folded)) =
                            exprs.reflected_value(attribute.span)
                        {
                            for (name, value) in &mut attribute.fields {
                                *value = folded
                                    .iter()
                                    .find(|(field, _)| field == name)
                                    .map(|(_, folded)| folded.clone());
                            }
                        }
                        attribute
                    })
                    .collect(),
                conforms: layout.conforms.clone(),
                // A test method left out of the lowering is left out of the table too, so a
                // dynamic call names no function the unit does not have.
                methods: layout
                    .methods
                    .iter()
                    .filter(|(name, owner, ..)| tests.lowers_member(exprs, owner, name))
                    .cloned()
                    .collect(),
                // The accessors beside them, on the same terms: the front end
                // is the only layer that ever saw the `{ get; set; }` block.
                hooks: layout.hooks.clone(),
                // `rule:core-classes/derive-attribute`'s field list, joined to this class's slot order — the
                // one place both tables are in hand. A field the layout has no
                // slot for is dropped rather than mis-indexed: `nvs_types::derive`
                // has already reported the declaration that caused it, and
                // guessing a slot here would write another property's value under
                // this one's key.
                codec: codec_fields(exprs.codec(label), layout),
                // The row half of the same join, off the same layout — see
                // `crate::ir::Class::db_codec` for why the two lists are two
                // and not one read twice.
                db_codec: codec_fields(exprs.db_codec(label), layout),
                // Whichever format the class declares, and the same number if
                // it declares both: the arity belongs to the `constructor` and
                // not to either mapping.
                ctor_arity: exprs
                    .codec(label)
                    .or_else(|| exprs.db_codec(label))
                    .map_or(0, |codec| codec.ctor_arity),
                // Every declared default that lands in one of this class's slots:
                // its own first, then each ancestor's, so a subclass redeclaring a
                // property wins the slot the two share. A label with no slot for
                // the name is skipped rather than mis-indexed, for the same reason
                // the codec above skips one.
                defaults: property_defaults(label, layout, exprs),
                is_callable: false,
                no_instances: layout.no_instances,
                parent: layout.parent.clone(),
            }
        })
        .collect();
    // Each `create` method joins its class's method table, so a `create()` call
    // finds it by name on the class a row holds.
    if !creates.is_empty() {
        let at: FxHashMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(at, class)| (class.label.as_str(), at))
            .collect();
        let at: Vec<Option<usize>> = creates
            .iter()
            .map(|(class, _)| at.get(class.as_str()).copied())
            .collect();
        for ((_, entry), at) in creates.into_iter().zip(at) {
            if let Some(at) = at {
                classes[at].methods.push(entry);
            }
        }
    }
    // `rule:iteration/generators`'s generator state classes have no source declaration and
    // therefore no `nvs_types::layout` entry — `nvs-ir` synthesizes both the
    // class and its methods, so it is the one thing here that adds to the
    // table rather than copying it.
    classes.extend(synthesized);
    // The label every callable's environment class conforms to, emitted
    // unconditionally for `synthesized_exception_constructors`' reason: a unit
    // that left it out would be one where `$x is callable` names a descriptor
    // the unit does not declare instead of answering `false`. It declares no
    // field and no method, the whole of what it carries being its own identity.
    // See `CALLABLE_MARKER`.
    classes.push(crate::ir::Class {
        label: CALLABLE_MARKER.to_owned(),
        fields: Vec::new(),
        field_reprs: Vec::new(),
        secret_fields: Vec::new(),
        secret_returns: Vec::new(),
        secret_params: Vec::new(),
        public_fields: Vec::new(),
        protected_fields: Vec::new(),
        readonly_fields: Vec::new(),
        lateinit_fields: Vec::new(),
        constants: Vec::new(),
        attributes: Vec::new(),
        field_types: Vec::new(),
        field_classes: Vec::new(),
        field_checks: Vec::new(),
        conforms: Vec::new(),
        methods: Vec::new(),
        hooks: Vec::new(),
        codec: Vec::new(),
        db_codec: Vec::new(),
        ctor_arity: 0,
        defaults: Vec::new(),
        // The marker every callable conforms to is not itself a callable:
        // nothing is ever an instance of it.
        is_callable: false,
        no_instances: true,
        parent: None,
    });
    // One marker supertype per written `callable(...)` signature some `is` in
    // this program tested, each carrying no field and no method for
    // `CALLABLE_MARKER`'s reason: the whole of what one holds is its own
    // identity, which is what the descriptor walk behind
    // `$x is callable(int): string` compares. Which callables conform is in
    // `nvs_types::callables`, because the relation is `is_assignable` itself
    // and needs a `ClassGraph`, a `SignatureTable` and a mutable interner —
    // none of which lowering holds; this reads the answer back off the table
    // and the edges go on each literal's class in `super::anon_fn`.
    classes.extend(exprs.callable_sig_markers().map(|marker| crate::ir::Class {
        label: marker.to_owned(),
        fields: Vec::new(),
        field_reprs: Vec::new(),
        secret_fields: Vec::new(),
        secret_returns: Vec::new(),
        secret_params: Vec::new(),
        public_fields: Vec::new(),
        protected_fields: Vec::new(),
        readonly_fields: Vec::new(),
        lateinit_fields: Vec::new(),
        constants: Vec::new(),
        attributes: Vec::new(),
        field_types: Vec::new(),
        field_classes: Vec::new(),
        field_checks: Vec::new(),
        conforms: Vec::new(),
        methods: Vec::new(),
        hooks: Vec::new(),
        codec: Vec::new(),
        db_codec: Vec::new(),
        ctor_arity: 0,
        defaults: Vec::new(),
        is_callable: false,
        no_instances: true,
        parent: None,
    }));
    // A shape reached as a *field* has no call site to be lowered at, so the
    // class it decodes into is collected off the derived codecs here. A label a
    // literal in this unit also wrote is one class, which the dedup below
    // decides, and it keeps the literal's own slot representations because that
    // entry comes first.
    let mut shape_codecs = shape_codecs(exprs, &mut classes);
    for (label, _) in layouts.iter() {
        if let Some(codec) = exprs.codec(label) {
            nested_shapes(codec, &mut shape_codecs, &mut classes);
        }
    }
    property_shapes(exprs, &mut classes);
    reflected_shapes(&mut classes);
    // Sorted and deduped on the key for the reason the collection itself is not
    // ordered: the table is walked to publish one relocation symbol per entry,
    // and two sites writing one contract are one table.
    shape_codecs.sort_by(|a, b| a.key.cmp(&b.key));
    shape_codecs.dedup_by(|a, b| a.key == b.key);
    // The table behind `iter()` is a hash map, so its order varies run to run.
    // Sorting here is what makes a lowered `Program` — and therefore the
    // `--dump-ir` listing and every snapshot taken of it — reproducible for an
    // unchanged file, the same stability `crate::ids` already guarantees for a
    // statement id.
    classes.sort_by(|a, b| a.label.cmp(&b.label));
    // An anonymous object's synthesized class is keyed on the shape, not the site
    // — see `shape_class_label` — so two bodies both writing `{ x: 1, y: 2 }`
    // each record one. Nothing else here can repeat a label: `layouts` is a
    // map, and an anonymous function's and a generator's class are named for the site.
    //
    // Collapsing the repeats **merges** their slot representations on
    // `Lowering::record_shape_class`'s terms, rather than keeping whichever
    // one sorted first: that function already merges the records one frame
    // makes, and a label is program-wide, so two frames writing `{ x: 1 }` and
    // `{ x: "s" }` have to reach the same degraded tag that one frame writing
    // both does. Keeping the first instead would let the frame a class was
    // sorted out of decide what every other frame's writes are checked
    // against.
    classes.dedup_by(|a, b| {
        if a.label != b.label {
            return false;
        }
        for (have, found) in b.field_reprs.iter_mut().zip(&a.field_reprs) {
            if *have != *found {
                *have = Ty::Tagged;
            }
        }
        true
    });
    // `rule:classes/delegation-by-property`'s `implements I by $field;` forwards: one synthesized
    // method each, and one row each in the delegating class's method table,
    // which is what a receiver typed as the *interface* dispatches through.
    // `nvs_types::Delegation` is where every one of these was decided; this
    // adds the two things only a lowered program has, the function and the
    // row. A name the table already answers is left alone —
    // `rule:classes/delegation-by-property`'s "a class may still write the member by
    // hand, which is an ordinary override and beats the forward", and
    // an inherited body or an `rule:classes/interface-default-methods` interface default on the same
    // terms.
    for delegation in exprs.delegations() {
        let Some(class) = classes
            .iter_mut()
            .find(|class| class.label == delegation.class)
        else {
            continue;
        };
        if class
            .methods
            .iter()
            .any(|(name, _, _, _, _, _)| **name == *delegation.method)
        {
            continue;
        }
        let Some(mut function) = forward_of(delegation, exprs, checked_types) else {
            continue;
        };
        resolve_pending_checks(&mut function.param_checks, &scope);
        // Public: `rule:classes/delegation-by-property` synthesizes a forward for an
        // *interface* member, and an
        // interface has no other visibility to inherit. The names and the
        // written types of the parameters stay empty, because no source text
        // declares the forward. A call by name checks its arguments against
        // the function's own `param_checks`, resolved above.
        class.methods.push((
            delegation.method.as_str().into(),
            delegation.class.as_str().into(),
            true,
            false,
            [].into(),
            [].into(),
        ));
        // The forward has no signature of its own for `exprs.secret_returns`
        // to name, so the record of the delegation says it.
        if delegation.returns_secret {
            class.secret_returns.push(delegation.method.clone());
        }
        functions.push(function);
    }

    // The lowering records each callback form and decides none of them;
    // `crate::forms::run` decides every one before the ownership pass sees
    // the instructions.
    let forms = if cheaper_forms_on() {
        crate::forms::run(&mut functions)?
    } else {
        crate::forms::Ran {
            recorded: Vec::new(),
            by_function: Vec::new(),
        }
    };
    // The same value read twice is a warning alone, so it is found on the
    // written tree and changes nothing that is compiled. A kept part gives its file's rows,
    // and each file lowered now has its own found.
    let mut rereads = Vec::new();
    let mut hand_cuts = Vec::new();
    for ((file, place), kept) in files.iter().zip(&mut shape.files).zip(kept_rows) {
        let (found, cuts) = kept.unwrap_or_else(|| {
            let one = std::slice::from_ref(file);
            (
                crate::rereads::find(one, exprs, checked_types),
                crate::hand_cuts::find(one, exprs),
            )
        });
        place.rereads = rereads.len()..rereads.len() + found.len();
        place.hand_cuts = hand_cuts.len()..hand_cuts.len() + cuts.len();
        rereads.extend(found);
        hand_cuts.extend(cuts);
    }
    // The lowering decides no move; the ownership pass decides every one, and
    // the off switch skips it whole.
    let reusing = stubbed.contains(&true);
    // While a stub is in the program, a lend is linked where its callee and every caller are
    // lowered now. A lent body the last link kept for such a callee is built again, and every
    // callee a function lowered now lent to in the last link must be such a callee.
    let rebuilt = reusing.then(|| reuse::rebuilt(&functions));
    let (kept_lent, kept_callees): (Vec<Function>, Vec<String>) = match &rebuilt {
        Some(rebuilt) => {
            if !reused
                .old_lent_to
                .iter()
                .all(|callee| rebuilt.contains(callee.as_str()))
            {
                return None;
            }
            reused
                .lent
                .into_iter()
                .zip(reused.lent_callees)
                .filter(|(_, callee)| !rebuilt.contains(callee.as_str()))
                .unzip()
        }
        None => (reused.lent, reused.lent_callees),
    };
    let (copies, effects, mut linked) = if in_place_on() {
        let owned = crate::ownership::run(&mut functions, kept_lent, rebuilt.as_ref())?;
        shape.lent_from = owned.lent_from;
        // The bodies built now come first, then the ones the last link kept.
        shape.lent_callees = owned.lent_callees;
        shape.lent_callees.extend(kept_callees.iter().cloned());
        (owned.copies, owned.effects, owned.linked)
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };
    // After the last change of a retain or a release, because it counts them.
    functions.iter_mut().for_each(crate::debug_ends::run);
    drop(rebuilt);
    for (linked, (rows, reads)) in linked.iter_mut().zip(forms.by_function) {
        linked.forms = rows;
        linked.form_reads = reads;
    }
    if reusing
        && !reuse::still_holds(
            &functions,
            &linked,
            &shape,
            &stubbed,
            &reused.old,
            &kept_callees,
        )
    {
        return None;
    }
    Some(crate::ir::Program {
        functions,
        classes,
        statics: static_props(layouts, exprs, checked_types)
            .into_iter()
            .filter(|prop| tests.keeps_type(exprs, &prop.class))
            .collect(),
        shape_codecs,
        enums: enum_shapes(enums)
            .into_iter()
            .filter(|shape| tests.keeps_type(exprs, &shape.label))
            .collect(),
        in_place: in_place_on(),
        cheaper_forms: cheaper_forms_on(),
        mutant_switch: false,
        copies,
        forms: forms.recorded,
        rereads,
        hand_cuts,
        held,
        effects,
        linked,
        shape,
    })
}

/// The forward function of one `implements I by $field;` delegation
/// (`rule:classes/delegation-by-property`), or `None` where none is made. [`link`] and
/// [`by_file`] both call it, after each has found that the class does not already answer the
/// method.
fn forward_of(
    delegation: &nvs_types::Delegation,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> Option<Function> {
    // `rule:classes/an-unwritten-property-read-throws` on the forward's own read: a `lateinit` delegate
    // field (`rule:classes/lateinit`) is the one E0720 admits that no constructor is
    // obliged to fill, and dispatching on what it then holds is what
    // `delegation_forward`'s guard exists to stop.
    let never_written = exprs.read_may_find_unset(&delegation.class, &delegation.field);
    // `rule:classes/revocable-objects`: the forward calls a method of the
    // delegate, so it checks the delegate wherever the program has a
    // revocable class.
    let check_revoked = exprs.has_revocable();
    delegation_forward(delegation, checked_types, never_written, check_revoked)
}

/// Every enum the checker resolved, as the list `nvs-codegen` hands to
/// `nvs_runtime::ClassTable::define_enum` — `rule:enums/reflection`'s whole
/// carriage from the front end to the runtime.
///
/// The table's own entries, unfiltered: a program can ask
/// `Core\Reflect\EnumInfo::of` for a `Core` enum as readily as for one of its
/// own, and the seeded rows are the only source either way. Sorted by label so
/// a unit's roster does not move with a hash map's iteration order, which a
/// golden test would otherwise read as a change.
fn enum_shapes(enums: &EnumTable) -> Vec<crate::ir::Enum> {
    let mut shapes: Vec<_> = enums
        .iter()
        .map(|(qname, info)| crate::ir::Enum {
            label: qname.to_string(),
            unsigned: info.backing == nvs_types::enums::EnumBacking::Uint,
            cases: info
                .cases
                .iter()
                .map(|(name, value)| {
                    let widened = match *value {
                        nvs_types::enums::EnumValue::Int(signed) => i128::from(signed),
                        nvs_types::enums::EnumValue::Uint(unsigned) => i128::from(unsigned),
                    };
                    (name.clone(), widened)
                })
                .collect(),
        })
        .collect();
    shapes.sort_by(|a, b| a.label.cmp(&b.label));
    shapes
}

/// Every inline shape the unit wrote as a type argument, as the table
/// `nvs-codegen` materializes and [`crate::ir::InstKind::ShapeCodecConst`]
/// names an entry of, plus every shape reached through one of their fields.
///
/// Read off the checker's own record of what each call site wrote, rather than
/// collected out of the functions that lowered: a contract is a fact about the
/// program and a lowering walks one function at a time, so two sites writing
/// one shape would otherwise each carry a list and be merged anyway. The
/// ordering and the merge are [`lower_program_reusing`]'s, which is where the shapes
/// reached through a *class's* fields join these.
fn shape_codecs(
    exprs: &ExprTypeTable,
    classes: &mut Vec<crate::ir::Class>,
) -> Vec<crate::ir::ShapeCodec> {
    let mut out: Vec<crate::ir::ShapeCodec> = Vec::new();
    for codec in exprs.shape_codecs() {
        let fields = shape_codec_fields(codec);
        out.push(crate::ir::ShapeCodec {
            key: shape_codec_key(&fields),
            fields,
        });
        nested_shapes(codec, &mut out, classes);
    }
    out
}

/// [`lower_program_reusing`] over a program of exactly one file — the shape a
/// self-contained script and every fixture in this crate's own tests has.
///
/// # Panics
///
/// The same way [`lower_program_reusing`] does.
#[must_use]
pub fn lower_file(
    script: &str,
    stmts: &[Stmt],
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
) -> crate::ir::Program {
    lower_program(
        script,
        &[nvs_types::ProgramFile { src, stmts }],
        exprs,
        checked_types,
        enums,
        layouts,
    )
}

/// Lowers `m` — which must have a body, and whose body must stay within this
/// slice's supported statement/expression shapes (see the crate docs) — to a
/// [`Function`] named `name`. `exprs`/`checked_types` are the
/// `nvs_types::check_program` run's own typed-expression table and type
/// interner — the source of truth for a call's/`new`'s resolved target (see
/// [`ExprInfo`] and the crate docs' "design choices" section).
///
/// `Function::params`' index 0 is always the implicit receiver (`$this`),
/// seeded into `Env` here before any explicit parameter — see
/// [`Function::params`](crate::ir::Function::params)'s own doc comment and
/// the crate docs' design-choices section for why every lowered method
/// carries it unconditionally.
///
/// # Panics
///
/// Panics, naming the unsupported shape, if `m` has no body or its body
/// leaves this slice's scope. This is not a diagnostic: callers are expected
/// to have already run `nvs_types::check_program` — with the very `exprs`/
/// `checked_types` passed here — and to only route programs within scope
/// through this function until lowering widens.
#[must_use]
pub fn lower_method(
    name: &str,
    m: &MethodMember,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> Lowered {
    let name: std::sync::Arc<str> = std::sync::Arc::from(name);
    lower_method_of(&name, m, None, src, exprs, checked_types, enums)
}

/// The representation of an enum's cases, read from its `: uint` clause: the
/// receiver an enum method is compiled with.
/// `src`'s name as one shared string, which every frame label and raise site
/// of the file's functions shares.
///
/// A thread keeps the last name it shared and gives it again while the text
/// is the same, so a file's lowering makes one copy however many functions it
/// has. **Cost:** per lowering thread, one file name, for its life.
fn shared_file_name(src: &SourceFile) -> std::sync::Arc<str> {
    LAST_FILE_NAME.with_borrow_mut(|last| match last {
        Some(name) if **name == *src.name() => std::sync::Arc::clone(name),
        _ => std::sync::Arc::clone(last.insert(std::sync::Arc::from(src.name()))),
    })
}

fn enum_receiver(decl: &nvs_syntax::ast::EnumDecl, src: &SourceFile) -> EnumRepr {
    match &decl.backing {
        Some(ty) if span_text(src, ty.span) == "uint" => EnumRepr::Uint,
        _ => EnumRepr::Int,
    }
}

/// [`lower_method`] for a method of a class or an interface (`receiver` is
/// `None`) or of an enum (`Some`, the representation of its cases).
///
/// An enum method's parameter 0 is the case's integer, and the enum has no
/// descriptor (`rule:enums/an-enum-body-takes-methods-and-constants`). An
/// instance method binds `$this` to that integer. A static one takes a `0`
/// its caller passes, which nothing reads, so every call keeps one convention.
pub(crate) fn lower_method_of(
    name: &std::sync::Arc<str>,
    m: &MethodMember,
    receiver: Option<EnumRepr>,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> Lowered {
    let ret_ty = m
        .return_type
        .as_ref()
        .map_or(Ty::Void, |t| lower_decl_type(t, exprs, checked_types));
    let mut low = Lowering::of_method(name, src, ret_ty, exprs, checked_types, enums);
    // The entry poll's site is the method's name, the first line of the method. So the base line
    // of its sites moves with the method, and a line added above it moves no offset.
    low.cur_stmt_span = m.name;
    let entry = low.new_block();
    let mut cur = entry;
    // Room for the receiver and every parameter, so binding them grows nothing.
    let bound = m.params.len() + 1;
    let mut env = low.fresh_env(bound);
    let mut param_tys = pooled_params(bound);

    // The implicit receiver, always parameter index 0 — seeded
    // unconditionally, the same way `nvs_types::check.rs`'s `check_method`
    // seeds `$this` into its own `LocalScope` regardless of a `static`
    // modifier (see that function's own comment for why: a static method's
    // body referencing `$this` is a distinct, unrelated diagnostic, not this
    // crate's concern). `nvs-ir` never lowers a free function — every
    // `MethodMember` it reaches belongs to a class per `rule:classes/no-free-functions-or-constants` — so there is
    // no case where a receiver truly doesn't exist. This is the "implicit
    // first parameter" shape from the crate docs' design-choices section,
    // chosen over a receiver-only special case so `ExprKind::MethodCall`'s
    // `$this`/an arbitrary receiver both flow through the ordinary
    // `ExprKind::Variable`/`Env` lookup path with no new machinery.
    //
    // A `static` method has no `$this` to put there, so that slot carries the
    // *called* class instead — late static binding's whole mechanism, and the
    // reason it costs no second parameter and no second call convention. See
    // `nvs_runtime::object`'s module docs, which own the decision.
    let is_static = m.modifiers.contains(&Modifier::Static);
    // The checked build's tests at entry, emitted once every parameter is bound.
    let mut entry_checks = Vec::new();
    // Every build's tests at entry: one per `covariant` parameter.
    let mut covariant_checks = Vec::new();
    let recv_ty = match (receiver, is_static) {
        (Some(_), true) => Ty::Int,
        (Some(repr), false) => Ty::Enum(repr),
        (None, true) => Ty::ClassDesc,
        (None, false) => Ty::Object,
    };
    let (this_v, _) = low.emit(entry, recv_ty, InstKind::Param(0));
    param_tys.push(recv_ty);
    if receiver.is_some() {
        if !is_static {
            env.bind("this", (this_v, recv_ty));
        }
    } else if is_static {
        low.lsb = Some(this_v);
    } else {
        env.bind("this", (this_v, Ty::Object));
        low.this = Some(this_v);
    }

    for (i, p) in m.params.iter().enumerate() {
        let decl_ty = p.ty.as_ref().unwrap_or_else(|| {
            panic!("`rule:types/declaration`: every parameter has a declared type")
        });
        // A promoted `covariant` parameter is tested on entry like any other,
        // before the store into its property below: a `new static(...)` in
        // the parent can pass the parent's wider type.
        let covariant = p.covariant.then(|| {
            exprs.declared_ty(decl_ty.span).unwrap_or_else(|| {
                panic!("nvs-ir: the checker records the type of every `covariant` parameter")
            })
        });
        // `...$rest`'s declared type is what each trailing *argument* is
        // checked against; the slot itself receives the one array
        // `Lowering::lower_variadic_tail` collected them into, which is what
        // the caller has always passed. `nvs_types::check` binds the body's
        // own name at `array<` that `>` for the same reason.
        let ty = match p.variadic {
            true => Ty::Array,
            false => lower_decl_type(decl_ty, exprs, checked_types),
        };
        // +1: index 0 is always the implicit receiver seeded above.
        let index = u32::try_from(i + 1).expect("far more parameters than a call could ever take");
        let pname = strip_sigil(span_text(src, p.name));
        // `inout $x` — the incoming slot holds the address of one caller-staged
        // `Value` cell rather than a value of the declared type, so the
        // binding is a `Ty::Ref` and the declared type is remembered as the
        // *pointee*: every read of the parameter becomes an
        // `InstKind::RefLoad` at that type and every write an
        // `InstKind::RefStore`. See `Ty::Ref` for the whole representation.
        //
        // A plain `covariant` parameter's slot is read at `Ty::Tagged`: a call
        // through the parent wrote the parent's wider type there, and every
        // argument slot carries its tag. The entry test untags it once it passed.
        let bound_ty = if p.inout {
            low.ref_locals.insert(pname.to_owned(), ty);
            Ty::Ref
        } else if covariant.is_some() && !p.variadic {
            Ty::Tagged
        } else {
            ty
        };
        let (v, _) = low.emit(entry, bound_ty, InstKind::Param(index));
        if let Some(declared) = covariant {
            covariant_checks.push(CovariantParam {
                name: pname.to_owned(),
                declared,
                narrow: ty,
                value: v,
                kind: match (p.inout, p.variadic) {
                    (true, _) => CovariantKind::Inout,
                    (false, true) => CovariantKind::Variadic,
                    (false, false) => CovariantKind::Plain,
                },
                span: p.name,
            });
        } else if !p.inout
            && !p.variadic
            && let Some(declared) = exprs.declared_ty(decl_ty.span)
        {
            entry_checks.push(((v, bound_ty), declared, pname, p.name));
        }
        env.bind(pname, (v, bound_ty));
        param_tys.push(bound_ty);
    }
    // The entry poll and its stack check, once every parameter is bound, so a
    // stop here releases the arguments (`rule:errors/stack-depth`).
    low.emit_safepoint(entry, &env);

    // `rule:errors/a-use-of-deprecated-code-may-log-or-throw`: a deprecated
    // method checks on entry, so a call through an interface or a dynamic
    // call is checked too.
    if let Some(check) = exprs.deprecated_entry(m.name) {
        low.emit_deprecation_checks(entry, std::slice::from_ref(check), &env);
    }

    // Before the promoted stores, so a property only ever receives a value
    // that passed.
    for check in covariant_checks {
        low.emit_covariant_check(check, name, &mut env, &mut cur);
    }

    // PHP 8's constructor promotion: the parameter *is* the property, so the
    // store the author did not write is emitted here, before the body, in
    // declaration order. See `promoted_stores`.
    if let Some(class) = name
        .rsplit_once("::")
        .and_then(|(class, method)| (method == "constructor" && !is_static).then_some(class))
    {
        promoted_stores(&mut low, cur, class, m, src, &mut env);
    }

    for (read, declared, pname, span) in entry_checks {
        // A parameter is the frame's own variable, which the stop's edge
        // already releases.
        low.emit_type_check(
            (read, false),
            declared,
            false,
            span,
            &format_args!("parameter `${pname}`"),
            &mut env,
            &mut cur,
        );
    }

    let body = m.body.as_ref().expect(
        "lower_method requires a method with a body — nothing to lower for an abstract one",
    );
    if let Some(debug) = &mut low.debug {
        debug.plain_return = !may_return_secret(m.return_type.as_ref(), exprs, checked_types);
    }
    low.lower_stmts(&body.stmts, &mut cur, &mut env);
    // No explicit final `return` — the fallback seals whatever block is still
    // open. Nothing transfers out on this path (there is no return value), so
    // every refcounted local still live here gets released, same as an
    // explicit `return;`.
    if !low.is_terminated(cur) {
        low.release_all_locals(cur, &env, None);
        low.seal(cur, Terminator::Return(None));
    }
    low.recycle_env(env);
    low.into_lowered(name, param_tys, entry)
}

/// [`crate::ir::Function::param_checks`] for method `m`: each declared
/// parameter's admitted classes and check, from the builder a property slot's
/// come from ([`field_slots`]).
///
/// A variadic parameter receives one array, so its check is an array of the
/// declared element type. A `covariant` parameter has neither entry: its own
/// entry test runs on every call. An `inout` parameter has neither, because a
/// call by name cannot pass one.
fn method_param_checks(m: &MethodMember, scope: &SlotScope<'_>) -> crate::ir::ParamChecks {
    let mut out = crate::ir::ParamChecks::default();
    for p in &m.params {
        let declared =
            p.ty.as_ref()
                .and_then(|ty| scope.exprs.declared_ty(ty.span))
                .filter(|_| !p.covariant && !p.inout);
        let (classes, check) = match declared {
            Some(element) if p.variadic => match slot_check(element, scope) {
                SlotCheck::Any => (None, None),
                element => (None, Some(SlotCheck::Array(Box::new(element)))),
            },
            Some(id) => param_check(id, scope),
            None => (None, None),
        };
        out.classes.push(classes);
        out.checks.push(check);
    }
    out
}

/// One parameter's admitted classes and check, for declared type `id`.
fn param_check(
    id: TypeId,
    scope: &SlotScope<'_>,
) -> (Option<Vec<std::sync::Arc<str>>>, Option<SlotCheck>) {
    (
        admitted_classes(id, scope.layouts, scope.checked_types),
        deep_check(id, scope),
    )
}

/// Turns [`crate::ir::ParamChecks::pending`] into the admitted classes and
/// checks, now that the layouts are at hand.
fn resolve_pending_checks(checks: &mut crate::ir::ParamChecks, scope: &SlotScope<'_>) {
    if checks.pending.is_empty() {
        return;
    }
    for declared in std::mem::take(&mut checks.pending) {
        let (classes, check) = declared.map_or((None, None), |id| param_check(id, scope));
        checks.classes.push(classes);
        checks.checks.push(check);
    }
}

/// One `covariant` parameter's entry test, collected while [`lower_method`]
/// binds the parameters and emitted once all of them are bound
/// (`rule:classes/a-covariant-type-is-checked-where-a-value-enters`).
struct CovariantParam {
    /// The variable, without its `$`.
    name: String,
    /// The narrower type the parameter declares.
    declared: TypeId,
    /// What that type lowers to, which the body reads.
    narrow: Ty,
    /// The slot: a [`Ty::Tagged`] value, an `inout` cell or a variadic array.
    value: ValueId,
    kind: CovariantKind,
    span: Span,
}

/// Where a `covariant` parameter's value is, and so what its test reads.
enum CovariantKind {
    /// The slot itself, read at [`Ty::Tagged`].
    Plain,
    /// The caller's cell, read once on entry.
    Inout,
    /// Each element of the array the variadic arguments were collected into.
    Variadic,
}

impl Lowering<'_> {
    /// Tests one `covariant` parameter against its narrower type before the
    /// body runs, and throws a `LogicError` naming the method, the parameter,
    /// the type and what the value is when it fails. A plain parameter is
    /// then untagged to the representation the body reads it at.
    ///
    /// Costs one class or tag test per call, and one per element of a
    /// variadic one. The test only reads the value, so the parameter's own
    /// release at each exit, the throwing one included, still covers it.
    fn emit_covariant_check(
        &mut self,
        check: CovariantParam,
        method: &str,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let shape = expr::test_shape(check.declared, self.exprs, self.checked_types, self.enums)
            .unwrap_or_else(|| {
                panic!(
                    "nvs-ir: `E0883` keeps a `covariant` type to one `is` can test, and `{}` \
                     has no test",
                    self.checked_types.describe(check.declared)
                )
            });
        let span = check.span;
        let mark = self.temporaries_mark();
        let (holds, got, lead) = match check.kind {
            CovariantKind::Plain => {
                let (holds, _) =
                    self.emit_test_shape(shape, check.value, Ty::Tagged, span, env, cur);
                (holds, check.value, "The argument is")
            }
            CovariantKind::Inout => {
                let (loaded, _) =
                    self.emit(*cur, Ty::Tagged, InstKind::RefLoad { slot: check.value });
                // A field's `get` hook can replace what the caller's slot has.
                if shape.runs_other_code() {
                    self.emit_retain(*cur, loaded);
                    self.own_temporary(loaded);
                }
                let (holds, _) = self.emit_test_shape(shape, loaded, Ty::Tagged, span, env, cur);
                (holds, loaded, "The variable passed is")
            }
            CovariantKind::Variadic => {
                let (holds, witness) = self.emit_every_element_with(
                    shape,
                    check.value,
                    Ty::Array,
                    true,
                    span,
                    env,
                    cur,
                );
                let witness = witness.expect("the walk gives a witness when it is asked for one");
                (holds, witness, "One of the arguments is")
            }
        };
        let failed = self.new_block();
        let passed = self.new_block();
        let passed_edge = self.ids.next_edge(span);
        let failed_edge = self.ids.next_edge(span);
        self.seal(
            *cur,
            Terminator::Branch {
                cond: holds,
                then_block: passed,
                then_edge: passed_edge,
                else_block: failed,
                else_edge: failed_edge,
            },
        );
        let message = format!(
            "The parameter `${}` of `{method}` has the type `{}`. {lead}",
            check.name,
            self.checked_types.describe(check.declared)
        );
        let (message, _) = self.emit(failed, Ty::Str, InstKind::ConstStr(message));
        self.emit_fallible(
            failed,
            Ty::Tagged,
            InstKind::HelperCall {
                helper: Helper::CovariantRejected,
                args: crate::ir::Args::from([message, got]),
            },
            env,
        );
        // The helper always throws, so this edge is never taken. It seals the
        // block the way every block is sealed.
        self.seal(failed, Terminator::Jump(passed));
        *cur = passed;
        self.release_temporaries_since(mark, passed);
        if matches!(check.kind, CovariantKind::Plain) && check.narrow != Ty::Tagged {
            let (narrowed, _) = self.emit(
                passed,
                check.narrow,
                InstKind::Untag {
                    operand: check.value,
                },
            );
            env.bind(&check.name, (narrowed, check.narrow));
        }
    }
}

/// Emits the field store each promoted constructor parameter stands for —
/// `constructor(public int $n)` being exactly `constructor(int $n) { $this->n
/// = $n; }` with the assignment supplied here rather than written.
///
/// Emitted into the entry block, ahead of the body, so a constructor that
/// reads `$this->n` reads what it was passed, and in declaration order, which
/// is the order the author would have written the assignments in.
///
/// Two halves of [`Lowering::lower_reassignment`]'s property policy apply and
/// one does not. The **retain** does: a compiled method owns its parameters
/// and releases each at every exit, so the slot needs a reference of its own.
/// The **coercion** does not, because a promoted parameter's declared type is
/// the property's declared type — one declaration, one representation. Nor
/// does the **release of the old value**: this is the first store this slot
/// ever sees, the instance having been allocated by the `new` that reached
/// this call, so there is nothing there to drop.
///
/// The guard and the observer run as they do for the written store
/// (`rule:classes/property-guard-runs-before-the-write`,
/// `rule:classes/property-observer-pipeline`): `beforePropertySet` before the
/// slot is written, so a throw leaves it unwritten, and `onPropertySet` after.
/// `onPropertyChanged` is last and runs with no comparison, because the slot had
/// no value before. `nvs_types` records all three at the parameter's name
/// ([`nvs_types::expr_table::ExprTypeTable::promoted_pipeline`]), and a class
/// that implements none records nothing, so its store is the one slot write.
///
/// A `static` method cannot be a constructor and is not asked; a parameter
/// with no visibility keyword declares nothing
/// ([`nvs_syntax::ast::Param::is_promoted`]).
fn promoted_stores(
    low: &mut Lowering<'_>,
    entry: BlockId,
    class: &str,
    m: &MethodMember,
    src: &SourceFile,
    env: &mut Env,
) {
    let this = low
        .this
        .expect("an instance method's receiver is seeded before its parameters");
    // One shared copy of the class's name for every store, made at the first.
    let mut shared_class: Option<std::sync::Arc<str>> = None;
    for p in m.params.iter().filter(|p| p.is_promoted()) {
        let field = strip_sigil(span_text(src, p.name));
        let Some(&(v, ty)) = env.get(field) else {
            continue; // the binding above skipped it; nothing to store
        };
        let pipeline = low.exprs.promoted_pipeline(p.name).cloned();
        // The parameter is this frame's own and is released at every exit, a
        // throwing one included, so the guard is handed it as not fresh.
        if let Some(calls) = pipeline.as_ref().and_then(|p| p.guard.as_ref()) {
            low.emit_guard_call(
                entry,
                this,
                Ty::Object,
                field,
                Some((v, ty, false)),
                None,
                calls.set.as_deref(),
                env,
            );
        }
        // A subclass that declares the property `covariant` reaches this
        // store through `parent::constructor(...)`. The parameter is this
        // frame's own, so the test is handed it as not fresh.
        if low.exprs.is_covariant_write(p.name) {
            let mut at = entry;
            low.emit_covariant_property_check(this, (class, field), (v, ty, false), env, &mut at);
        }
        if ty.is_refcounted() {
            low.emit_retain(entry, v);
        }
        let shared = std::sync::Arc::clone(shared_class.get_or_insert_with(|| class.into()));
        low.emit_field_set(entry, this, shared, field.into(), v);
        if let Some(calls) = pipeline.as_ref().and_then(|p| p.observer.as_ref()) {
            low.emit_observer_call(
                entry,
                this,
                Ty::Object,
                field,
                v,
                ty,
                "onPropertySet",
                calls.set.as_deref(),
                env,
            );
        }
        // The frame owns the receiver and the parameter until it returns, so
        // `onPropertySet` can free neither.
        if let Some(call) = pipeline.as_ref().and_then(|p| p.change.as_ref()) {
            low.emit_observer_call(
                entry,
                this,
                Ty::Object,
                field,
                v,
                ty,
                "onPropertyChanged",
                call.changed.as_deref(),
                env,
            );
        }
    }
}

/// Lowers one of `p`'s `rule:classes/property-hooks` property hooks to a [`Function`] named `name` — which must be the
/// label `nvs_types::signatures::hook_label` spelled for it, since a `set`
/// hook's short form recovers the declaring class's own label back out of it.
///
/// A hook is an ordinary compiled function, deliberately: it takes the same
/// implicit receiver in parameter slot 0 that [`lower_method`] gives every
/// method, it releases that receiver at every exit under the same
/// convention, and it is reached through the same [`InstKind::Call`]. That is
/// the whole reason a hooked property access costs no new instruction, no new
/// calling convention and no dispatch table entry — see
/// [`ExprInfo::HookedProperty`], which is where a *read* or *write* turns
/// into a call to one of these.
///
/// Everything the two accessors differ in:
///
/// - **`get`** returns the property's declared type; **`set`** returns
///   nothing and takes the incoming value as parameter slot 1, named by the
///   declaration or, left implicit, by `nvs_types::HOOK_VALUE_PARAM`.
/// - **The short `=> expr;` body** means "return this" for `get` and "store
///   this" for `set`, matching PHP 8.4. The store is emitted here rather than
///   desugared into the AST, because there is no AST node to desugar into.
/// - A `set` hook's store names the *backing slot* directly. Inside a hook,
///   the property is always its own storage — `nvs_types::Ctx::current_hook`
///   is what keeps the checker from recording a re-entrant
///   [`ExprInfo::HookedProperty`] for it.
///
/// # Panics
///
/// The same way [`lower_method`] does, plus: if `name` is not a hook label
/// and the hook needs the declaring class back out of it.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "`lower_method_of`'s shape: the label, the receiver's kind, the \
              declaration and hook, and the four tables every lowering reads"
)]
pub fn lower_property_hook(
    name: &str,
    receiver: Option<EnumRepr>,
    p: &nvs_syntax::ast::PropertyMember,
    hook: &nvs_syntax::ast::PropertyHook,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> Lowered {
    use nvs_syntax::ast::{PropertyHookBody, PropertyHookKind};

    let prop_ty = lower_decl_type(&p.ty, exprs, checked_types);
    let is_set = hook.kind == PropertyHookKind::Set;
    let ret_ty = if is_set { Ty::Void } else { prop_ty };
    let mut low = Lowering::new(name, Some(name), src, ret_ty, exprs, checked_types, enums);
    // As a method's: the hook's own line is the base line of its sites.
    low.cur_stmt_span = hook.span;
    let entry = low.new_block();
    let mut cur = entry;
    let mut env = Env::default();
    // A computed property an `extend` block adds to an enum reads the case's
    // integer as `$this`, as an enum method does (`lower_method_of`).
    let recv_ty = receiver.map_or(Ty::Object, Ty::Enum);
    let mut param_tys = vec![recv_ty];

    let (this_v, _) = low.emit(entry, recv_ty, InstKind::Param(0));
    env.bind("this", (this_v, recv_ty));
    if receiver.is_none() {
        low.this = Some(this_v);
    }

    if is_set {
        let (pname, pty) = match &hook.param {
            Some(param) => (
                strip_sigil(span_text(src, param.name)).to_owned(),
                param
                    .ty
                    .as_ref()
                    .map_or(prop_ty, |t| lower_decl_type(t, exprs, checked_types)),
            ),
            None => (nvs_types::HOOK_VALUE_PARAM.to_owned(), prop_ty),
        };
        let (v, _) = low.emit(entry, pty, InstKind::Param(1));
        env.bind(&pname, (v, pty));
        param_tys.push(pty);
    }
    low.emit_safepoint(entry, &env);

    let entry_set = is_set
        .then(|| exprs.added_stored(p.name))
        .flatten()
        .map(|stored| std::sync::Arc::<str>::from(stored.set.as_str()));
    match &hook.body {
        Some(PropertyHookBody::Block(block)) => low.lower_stmts(&block.stmts, &mut cur, &mut env),
        // A stored property an `extend` block adds keeps its value in the
        // object's added slot, so the hook stores through the entry's `set`
        // accessor. The call takes over one reference to `$this` and the value.
        Some(PropertyHookBody::Expr(e)) if let Some(target) = entry_set.clone() => {
            let (v, _) = low.lower_expr(e, Some(prop_ty), &mut env, &mut cur);
            if prop_ty.is_refcounted() && low.sole_operand_borrowed(e) {
                low.emit_retain(cur, v);
            }
            low.emit_retain(cur, this_v);
            low.emit_fallible(
                cur,
                Ty::Void,
                InstKind::Call {
                    target,
                    receiver: Some(this_v),
                    args: crate::ir::Args::from([v]),
                },
                &env,
            );
        }
        Some(PropertyHookBody::Expr(e)) if is_set => {
            let class: std::sync::Arc<str> = nvs_types::signatures::hook_label_class(name)
                .unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: `{name}` is not a hook label, so the class whose slot a \
                         `set => expr;` hook stores into cannot be recovered from it"
                    )
                })
                .into();
            let field = strip_sigil(span_text(src, p.name)).to_owned();
            let (v, _) = low.lower_expr(e, Some(prop_ty), &mut env, &mut cur);
            if prop_ty.is_refcounted() && low.sole_operand_borrowed(e) {
                low.emit_retain(cur, v);
            }
            // Store, then release, so a `finally` the release runs reads the
            // new value.
            let old_v = prop_ty.is_refcounted().then(|| {
                low.emit(
                    cur,
                    prop_ty,
                    InstKind::FieldGet {
                        object: this_v,
                        class: class.clone(),
                        field: field.as_str().into(),
                    },
                )
                .0
            });
            low.emit_field_set(cur, this_v, class, field.into(), v);
            if let Some(old_v) = old_v {
                low.emit_release(cur, old_v);
            }
        }
        Some(PropertyHookBody::Expr(e)) => {
            let (v, ty) = low.lower_expr(e, Some(ret_ty), &mut env, &mut cur);
            if ty.is_refcounted() && low.sole_operand_borrowed(e) {
                low.emit_retain(cur, v);
            }
            if !low.is_terminated(cur) {
                low.release_all_locals(cur, &env, None);
                low.seal(cur, Terminator::Return(Some(v)));
            }
        }
        None => unreachable!("lower_property_hook is only called for a hook with a body"),
    }
    if !low.is_terminated(cur) {
        low.release_all_locals(cur, &env, None);
        low.seal(cur, Terminator::Return(None));
    }
    low.into_lowered(name, param_tys, entry)
}

/// The two accessors of a stored property an `extend` block adds
/// (`rule:classes/an-added-property-lives-in-one-hidden-slot`), under the
/// `get` and `set` labels `stored` names. Every access is recorded as a
/// hooked property's, so every read and write form calls one of these.
///
/// The `get` accessor reads the entry of the object's added slot. Before the
/// first write it gives the declared default, `null` for a `?T` with none,
/// and throws for `lateinit`, as an unwritten class property does
/// (`rule:classes/an-unwritten-property-read-throws`). The `set` accessor
/// writes the entry.
///
/// **What it costs:** a direct call and one or two helper calls per access,
/// and no memory per call. The value is the object's, in the array its added
/// slot holds.
pub fn lower_added_accessors(
    stored: &nvs_types::expr_table::AddedStored,
    p: &nvs_syntax::ast::PropertyMember,
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
) -> [Function; 2] {
    let prop_ty = lower_decl_type(&p.ty, exprs, checked_types);
    let field = strip_sigil(span_text(src, p.name)).to_owned();
    let index = i64::try_from(stored.index).expect("far fewer added properties than i64::MAX");

    // get
    let get = {
        let name = stored.get.as_str();
        let mut low = Lowering::new(name, Some(name), src, prop_ty, exprs, checked_types, enums);
        let entry = low.new_block();
        let mut env = Env::default();
        let (this_v, _) = low.emit(entry, Ty::Object, InstKind::Param(0));
        env.bind("this", (this_v, Ty::Object));
        low.this = Some(this_v);
        low.emit_safepoint(entry, &env);
        let (index_v, _) = low.emit(entry, Ty::Int, InstKind::ConstInt(index));
        let mut cur = entry;
        if let Some(default) = stored.default.as_ref().filter(|_| !stored.lateinit) {
            let (has, _) = low.emit_fallible(
                entry,
                Ty::Bool,
                InstKind::HelperCall {
                    helper: Helper::AddedHas,
                    args: crate::ir::Args::from([this_v, index_v]),
                },
                &env,
            );
            let written = low.new_block();
            let unwritten = low.new_block();
            let then_edge = low.ids.next_edge(p.name);
            let else_edge = low.ids.next_edge(p.name);
            low.seal(
                entry,
                Terminator::Branch {
                    cond: has,
                    then_block: written,
                    then_edge,
                    else_block: unwritten,
                    else_edge,
                },
            );
            let (v, ty) = low.emit_const_arg(default, Some(prop_ty), &mut env, unwritten);
            let v = low.coerce(unwritten, v, ty, prop_ty, &mut env);
            low.release_all_locals(unwritten, &env, None);
            low.seal(unwritten, Terminator::Return(Some(v)));
            cur = written;
        }
        let mark = low.temporaries_mark();
        let (name_v, _) = if stored.lateinit {
            low.emit(cur, Ty::Str, InstKind::ConstStr(field.clone()))
        } else {
            low.emit(cur, Ty::Null, InstKind::ConstNull)
        };
        if stored.lateinit {
            low.own_temporary(name_v);
        }
        let (v, _) = low.emit_fallible(
            cur,
            prop_ty,
            InstKind::HelperCall {
                helper: Helper::AddedGet,
                args: crate::ir::Args::from([this_v, index_v, name_v]),
            },
            &env,
        );
        low.release_temporaries_since(mark, cur);
        low.release_all_locals(cur, &env, None);
        low.seal(cur, Terminator::Return(Some(v)));
        low.into_lowered(name, vec![Ty::Object], entry).function
    };

    // set
    let set = {
        let name = stored.set.as_str();
        let mut low = Lowering::new(name, Some(name), src, Ty::Void, exprs, checked_types, enums);
        let entry = low.new_block();
        let mut env = Env::default();
        let (this_v, _) = low.emit(entry, Ty::Object, InstKind::Param(0));
        env.bind("this", (this_v, Ty::Object));
        low.this = Some(this_v);
        let (value_v, _) = low.emit(entry, prop_ty, InstKind::Param(1));
        env.bind(nvs_types::HOOK_VALUE_PARAM, (value_v, prop_ty));
        low.emit_safepoint(entry, &env);
        let (index_v, _) = low.emit(entry, Ty::Int, InstKind::ConstInt(index));
        let landing = low.landing_block(&env);
        low.blocks[entry.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::HelperCall {
                helper: Helper::AddedSet,
                args: crate::ir::Args::from([this_v, index_v, value_v]),
            },
            on_error: Some(landing),
            raise_site: None,
        });
        low.release_all_locals(entry, &env, None);
        low.seal(entry, Terminator::Return(None));
        low.into_lowered(name, vec![Ty::Object, prop_ty], entry)
            .function
    };
    [get, set]
}

/// Who enters a script frame — which is the whole of what a file that runs
/// out of statements answers with.
///
/// The two rules cited below disagree here on purpose, and neither value is derivable
/// from the other at run time: by the time a `spawn script` child's answer
/// reaches `nvs_host::Isolate`'s join it is one `Value`, and an explicit
/// `return 1` is indistinguishable from a fall-through. So the difference is
/// spelled once, where the frame is lowered and its caller is still known.
///
/// - [`ScriptRole::Required`] — `rule:statements/a-require-expression-is-mixed`'s `1`, which is PHP's own answer for an `include` of a file that
///   never `return`s, kept for the construct PHP has.
/// - [`ScriptRole::Entry`] — `null`, "the value every Novis function without
///   a `return` produces"
///   (`rule:security/isolate-failure-is-a-value`, which names it *deliberately
///   not* `require`'s `1`). The
///   entry frame is the one a `spawn script` child is, so this is the child's
///   answer; under `nvs run` nothing reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptRole {
    /// The program's own entry file — position zero, and what an isolate runs.
    Entry,
    /// A file some `require` site named, entered under that site's label.
    Required,
}

/// Lowers a file's own top-level statements into one synthesized function
/// — `rule:statements/storage-that-outlives-a-call`'s "the
/// script body is a function, so its variables are locals". `name` is the
/// label the listing/a future codegen symbol table uses; the caller picks
/// it, exactly as for [`lower_method`].
///
/// Everything that differs from [`lower_method`]:
///
/// - **No implicit receiver.** A script frame has no `$this`, so parameter
///   index 0 is not reserved and `params` is empty — matching
///   `nvs_types::check`'s own script frame, which seeds `$this` only when
///   there is an enclosing class.
/// - **The return representation is [`Ty::Tagged`], and `role` decides what
///   running out of statements hands back.** A top-level `return` hands a
///   value back to whatever entered the file, and
///   `rule:statements/require-is-the-only-inclusion-construct`
///   types that boundary `mixed`. Where the statements run out instead, the
///   seal is [`ScriptRole`]'s answer — the tagged `1` for a `require`, `null`
///   for the entry frame — and never the `Terminator::Return(None)`
///   `lower_method` uses, a `Ty::Tagged` frame owing its caller a value on
///   every exit.
///
/// Declarations are skipped rather than lowered: a class's methods are
/// lowered separately, one [`lower_method`] call each. A
/// `namespace X { ... }` block's *own* top-level statements are not skipped
/// — a namespace scopes names, not storage, so they belong to this same one
/// frame, which is exactly how `nvs_types::check::check_stmts` threads its
/// own [`Env`] through them.
pub fn lower_script(
    name: &str,
    stmts: &[Stmt],
    src: &SourceFile,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    role: ScriptRole,
) -> Lowered {
    let ret_ty = Ty::Tagged;
    let mut low = Lowering::new(name, None, src, ret_ty, exprs, checked_types, enums);
    let entry = low.new_block();
    let mut cur = entry;
    let mut env = Env::default();

    // The same function-entry poll `lower_method` emits. A script frame has
    // no parameters, so its landing block has nothing to release.
    low.emit_safepoint(entry, &env);

    low.lower_script_stmts(stmts, &mut cur, &mut env);
    if !low.is_terminated(cur) {
        low.release_all_locals(cur, &env, None);
        // Whoever entered the frame decides what running out of statements
        // means, and the two rules disagree on purpose — see [`ScriptRole`].
        // Either way the seal is a value rather than the
        // `Terminator::Return(None)` `lower_method` uses: a `Ty::Tagged`
        // frame always hands a value back, and the one place that would
        // otherwise be free is exactly the one those rules pin.
        let (raw, raw_ty) = match role {
            ScriptRole::Required => (low.emit(cur, Ty::Int, InstKind::ConstInt(1)).0, Ty::Int),
            ScriptRole::Entry => (low.emit(cur, Ty::Null, InstKind::ConstNull).0, Ty::Null),
        };
        let sealed = low.coerce(cur, raw, raw_ty, Ty::Tagged, &mut env);
        low.seal(cur, Terminator::Return(Some(sealed)));
    }
    low.into_lowered(name, Vec::new(), entry)
}

/// Builds one function's basic blocks incrementally — see the module docs.
pub(crate) struct Lowering<'a> {
    ids: IdGen,
    src: &'a SourceFile,
    ret_ty: Ty,
    /// Where a call's/`new`'s resolved target is read back from — see
    /// [`ExprInfo`] and the crate docs' "design choices" section.
    exprs: &'a ExprTypeTable,
    /// The same `nvs_types::check_program` run's type interner — needed to
    /// translate a [`TypeId`] recorded in `exprs` into this crate's own
    /// [`Ty`] via [`erase_checked_ty`].
    checked_types: &'a TypeInterner,
    /// The same run's [`EnumTable`]: every declared enum's backing type and
    /// its cases' constant values.
    ///
    /// Threaded beside `checked_types` because a case's *value* is the one
    /// thing the checker's type does not carry —
    /// [`CheckedTy::EnumCase`](nvs_types::ty::Ty::EnumCase) names the enum and
    /// the case, and `rule:types/enum-case-type`'s membership test needs the integer that
    /// pair stands for. [`ExprInfo::EnumCase`] answers the same question, but
    /// only for a case written as an *expression*; a case named in a **type**
    /// has no expression to record one against.
    enums: &'a EnumTable,
    /// Every block of the function, in creation order. [`IdGen::next_block`]
    /// numbers blocks sequentially from zero, so a block's id is its position
    /// here, and `is_terminated`, `seal` and `emit` index by
    /// `BlockId::index`. One list per function, not one per part of a block,
    /// so a function's blocks grow one list.
    blocks: Vec<Building>,
    /// The stack of enclosing `while` loops currently being lowered,
    /// innermost last — see [`LoopFrame`]'s own doc comment for how
    /// [`Self::lower_while`]/[`Self::lower_break`]/[`Self::lower_continue`]
    /// use it.
    loop_stack: Vec<LoopFrame>,
    /// The stack of enclosing `try` regions currently being lowered, innermost
    /// last — see [`TryFrame`].
    try_stack: Vec<TryFrame<'a>>,
    /// Every refcounted value this frame owns that is **in flight inside an
    /// expression** — built here, with no other owner, and not yet released.
    ///
    /// The counterpart of [`Env`] for the half of a frame's references that
    /// has no name: a `Core` member's freshly materialized `string` argument
    /// lives here between [`Self::account_for_arg`] and
    /// [`Self::release_temporaries_since`], and nothing else can find it.
    /// [`Self::landing_block`] releases it on the error path, which is what
    /// makes the two edges agree — a throw abandons the expression, so every
    /// temporary it was holding is this frame's to drop. An edge into a
    /// `catch` of this frame abandons only what was staged inside the guarded
    /// region, so it stops at [`TryFrame::entered`].
    ///
    /// Strictly stack-disciplined: a nested call completes, and drops its own
    /// entries, before the call around it accounts for its result. So a
    /// caller brackets its temporaries with [`Self::temporaries_mark`] and
    /// [`Self::release_temporaries_since`] rather than tracking values.
    ///
    /// A [`ArgOwnership::Transferred`] argument is here too, under the other
    /// [`TemporaryKind`]: the callee's own exit sweep releases it once the
    /// call is emitted, but the window between staging one and *reaching*
    /// that call belongs to this frame — `f($a, g())` retains `$a` for the
    /// transfer and then lets `g` throw. So a transferred entry is released
    /// on the error edge exactly like an owned one, and *forgotten* rather
    /// than released on the normal one, by the
    /// [`Self::forget_transferred_since`] each transferring call site runs
    /// immediately *before* it emits its call — the instruction from which
    /// the callee owns them on both of its own edges.
    owned_temporaries: Vec<(ValueId, TemporaryKind)>,
    /// The locals that were bound to one value at some point of this function,
    /// `$b = $a` for one, in groups ([`Self::record_shared_names`]).
    shared_names: Vec<Vec<Rc<str>>>,
    /// The address half of an assignment target, already lowered, keyed by the
    /// span of the sub-expression that produced it — what
    /// [`Self::lower_read_modify_write`] splits out of the `$t = $t ⊕ e`
    /// rewrite so `Box::make()->count += 1` calls `make()` **once** where the
    /// rewrite reads its receiver twice.
    ///
    /// [`Self::lower_expr`] consults this before it looks at an expression's
    /// kind at all, so a staged sub-expression lowers to the value already in
    /// hand and runs nothing a second time. The implicit `1` an increment
    /// carries rides here too: it has no source span to build an
    /// [`ExprKind::Int`] from, so it is emitted at the target's own
    /// representation and staged under [`Self::synthetic_span`].
    ///
    /// An entry is a **borrow**, not an owner: whatever it names is either a
    /// durable slot's value or one this frame already put on
    /// [`Self::owned_temporaries`] for the length of the statement. That is
    /// why [`Self::sole_operand_borrowed`] answers `true` for a staged span — a
    /// consumer that wants to own the value retains it, and none of them
    /// releases it.
    ///
    /// Searched back to front and truncated rather than removed by key, so a
    /// nested read-modify-write (`$a[$i++] += 1`) sees its own innermost
    /// entry. Empty outside a statement's own target, and never more than a
    /// target's depth long.
    staged_targets: Vec<(Span, ValueId, Ty)>,
    /// Whether [`Self::lower_read_modify_write`] is lowering the read a `??=`
    /// makes of its own target (`rule:expressions/defaulting-assignment`).
    ///
    /// While it is, a level the checker marked with
    /// `nvs_types::expr_table::ExprTypeTable::is_guarded_target_read` is read
    /// the way a `??`'s left operand is: an absent key or a `null` base gives
    /// `null`. The same spans are lowered again as the write right after, and
    /// the write must not see the mark, so the mark alone is not enough and
    /// this flag says which of the two is being lowered. `false` everywhere
    /// else.
    reading_guarded_target: bool,
    /// The one class's record [`Self::lower_union_member`] is lowering a
    /// member access through, keyed by the access's span. [`Self::member_record`]
    /// answers it in place of the table's `ExprInfo::UnionMember`, so each
    /// arm is lowered by the code that lowers the same access through that
    /// class alone. `None` everywhere else.
    union_arm: Option<(Span, &'a ExprInfo)>,
    /// The spans of the root properties of the element writes and `unset`s
    /// being lowered — `$p->tags` in `$p->tags["0"] = v` — whose reads skip
    /// `onPropertyGet` (`rule:classes/property-observer-pipeline`).
    ///
    /// An element write reads its root property only to separate the array
    /// and store it back, so the observer is told of it once, by the
    /// `onPropertySet` [`Self::write_back_array`] emits. Pushed by the three
    /// element-write paths around the read and truncated after it; empty
    /// everywhere else, and never more than a statement's nesting long.
    silenced_gets: Vec<Span>,
    /// The representation of every local this frame has **declared without an
    /// initializer** — `int $x;`, whose type `rule:types/var-inference` fixes at the
    /// declaration while its first value arrives on some later line.
    ///
    /// [`Env`] holds a name only once it has a value, so this is the only
    /// place a declaration with nothing to bind can put the one thing it does
    /// decide. Without it the *first* assignment would take its
    /// representation from the right-hand side instead, and `?string $s; $s =
    /// "x";` would bind a [`Ty::Str`] where every later narrowing expects the
    /// one tagged slot the declaration gave it.
    ///
    /// Read only where `Env` has no entry, so a bound local's own entry
    /// always wins, and never removed: Novis has no shadowing and a name is
    /// declared once per frame (`rule:types/declaration`), which is also why one flat map
    /// per frame is the whole scoping rule.
    declared_tys: FxHashMap<String, Ty>,
    /// This frame's late-static-binding class as a [`Ty::ClassDesc`] value,
    /// once something has asked for one — see [`Self::lsb`], which is the only
    /// thing that sets it after [`lower_method`] seeds a `static` method's
    /// parameter 0 here.
    lsb: Option<ValueId>,
    /// This frame's `$this`, for an *instance* method and for an anonymous function that
    /// captured one — the value [`Self::lsb`] loads the late-static-binding
    /// class out of. `None` for a static method, for the script frame and for
    /// an anonymous function with no `$this`.
    this: Option<ValueId>,
    /// The block [`Self::lsb`] appends its one load to. Always the function's
    /// entry block, so the value dominates every use no matter which block
    /// asked for it.
    entry: Option<BlockId>,
    /// This function's own `Class::method` label, for the backtrace frame
    /// [`Terminator::Propagate`] carries. The caller of [`lower_method`]/
    /// [`lower_script`] picks the spelling; this is the same string, shared
    /// with [`Self::member`] when the two are equal.
    fn_label: std::sync::Arc<str>,
    /// The file and member every [`Self::source`] of this frame shares,
    /// built at the first one.
    site_part: std::cell::OnceCell<std::sync::Arc<crate::ir::SitePart>>,
    /// The `Class::member` enclosing every statement this frame lowers, or
    /// `None` for a script frame, whose [`Self::fn_label`] names a frame
    /// rather than a member. [`Self::source`] is what reads it.
    member: Option<std::sync::Arc<str>>,
    /// The span of the statement currently being lowered — the position half
    /// of that same backtrace frame.
    ///
    /// A cache of the span [`Self::lower_stmt`] just handed
    /// [`IdGen::next_stmt`], not a second table: `rule:testing/debug-probes`'s per-statement id
    /// already owns it, and [`Function::stmt_spans`] is where it ends up.
    cur_stmt_span: Span,
    /// How many `foreach` statements this frame has lowered so far — the
    /// suffix that keeps two nested loops' reserved [`Env`] names apart. See
    /// [`Self::lower_foreach`] for why those names exist and why the `#` in
    /// them cannot collide with a local.
    foreach_seq: u32,
    /// The table [`crate::ir::Function::own_entry_loops`] receives.
    pub(crate) own_entry_loops: Vec<crate::ir::OwnEntryLoop>,
    /// The table [`crate::ir::Function::form_candidates`] receives.
    pub(crate) form_candidates: Vec<crate::ir::FormCandidate>,
    /// The table [`crate::ir::Function::form_infos`] receives.
    pub(crate) form_infos: Vec<crate::forms::Recorded>,
    /// A comparator row's `by` function, set while its call is lowered: the
    /// comparator's span, the function, and what it gives. The comparator's
    /// own lowering takes it ([`Self::lower_anon_fn_expr`]) and lowers the
    /// function beside it.
    pub(crate) by_twin: Option<(Span, nvs_syntax::ast::FnExpr, Ty)>,
    /// What [`Self::lower_anon_fn_expr`] made of [`Self::by_twin`], taken by
    /// the call that set it.
    pub(crate) twin_made: Option<crate::ir::ByTwin>,
    /// Each callable this frame made whose result is no object and holds none.
    /// A `Core` call reads it for its [`InstKind::CoreCall::plain`] bits.
    pub(crate) plain_callables: rustc_hash::FxHashSet<ValueId>,
    /// [`Self::foreach_seq`]'s counterpart for `switch`, which reserves one
    /// [`Env`] name of its own for the subject it compares against every case
    /// — see [`Self::lower_switch`].
    switch_seq: u32,
    /// Every `inout $x` parameter this frame declares, by name, mapped to the
    /// *pointee's* representation — the declared type its `Env` entry cannot
    /// carry, since that entry holds [`Ty::Ref`] instead (see [`Ty::Ref`] and
    /// [`lower_method`]).
    ///
    /// A side table rather than a payload on [`Ty::Ref`] because a [`Ty`] is
    /// `Copy` and one variant carrying another would end that; and a frame
    /// field rather than an `Env` one because it never changes after
    /// [`lower_method`] seeds it, so the `Env` clones a landing block and a
    /// loop header take would only copy it needlessly.
    ref_locals: FxHashMap<String, Ty>,
    /// Every `foreach (… as inout $v)` whose body is being lowered right now,
    /// innermost last — see [`InoutElement`] and [`Lowering::lower_foreach`].
    ///
    /// A stack rather than a map because two nested by-reference loops may be
    /// in scope at once and only the innermost binding of a name is visible;
    /// pushed before the body is lowered and popped after, so it is empty for
    /// every frame that has no such loop open and the write-through hook
    /// costs one `is_empty` there.
    inout_elements: Vec<InoutElement>,
    /// The empty list [`Self::merge_envs`] sorts a join's names in, with the
    /// room an earlier join gave it, so a join of several edges grows no new list.
    merge_names: Vec<(Rc<str>, Joined)>,
    /// Empty environments a join or a dead branch freed, each with its room, so the next
    /// [`Self::fork_env`] copies into one instead of allocating. At most [`ENV_POOL`] are
    /// kept. They come from the thread's [`ENV_MAPS`] and go back to it at [`Self::finish`].
    env_pool: Vec<Env>,
    /// By-reference arguments staged for the calls currently being lowered,
    /// awaiting their copy-back — see [`Ty::Ref`] and
    /// [`Self::flush_ref_writebacks`].
    ///
    /// # Why this is a frame field rather than a return value
    ///
    /// The copy-back re-points the argument's *holder*, which for a local
    /// means rebinding it in [`Env`], and [`Self::lower_call_args`] hands its
    /// caller a `LoweredArgs` with nowhere to carry one. So the staging is
    /// parked here and drained by the call site itself, once, immediately
    /// after the call has returned — every argument of one call written back
    /// at one point rather than at whichever operand happened to be lowered
    /// last.
    ///
    /// **A stack, because calls nest.** `Foo::a($n, Bar::b($n))` stages `$n`
    /// for `a` before `b`'s argument list is lowered at all, so a call site
    /// takes [`Self::pending_refs_mark`] before it lowers its arguments and
    /// hands that mark back to [`Self::flush_ref_writebacks`] after it has
    /// emitted its call: the inner call writes back only what *it* staged, and
    /// the outer one's staging is still standing when its own call is emitted.
    ///
    /// That mark is the rule for *where* a copy-back lands, and it is where
    /// PHP puts it — at the call. So a read of the holder sequenced after the
    /// call and still inside the same statement
    /// (`Adder::bump($n) . " then " . $n`) sees the written-back value, and a
    /// call with an `inout $x` argument lowers in any expression position at all
    /// rather than only as a bare statement or a plain assignment's right-hand
    /// side. [`Self::lower_stmts`] asserts this list is empty once a statement
    /// has been lowered — an internal-consistency check on the call sites
    /// rather than a refusal of the program.
    ///
    /// **What that does not buy is PHP's operand order**, and it is not meant
    /// to. Novis evaluates a binary operator's operands strictly left to right,
    /// so `$n + Adder::bump($n)` reads the left `$n` *before* the call and
    /// answers `5 + 7`; PHP compiles that left operand to a CV read at the
    /// `ADD` itself, after the call, and answers `7 + 7`. PHP's own manual
    /// leaves the evaluation order of an expression's operands undefined, so
    /// there is no specified behaviour here to be compatible with, and
    /// left-to-right is the order every other side effect in an Novis expression
    /// already happens in.
    pending_refs: Vec<StagedRef>,
    /// `rule:iteration/generators`'s state class, while this frame is a generator's
    /// `advance()` — `None` for every other function there is. See
    /// [`lower_generator`], which owns the whole transform.
    generator: Option<GenFrame>,
    /// Every `rule:types/anonymous-function` anonymous function met in this body so far, in source order,
    /// each awaiting a function of its own — see [`lower_anon_fn`]. Drained
    /// by whichever entry point built this frame, since a
    /// [`crate::ir::Function`] has nowhere to carry a second one.
    anon_fns: Vec<PendingAnonFn>,
    /// Every `rule:types/callable-values` method reference met in this body so far, in
    /// source order, each awaiting the forwarding thunk that gives it the one
    /// callable representation there is — see [`lower_callable`]. Travels out
    /// beside [`Self::anon_fns`], for that field's reason.
    ///
    /// Not deduplicated: two sites naming the same member get two labels,
    /// because a `Function` is keyed on its label across the whole compiled
    /// unit and two files may each write `Foo::bar(...)`.
    callables: Vec<PendingCallable>,
    /// One synthesized class per distinct `rule:types/anonymous-object` anonymous object this
    /// body writes — see [`Lowering::lower_anon_object`], which builds
    /// them, and [`shape_class_label`], which names them.
    ///
    /// Travels out beside `anon_fns` for the same reason: a class is
    /// something only [`lower_file`] can hold, and an expression met in the
    /// middle of a body has nowhere else to put one. Deduplicated by label as
    /// it is filled, so a body writing `{ x: 1 }` in a loop records one entry.
    shapes: Vec<crate::ir::Class>,
    /// `Some` under [`with_debug_slots`]: the variables given a slot so far.
    /// [`Self::emit_stmt_marker`] fills it, and [`Self::finish`] hands it out.
    debug: Option<DebugSlots>,
}

/// One by-reference argument staged at a call site, and where its written-back
/// value has to land afterwards — see [`Lowering::pending_refs`].
struct StagedRef {
    /// What the copy-back re-points.
    holder: RefHolder,
    /// The [`Ty::Ref`] the callee was handed.
    slot: ValueId,
    /// The pointee's representation — the parameter's declared type, which
    /// `nvs_types`' `check_inout_arg` has already proven is exactly the
    /// holder's own.
    ty: Ty,
    /// The property's object, where this frame has a reference of its own to
    /// it until the copy-back: one that nothing else owns, or a borrow the
    /// callee or an earlier copy-back can free. `None` for a local and for
    /// `$this`. **What it spends:** one retain and one release per borrowed
    /// object of an `inout` property.
    held: Option<ValueId>,
}

/// The storage a by-reference argument names, resolved at staging time rather
/// than carried as an AST reference.
///
/// Resolved eagerly for two reasons. A property's receiver must be evaluated
/// exactly once — staging reads the field and the copy-back writes it, and
/// re-lowering the receiver expression for the second would evaluate it twice.
/// And a [`Lowering`]'s one lifetime parameter is the source file's, not the
/// AST's, so parking a borrowed `Expr` in [`Lowering::pending_refs`] would
/// need a second one.
///
/// These are exactly the shapes [`is_aliasing_read`] recognises as durable
/// storage, and exactly the ones `nvs_types`' `check_inout_arg` accepts.
pub(crate) enum RefHolder {
    /// A bare local — the `Env` name it is bound under.
    Local(String),
    /// A compile-time-known property, with its receiver already lowered.
    Field {
        /// The receiver, evaluated once at staging time.
        object: ValueId,
        /// The declaring class's label.
        class: std::sync::Arc<str>,
        /// The property's own name, the record's shared one.
        field: std::sync::Arc<str>,
    },
    /// A property read through a union of classes that all declare it
    /// (`rule:types/a-member-every-class-of-a-union-declares`), with its
    /// receiver already lowered. The copy-back tests the receiver's class as
    /// the staging read did ([`Lowering::branch_on_union_class`]).
    UnionField {
        /// The receiver, evaluated once at staging time.
        object: ValueId,
        /// Per class of the union, in its order: the class tested, and the
        /// label of the class that declares the property.
        arms: Vec<(String, String)>,
        /// The property's own name, the record's shared one.
        field: std::sync::Arc<str>,
        /// The argument's span, for the branches' edges.
        span: Span,
    },
}

/// One open `foreach (… as inout $v)`: what a write to `$v` inside its body has to
/// write *through*.
///
/// The whole by-reference loop is this record plus
/// [`Lowering::write_through_element`], which is what
/// [`Lowering::lower_foreach`]'s own doc comment calls write-through: every
/// rebinding of `$v` also stores the new value into the entry `$v` came from,
/// rather than one copy-back at the end of the iteration. The names are
/// [`Env`] names rather than values because the [`Env`] is what survives a
/// header phi, a landing block's clone and a generator's spill/reload. The
/// subject's own binding is re-pointed by every write, so a stale [`ValueId`]
/// for it would write into an array the variable no longer holds.
struct InoutElement {
    /// The `$v` binding's name, as an assignment target names it.
    binding: String,
    /// The subject variable's `Env` name: the array a write goes to.
    array: String,
    /// The `Env` name of the loop's own reference to the array it began
    /// with, which the cursor walks and nothing else changes.
    walked: String,
    /// The `Env` name the current entry's cursor slot is bound under, a
    /// `Ty::Int` rebound at the top of every iteration.
    slot: String,
}

/// Which edge an entry on [`Lowering::owned_temporaries`] is released on.
///
/// The two differ on the **normal** edge only: both are this frame's to drop
/// while the expression is still in flight, and
/// [`Lowering::landing_block`] therefore sweeps the stack without reading
/// this at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TemporaryKind {
    /// Released on both edges — a value this frame built and no callee took:
    /// a `Core` member's materialized argument, a `.`'s partial result, a
    /// `match` subject. [`Lowering::release_temporaries_since`] is its normal
    /// edge.
    Owned,
    /// Released on the error edge only. The callee of an
    /// [`ArgOwnership::Transferred`] argument releases it from the moment the
    /// call is emitted, so releasing it here as well would be a double drop —
    /// [`Lowering::forget_transferred_since`] takes it off the stack instead.
    Transferred,
}

/// What [`Lowering::lower_call_args`] produced: the values to pass.
///
/// What this frame still *owes a release for* is deliberately not here. A
/// temporary has to be findable from the moment it exists — a later argument's
/// call can throw before this struct is ever returned — so
/// [`Lowering::account_for_arg`] pushes it onto
/// [`Lowering::owned_temporaries`] instead, and the caller brackets the whole
/// call with [`Lowering::temporaries_mark`] and
/// [`Lowering::release_temporaries_since`].
#[derive(Default)]
pub(crate) struct LoweredArgs {
    /// The argument values, positional.
    values: crate::ir::Args,
    /// The values among [`Self::values`] that are anonymous functions the
    /// checker proved against the parameter they fill
    /// (`ExprTypeTable::callback_is_proven`). Only a `Core` call reads it.
    proven: Vec<ValueId>,
    /// The values among [`Self::values`] that are arrays holding no object
    /// (`ExprTypeTable::is_plain_array`). Only a `Core` call reads it.
    plain: Vec<ValueId>,
}

/// One resolved signature's argument-shape, as [`Lowering::lower_call_args`]
/// needs it — owned rather than borrowed because every call site has to clone
/// it out of `self.exprs` before touching `self` mutably anyway. The lists are
/// the resolved call's own shared lists, so taking one copies no list.
pub(crate) struct ArgSig {
    /// Each parameter's declared type, positional.
    param_tys: std::sync::Arc<[TypeId]>,
    /// Which parameters are declared `inout $x`, positional.
    inout: std::sync::Arc<[bool]>,
    /// Whether the last parameter is `...$x` — in which case `param_tys`'
    /// last entry is the type *each* trailing argument is checked against,
    /// and `Lowering::lower_variadic_tail` turns all of them into the one
    /// array that parameter actually receives.
    variadic: bool,
    /// Each parameter's evaluated default, positional — `None` for one every
    /// call has to supply. See [`Lowering::lower_call_args`] for what an
    /// omitted trailing argument becomes.
    defaults: std::sync::Arc<[Option<nvs_types::ConstArg>]>,
    /// Which parameter each **written** argument fills, in written order —
    /// one entry per `nvs_syntax::ast::Arg`, copied off
    /// [`nvs_types::expr_table::ResolvedCall::arg_slots`].
    ///
    /// This crate cannot re-derive it and the field exists for that reason
    /// alone: a `name:` resolves against `MethodSig::param_names`, which no
    /// pass below the checker holds. For an all-positional list it is the
    /// identity mapping and says nothing new, which is why
    /// [`Lowering::lower_call_args`] reads it uniformly rather than branching
    /// on whether the call wrote a name at all. It is the resolved call's own shared list.
    arg_slots: std::sync::Arc<[ArgSlot]>,
    /// Whether the callee is a Tier 0 `Core` member reached through the
    /// `rule:errors/helper-abi` helper convention, rather than a compiled Novis function.
    ///
    /// One thing turns on it, and it is a real difference rather than a
    /// convenience: a helper's parameter slot is a whole `nvs_runtime::Value`
    /// — a tag plus a payload — and `nvs-codegen`'s `emit_helper` writes each
    /// argument's tag from the *argument's* own representation, never from the
    /// parameter's. So a `Core` parameter whose declared type has no single IR
    /// representation (a union — `hasKey(array<T> $a, int|string $key)`) is
    /// still perfectly lowerable: the argument keeps its own type and the
    /// helper decodes by tag. A compiled Novis function's parameter slot is
    /// typed, so the same declaration there is not lowerable at all, and
    /// [`Lowering::lower_call_args`] keeps panicking for it.
    ///
    /// The asymmetry is only in *parameter* position.
    helper: bool,
    /// Whether the callee can run program code or suspend while it still reads
    /// a borrowed argument. The call is then a later operand of each of its
    /// own arguments and of its receiver (`Later::then_code`), so a shared one
    /// is held. A transferred argument has a reference of its own and never
    /// reads this. `nvs_stdlib::registry::PLAIN_MEMBERS` lists the callees for
    /// which it is `false`.
    runs_code: bool,
}

impl ArgSig {
    /// The shape of a resolved call's own signature, called through the
    /// ordinary Novis call convention.
    fn of(call: &nvs_types::expr_table::ResolvedCall) -> Self {
        Self {
            param_tys: call.param_tys.clone(),
            inout: call.inout.clone(),
            variadic: call.variadic,
            defaults: call.defaults.clone(),
            arg_slots: call.arg_slots.clone(),
            helper: false,
            runs_code: true,
        }
    }

    /// The shape of a call with one positional argument per parameter of
    /// `params` and no defaults: a `create()` call, whose parameters are `C`'s
    /// (`rule:programs/classes`).
    fn of_params(params: std::sync::Arc<[TypeId]>) -> Self {
        let len = params.len();
        Self {
            param_tys: params,
            inout: std::iter::repeat_n(false, len).collect(),
            variadic: false,
            defaults: std::iter::repeat_n(None, len).collect(),
            arg_slots: (0..len).map(ArgSlot::Param).collect(),
            helper: false,
            runs_code: true,
        }
    }

    /// The same shape, for a callee reached through the helper convention —
    /// see [`Self::helper`].
    fn of_helper(call: &nvs_types::expr_table::ResolvedCall) -> Self {
        Self {
            helper: true,
            runs_code: nvs_types::core_runs_code(call.class.as_str(), &call.method),
            ..Self::of(call)
        }
    }

    /// The IR type to lower the argument at `index` against, or `None` when
    /// the parameter has no single representation *and* the callee can take
    /// the argument at whatever representation it arrives in — which is a
    /// helper and only a helper (see [`Self::helper`]).
    ///
    /// # Panics
    ///
    /// Panics through [`erase_checked_ty`] for a `Core` options bag, which is
    /// never one argument and never reaches here: [`Lowering::lower_fixed_arg`]
    /// reads that parameter's checked type and flattens it a slot at a time
    /// before asking for an expectation at all.
    fn expectation(&self, index: usize, checked_types: &TypeInterner) -> Option<Ty> {
        let pty = self.param_tys[index];
        if self.helper && matches!(checked_types.get(pty), CheckedTy::Union(_)) {
            return None;
        }
        Some(erase_checked_ty(pty, checked_types))
    }

    /// Whether the argument at `index` binds by reference. Never true past the
    /// recorded parameters, and never consulted for a variadic tail at all:
    /// `lower_call_args` collects that tail into one array, which is a value
    /// and not a holder, so there is no position-onward rule to apply here the
    /// way `nvs_types::signatures::MethodSig::is_inout` has one. `rule:core-api/shape-rules` R7
    /// keeps it that way for `Core` — nothing there is by-reference.
    fn is_inout(&self, index: usize) -> bool {
        self.inout.get(index).copied().unwrap_or(false)
    }
}

impl<'a> Lowering<'a> {
    /// A frame's lowering state. `name` is the backtrace frame's label and
    /// `member` the `Class::member` enclosing its statements — the same string
    /// for a method, and `None` against a frame name for a script.
    pub(crate) fn new(
        name: &str,
        member: Option<&str>,
        src: &'a SourceFile,
        ret_ty: Ty,
        exprs: &'a ExprTypeTable,
        checked_types: &'a TypeInterner,
        enums: &'a EnumTable,
    ) -> Self {
        // A method's label and member are one string, so it is copied once.
        let fn_label: std::sync::Arc<str> = std::sync::Arc::from(name);
        let member = member.map(|member| {
            if member == name {
                std::sync::Arc::clone(&fn_label)
            } else {
                std::sync::Arc::from(member)
            }
        });
        Self::labelled(fn_label, member, src, ret_ty, exprs, checked_types, enums)
    }

    /// A method's lowering state, labelled and enclosed by `label`, the check's own
    /// shared string, so the lowering copies no text for it.
    pub(crate) fn of_method(
        label: &std::sync::Arc<str>,
        src: &'a SourceFile,
        ret_ty: Ty,
        exprs: &'a ExprTypeTable,
        checked_types: &'a TypeInterner,
        enums: &'a EnumTable,
    ) -> Self {
        let member = Some(std::sync::Arc::clone(label));
        Self::labelled(
            std::sync::Arc::clone(label),
            member,
            src,
            ret_ty,
            exprs,
            checked_types,
            enums,
        )
    }

    /// The state for a frame labelled `fn_label`, its statements enclosed by `member`.
    fn labelled(
        fn_label: std::sync::Arc<str>,
        member: Option<std::sync::Arc<str>>,
        src: &'a SourceFile,
        ret_ty: Ty,
        exprs: &'a ExprTypeTable,
        checked_types: &'a TypeInterner,
        enums: &'a EnumTable,
    ) -> Self {
        Self {
            ids: IdGen::new(),
            exprs,
            checked_types,
            enums,
            src,
            ret_ty,
            blocks: pooled_blocks(),
            loop_stack: Vec::new(),
            try_stack: Vec::new(),
            owned_temporaries: Vec::new(),
            shared_names: Vec::new(),
            staged_targets: Vec::new(),
            reading_guarded_target: false,
            union_arm: None,
            silenced_gets: Vec::new(),
            declared_tys: FxHashMap::default(),
            lsb: None,
            this: None,
            entry: None,
            fn_label,
            site_part: std::cell::OnceCell::new(),
            member,
            cur_stmt_span: Span::at(src.id(), 0),
            foreach_seq: 0,
            own_entry_loops: Vec::new(),
            form_candidates: Vec::new(),
            form_infos: Vec::new(),
            by_twin: None,
            twin_made: None,
            plain_callables: rustc_hash::FxHashSet::default(),
            switch_seq: 0,
            ref_locals: FxHashMap::default(),
            inout_elements: Vec::new(),
            merge_names: Vec::new(),
            env_pool: pooled_envs(),
            pending_refs: Vec::new(),
            generator: None,
            anon_fns: Vec::new(),
            callables: Vec::new(),
            shapes: Vec::new(),
            debug: DEBUG_SLOTS
                .with(std::cell::Cell::get)
                .then(DebugSlots::default),
        }
    }

    /// Appends a statement's [`InstKind::StmtMarker`] to `b`, and under the
    /// debug switch the [`InstKind::DebugLocals`] storing every variable `env`
    /// has there. Its error edge releases what `env` holds, as every fallible
    /// instruction's does, because the stop site it carries can end the request.
    ///
    /// A name with a `#` is one this lowering made up, such as an anonymous
    /// function's own object, and gets no slot. A by-reference variable and a
    /// class descriptor get none either, because neither is a value the slot
    /// could show.
    pub(crate) fn emit_stmt_marker(&mut self, b: BlockId, stmt_id: crate::ids::StmtId, env: &Env) {
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::StmtMarker(stmt_id),
            on_error: None,
            raise_site: None,
        });
        let Some(debug) = self.debug.as_mut() else {
            return;
        };
        // By name, so a statement that brings in several variables numbers
        // their slots the same way on every run.
        let mut shown: Vec<_> = env
            .iter()
            .filter(|(name, (_, ty))| !name.contains('#') && !matches!(ty, Ty::Ref | Ty::ClassDesc))
            .collect();
        shown.sort_unstable_by_key(|&(name, _)| &**name);
        // The checker's binding is where `secret` survives, found from the
        // statement's position: the innermost body that declares the name.
        let at = self.cur_stmt_span;
        let (exprs, checked_types) = (self.exprs, self.checked_types);
        let mut stores: Vec<(u32, ValueId)> = shown
            .into_iter()
            .map(|(name, &(v, ty))| {
                let declared = self.declared_tys.get(&**name).copied().unwrap_or(ty);
                let secret = || {
                    exprs
                        .local_ty(at.file, name, at.start)
                        .is_some_and(|ty| nvs_types::expr::type_contains_secret(ty, checked_types))
                };
                (debug.slot(name, declared, secret), v)
            })
            .collect();
        stores.sort_unstable_by_key(|&(slot, _)| slot);
        let landing = self.landing_block(env);
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::DebugLocals(stores),
            on_error: Some(landing),
            raise_site: None,
        });
    }
    /// Records the synthesized class an anonymous object named — see
    /// [`Self::shapes`].
    ///
    /// `reprs` is what each field stores — the declared field type where the
    /// literal sits at a declared shape, otherwise what its initializer lowered
    /// to — in the same sorted order as `fields`, and it is the whole of what
    /// `nvs_runtime::nvs_object_slot_set` gets to check a write against.
    ///
    /// A label already recorded is **merged**, not skipped: `$shape{x}` is
    /// named for its field names alone (see [`shape_class_label`]), so
    /// `{ x: 1 }` and `{ x: "s" }` are one class with two disagreeing slot types.
    /// A slot the two spell differently degrades to [`Ty::Tagged`], which
    /// `nvs-codegen` reads as "no fixed tag, do not check" — picking whichever
    /// literal was seen first would instead reject the other one's own writes.
    pub(crate) fn record_shape_class(
        &mut self,
        label: String,
        fields: Vec<String>,
        reprs: Vec<Ty>,
    ) {
        let field_count = fields.len();
        if let Some(class) = self.shapes.iter_mut().find(|class| class.label == label) {
            for (have, found) in class.field_reprs.iter_mut().zip(&reprs) {
                if *have != *found {
                    *have = Ty::Tagged;
                }
            }
            return;
        }
        self.shapes.push(crate::ir::Class {
            label,
            fields,
            field_reprs: reprs,
            // An anonymous object's field type is *inferred* from its initializer
            // rather than declared, and `rule:security/secret-qualifier` puts the qualifier on a
            // declaration — so no slot here is `secret`, and a `{token:
            // $secret}` literal is `nvs_stdlib::debug`'s own known gap rather
            // than a bit this could set.
            secret_fields: vec![false; field_count],
            secret_returns: Vec::new(),
            secret_params: Vec::new(),
            // `rule:types/anonymous-object` gives an anonymous object no visibility keyword to write
            // and no class to be private to: every slot was written by the
            // literal that built it and every one is readable, which is the one
            // answer `Core\Reflect`'s walk can give a shape — and none is
            // `protected`, there being no class for one to be protected from.
            public_fields: vec![true; field_count],
            protected_fields: vec![false; field_count],
            readonly_fields: Vec::new(),
            lateinit_fields: Vec::new(),
            // Empty rather than one entry per slot, which is `ir::Class`'s
            // "nothing told this class": an anonymous object declares no type to
            // spell, its slots being typed by what was written into them.
            field_types: Vec::new(),
            field_classes: Vec::new(),
            field_checks: Vec::new(),
            // An anonymous object has no declaration body, so it declares no
            // constant and carries no attach site — empty here is the fact and
            // not an omission.
            constants: Vec::new(),
            attributes: Vec::new(),
            // `rule:types/anonymous-object`: an anonymous object's class has no methods, no
            // supertypes and no `implements`, it carries no attribute, and
            // every one of its slots is written by the literal that built it
            // — so there is nothing for a codec, a constructor arity or a
            // declared default to say.
            conforms: Vec::new(),
            methods: Vec::new(),
            hooks: Vec::new(),
            codec: Vec::new(),
            db_codec: Vec::new(),
            ctor_arity: 0,
            defaults: Vec::new(),
            is_callable: false,
            no_instances: false,
            parent: None,
        });
    }
    /// The synthesized class a `Core` member answering a shape returns,
    /// recorded with the **result** shape's per-slot representations.
    ///
    /// `rule:concurrency/all-answers-a-typed-shape`'s `Core\Task::all` is why
    /// this exists. Its result carries the argument literal's own descriptor,
    /// because a shape class is named for its field names alone
    /// ([`shape_class_label`]) and both sides spell the same ones — but the
    /// literal's slots each hold a *callable*, so a class recorded from it
    /// alone promises [`Ty::Object`] on every slot and refuses the awaited
    /// `int` the field is declared to answer with. Recording the result's own
    /// representations against that same label **merges**
    /// ([`Self::record_shape_class`]): a slot the two spell differently
    /// degrades to [`Ty::Tagged`], which is "no fixed tag, do not check", and
    /// one they agree on keeps its tag. `nvs_runtime::object`'s module doc
    /// § *What a shape write checks* owns the mechanism, as case 4.
    ///
    /// A member answering anything else records nothing, so the ordinary
    /// `Core` call path pays one interner read.
    pub(crate) fn record_core_result_shape(&mut self, return_ty: TypeId) {
        // Copied out first: the fields below borrow the interner for as long
        // as they are read, and `record_shape_class` needs `self`.
        let checked_types = self.checked_types;
        let CheckedTy::Shape(fields) = checked_types.get(return_ty) else {
            return;
        };
        // `nvs_types::ty::TypeInterner::shape` interns a shape's fields in
        // sorted name order, which is the order the class's slots count
        // through — [`Self::lower_anon_object`] owns why the two sides have
        // to agree.
        let names: Vec<String> = fields.iter().map(|field| field.name.clone()).collect();
        let reprs: Vec<Ty> = fields
            .iter()
            .map(|field| erase_checked_ty(field.ty, checked_types))
            .collect();
        self.record_shape_class(shape_class_label(&names), names, reprs);
    }
    /// Every synthesized class a loaded extension's method returning
    /// `return_ty` builds: each shape in it, at any depth, so the host finds
    /// the class by its label (`nvs_runtime::Ctx::new_shape`).
    ///
    /// Every slot claims [`Ty::Tagged`], as [`Self::written_type_constants`]'
    /// do and for its reason: what fills them is the host, not a lowered write.
    pub(crate) fn record_extension_result_shapes(&mut self, return_ty: TypeId) {
        let checked_types = self.checked_types;
        match checked_types.get(return_ty) {
            CheckedTy::Shape(fields) => {
                let names: Vec<String> = fields.iter().map(|field| field.name.clone()).collect();
                let reprs = vec![Ty::Tagged; names.len()];
                self.record_shape_class(shape_class_label(&names), names, reprs);
                for field in fields.iter() {
                    self.record_extension_result_shapes(field.ty);
                }
            }
            CheckedTy::Array(element, _) => self.record_extension_result_shapes(*element),
            CheckedTy::Union(members) => {
                for member in members.iter() {
                    self.record_extension_result_shapes(*member);
                }
            }
            _ => {}
        }
    }
    pub(crate) fn new_block(&mut self) -> BlockId {
        let id = self.ids.next_block();
        self.blocks.push(Building {
            id,
            insts: pooled_list(),
            term: None,
        });
        if self.entry.is_none() {
            self.entry = Some(id);
        }
        id
    }
    /// This frame's late-static-binding class, as a [`Ty::ClassDesc`].
    ///
    /// A `static` method already has it in parameter 0 ([`lower_method`]). An
    /// *instance* method loads it from `$this` — one load at
    /// `nvs_runtime::OBJ_CLASS_OFFSET`, inserted into the **entry block** right
    /// after the instruction that defines `$this`, and cached. A method whose
    /// body never says `static` pays nothing at all.
    ///
    /// Inserted there, and not appended. The body is lowered into the entry
    /// block too, and an instruction with an error edge ends the block early
    /// in code generation. A load appended after it would not dominate the
    /// landing block, nor a `catch` handler that block enters. The
    /// receiver's definition comes before any instruction that can fail, so
    /// a load right after it dominates every block of the frame.
    ///
    /// A generator's `advance()` has no receiver of its own class. It reads
    /// the called class from its state object, right after the state object
    /// (its parameter 0) is defined: the parked [`generator::GEN_CLASS`] of a
    /// `static` generator, or the class of the parked `$this` of an instance
    /// one. `$this` is never reassigned, so that value holds for the whole
    /// body.
    ///
    /// # Panics
    ///
    /// Panics for a frame with neither — the script frame, or an anonymous
    /// function that captured no `$this`. `nvs_types` refuses `static::`/`new static()`
    /// outside a class (`E_UNDEFINED_CLASS`) and inside an anonymous function (`E0834`),
    /// and records the called class of every `self::`/`parent::` call in an
    /// anonymous function, so lowering never reaches this on one.
    pub(crate) fn lsb(&mut self) -> ValueId {
        if let Some(v) = self.lsb {
            return v;
        }
        if let Some(frame) = &self.generator {
            let (class, gen_v, is_static) = (frame.class.clone(), frame.gen_v, frame.is_static);
            let v = if is_static {
                self.emit_after(
                    gen_v,
                    Ty::ClassDesc,
                    InstKind::FieldGet {
                        object: gen_v,
                        class,
                        field: generator::GEN_CLASS.into(),
                    },
                )
            } else {
                // A borrowed read: the field keeps its reference, and the
                // descriptor is loaded at once, so nothing is retained.
                let this = self.emit_after(
                    gen_v,
                    Ty::Object,
                    InstKind::FieldGet {
                        object: gen_v,
                        class,
                        field: "this".into(),
                    },
                );
                self.emit_after(this, Ty::ClassDesc, InstKind::ClassDescOf { object: this })
            };
            self.lsb = Some(v);
            return v;
        }
        let this = self.this.unwrap_or_else(|| {
            panic!(
                "nvs-ir: `{}` names `static` but has neither a receiver nor a called class — \
                 nvs_types is expected to have refused that outside a class",
                self.fn_label
            )
        });
        let v = self.emit_after(this, Ty::ClassDesc, InstKind::ClassDescOf { object: this });
        self.lsb = Some(v);
        v
    }
    /// [`Self::emit`], but the instruction goes into the entry block right
    /// after the one that defines `after`, so it dominates every block that
    /// value does. Only [`Self::lsb`] needs this.
    ///
    /// # Panics
    ///
    /// Panics if no instruction of the entry block defines `after`. A frame's
    /// receiver and a generator's state object are both defined there.
    fn emit_after(&mut self, after: ValueId, ty: Ty, kind: InstKind) -> ValueId {
        let entry = self
            .entry
            .expect("a frame asking for its called class has at least one block");
        let insts = &mut self.blocks[entry.index() as usize].insts;
        let at = insts
            .iter()
            .position(|inst| inst.result == Some(after))
            .unwrap_or_else(|| {
                panic!("nvs-ir: the value the called class is read from is not defined in the entry block")
            });
        let v = self.ids.next_value();
        insts.insert(
            at + 1,
            Inst {
                result: Some(v),
                ty: Some(ty),
                kind,
                on_error: None,
                raise_site: None,
            },
        );
        v
    }
    pub(crate) fn is_terminated(&self, b: BlockId) -> bool {
        self.blocks[b.index() as usize].term.is_some()
    }
    /// Gives `b` its terminator, exactly once.
    ///
    /// # Panics
    ///
    /// Panics if `b` already has one — every call site only ever seals a
    /// block it just confirmed (via [`Self::is_terminated`]) is still open.
    pub(crate) fn seal(&mut self, b: BlockId, term: Terminator) {
        let slot = &mut self.blocks[b.index() as usize].term;
        assert!(
            slot.is_none(),
            "nvs-ir: bb{} sealed twice — bug in control-flow lowering",
            b.index()
        );
        *slot = Some(term);
    }
    /// The three constants a call on
    /// `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS`' roster carries ahead of
    /// its receiver: the descriptor of what its type argument named, whether
    /// that was written as an `array<...>` of one, and — where it named an
    /// inline shape — the wire contract that shape's descriptor cannot hold.
    /// A written class emits the third slot as
    /// [`InstKind::ShapeCodecConst`]'s `None`, whose own docs say why the slot
    /// is there either way.
    ///
    /// Emitted from one place for [`written_class_label`]'s reason: three call
    /// paths reach this ABI and none of them may spell it differently. They
    /// emit it *before* the receiver is opened, so a `?->` guard's branch
    /// cannot come between a constant and its use; none of the three is
    /// refcounted, so none is retained or released.
    ///
    /// A shape also **registers its class here**, because a unit that hydrates
    /// a `{ n: int }` it never spells has no anonymous object to synthesize one and
    /// the descriptor constant above would resolve to nothing. Every slot it
    /// claims is [`Ty::Tagged`]: what fills them is a native decoder rather
    /// than a lowered write, so this registration has no tag to promise, and
    /// where a literal of the same field names also runs in this unit
    /// [`Self::record_shape_class`]'s merge lands on that same answer.
    ///
    /// # Panics
    ///
    /// Panics naming the member when the checker recorded a written shape but
    /// filed no contract under its span, which is one run's two halves
    /// disagreeing rather than anything a program wrote.
    pub(crate) fn written_type_constants(
        &mut self,
        b: BlockId,
        call: &nvs_types::expr_table::ResolvedCall,
    ) -> [ValueId; 3] {
        if call.written().written_mixed {
            // `decodeEach<mixed>` builds no class. Its descriptor slot is the
            // zero word, which `ShapeCodecConst`'s `None` emits at the same
            // `Ty::ClassDesc` spelling.
            let (desc, _) = self.emit(b, Ty::ClassDesc, InstKind::ShapeCodecConst { shape: None });
            let (list, _) = self.emit(b, Ty::Bool, InstKind::ConstBool(false));
            let (codec, _) = self.emit(b, Ty::ClassDesc, InstKind::ShapeCodecConst { shape: None });
            return [desc, list, codec];
        }
        let class = written_class_label(call);
        // Copied out of the field so the table's borrow is the checker run's
        // and not this frame's: `record_shape_class` below needs `self` back.
        let exprs = self.exprs;
        let contract = call.written().written_shape.as_ref().map(|shape| {
            let codec = exprs.shape_codec(shape.codec).unwrap_or_else(|| {
                panic!(
                    "nvs-ir: `{}::{}` was written with the inline shape `{}`, and nvs_types \
                     filed no wire contract under its type argument's span — did this program \
                     pass nvs_types::check_program with the same table?",
                    call.class, call.method, shape.label
                )
            });
            let fields = shape_codec_fields(codec);
            let names: Vec<String> = codec
                .fields
                .iter()
                .map(|field| field.property.clone())
                .collect();
            let reprs = vec![Ty::Tagged; names.len()];
            self.record_shape_class(shape.label.clone(), names, reprs);
            shape_codec_key(&fields)
        });
        // A type argument written `static` builds the class the method was
        // called on, so the descriptor is the frame's called class and not the
        // declaring class the checker recorded.
        let desc = if call.written().written_called_class {
            self.lsb()
        } else {
            self.emit(
                b,
                Ty::ClassDesc,
                InstKind::ClassDescConst {
                    class: class.into(),
                },
            )
            .0
        };
        let (list, _) = self.emit(
            b,
            Ty::Bool,
            InstKind::ConstBool(call.written().written_class_is_list),
        );
        let (codec, _) = self.emit(
            b,
            Ty::ClassDesc,
            InstKind::ShapeCodecConst { shape: contract },
        );
        [desc, list, codec]
    }

    /// The `string` a member on `nvs_stdlib::registry::WRITTEN_ENUM_MEMBERS`
    /// takes as its argument 0: the name of the enum its call site wrote.
    ///
    /// A fresh [`InstKind::ConstStr`] and so refcounted, which is why it is
    /// staged as a temporary here and released with the call's other borrowed
    /// arguments. Every caller emits it after the receiver is opened and after
    /// its temporaries mark, so a `?->` guard that skips the call skips this
    /// too, and the release covers it on both edges.
    ///
    /// # Panics
    ///
    /// Panics naming the member when the checker recorded no enum, which is one
    /// run's two halves disagreeing: `E0841` refuses a call whose type argument
    /// is not an enum before lowering runs.
    pub(crate) fn written_enum_constant(
        &mut self,
        b: BlockId,
        call: &nvs_types::expr_table::ResolvedCall,
    ) -> ValueId {
        let name = call
            .written()
            .written_enum
            .as_ref()
            .unwrap_or_else(|| {
                panic!(
                    "nvs-ir: `{}::{}` needs the enum written at its call site, and nvs_types \
                     recorded none — did this program pass nvs_types::check_program with the \
                     same table?",
                    call.class, call.method
                )
            })
            .to_string();
        let (v, _) = self.emit(b, Ty::Str, InstKind::ConstStr(name));
        self.own_temporary(v);
        v
    }

    /// The array a member on `nvs_stdlib::registry::ROUTE_ATTRIBUTE_MEMBERS`
    /// takes as its argument 0: every routed method's folded attribute
    /// payload, keyed by its `Class::method` label.
    ///
    /// Built fresh for each call out of the constants the checker recorded —
    /// one array and one payload object per entry — and staged as a temporary,
    /// so it is released with the call's other borrowed arguments.
    /// [`Self::written_enum_constant`] owns where every caller emits it.
    ///
    /// # Panics
    ///
    /// Panics naming the member when the checker recorded no payloads, which is
    /// one run's two halves disagreeing: a call the checker refused never
    /// reaches lowering.
    pub(crate) fn route_attributes_constant(
        &mut self,
        b: BlockId,
        call: &nvs_types::expr_table::ResolvedCall,
        env: &mut Env,
    ) -> ValueId {
        let entries = call.written().route_attributes.clone().unwrap_or_else(|| {
            panic!(
                "nvs-ir: `{}::{}` needs the attribute payloads folded at its call site, and \
                 nvs_types recorded none — did this program pass nvs_types::check_program with \
                 the same table?",
                call.class, call.method
            )
        });
        let (v, _) = self.emit_const_arg(&nvs_types::ConstArg::Array(entries), None, env, b);
        self.own_temporary(v);
        v
    }

    /// The constant a member on `nvs_stdlib::registry::SOURCE_MEMBERS`
    /// takes as its argument 0: where this call site is, as
    /// [`InstKind::SourceConst`] carries it.
    ///
    /// Ahead of everything the call itself wrote, receiver included, for the
    /// reason that roster's twin gives — what a producer is handed here is a
    /// constant *of* the call rather than a value in it, and one position for
    /// every producer beats a position that moves. `dump` is variadic, so a
    /// trailing slot would be a slot no reader of `args` can point at.
    ///
    /// Not refcounted, so nothing retains or releases it, and emitted before
    /// the receiver is opened so that a `?->` guard's branch cannot come
    /// between a constant and its use — both for [`Self::written_type_constants`]'s
    /// reasons exactly.
    pub(crate) fn producer_source(&mut self, b: BlockId) -> ValueId {
        let source = Some(self.source());
        self.emit(
            b,
            Ty::ClassDesc,
            InstKind::SourceConst {
                source,
                restricted: None,
            },
        )
        .0
    }

    /// The constant a member on `nvs_stdlib::registry::CALL_SITE_MEMBERS` takes
    /// as its **last** argument: the class this frame's statements are inside,
    /// carried as the enclosing `Class::member` half of the same
    /// [`InstKind::SourceConst`] a producer is handed.
    ///
    /// One instruction for both rosters rather than a second constant carrying
    /// the class alone, because the datum is already in this one and a helper
    /// reading it goes through `nvs_runtime::source::of_operand` either way. A
    /// descriptor address would be smaller and is what
    /// [`Self::written_type_constants`] hands over — but a *call site* is not a
    /// class reference: a script frame has none at all, and a class the unit
    /// declares no descriptor for would be a compile refusal where the answer
    /// wanted is "no class".
    ///
    /// Emitted before the receiver is opened, and not refcounted, for
    /// [`Self::producer_source`]'s reasons exactly. The call at `span` adds
    /// its restricted-act list where the checker recorded one
    /// (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
    pub(crate) fn call_site(&mut self, b: BlockId, span: nvs_diagnostics::Span) -> ValueId {
        let source = Some(self.source());
        let restricted = self.exprs.restricted_acts(span).cloned();
        self.emit(
            b,
            Ty::ClassDesc,
            InstKind::SourceConst { source, restricted },
        )
        .0
    }

    /// [`Helper::RestrictedErasedAct`] on `receiver`, before the call or
    /// property access through a `mixed` or `object` receiver at `span` acts
    /// on its member `name` (`act` is `nvs_runtime::source::Act`'s byte).
    /// Emits nothing where the checker recorded no list for `span`, so a
    /// program with no `[[restrict]]` table pays nothing
    /// (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
    pub(crate) fn restricted_erased_act(
        &mut self,
        b: BlockId,
        span: nvs_diagnostics::Span,
        receiver: ValueId,
        name: &str,
        act: u8,
        env: &mut Env,
    ) {
        let Some(restricted) = self.exprs.restricted_acts(span).cloned() else {
            return;
        };
        let source = Some(self.source());
        let (site, _) = self.emit(
            b,
            Ty::ClassDesc,
            InstKind::SourceConst {
                source,
                restricted: Some(restricted),
            },
        );
        let (member, _) = self.emit(b, Ty::Str, InstKind::ConstStr(name.to_owned()));
        let (act, _) = self.emit(b, Ty::Int, InstKind::ConstInt(i64::from(act)));
        self.emit_fallible(
            b,
            Ty::Tagged,
            InstKind::HelperCall {
                helper: Helper::RestrictedErasedAct,
                args: crate::ir::Args::from([receiver, member, act, site]),
            },
            env,
        );
    }

    /// The id a member on `nvs_stdlib::registry::QUERY_SITE_MEMBERS` takes as
    /// its **last** argument: the call at `span`, as
    /// [`InstKind::QuerySiteConst`] carries it.
    ///
    /// The IR records the span and `nvs-codegen` turns it into the program-wide
    /// number, so a function lowered alone needs no count of the sites before
    /// it. Not refcounted, and emitted before the receiver is opened, for
    /// [`Self::producer_source`]'s reasons exactly.
    ///
    /// It also carries whether the checker proved the call binds no `secret`
    /// value (`nvs_types::expr_table::ExprTable::plain_binds`), read under the
    /// same span. A call with no record carries `false`.
    pub(crate) fn query_site_constant(
        &mut self,
        b: BlockId,
        span: nvs_diagnostics::Span,
    ) -> ValueId {
        let plain_binds = self.exprs.plain_binds(span);
        self.emit(
            b,
            Ty::Int,
            InstKind::QuerySiteConst {
                site: Some(span),
                plain_binds,
            },
        )
        .0
    }

    /// The constant a member on `nvs_stdlib::registry::PREPARED_MEMBERS` takes
    /// as its argument 0: what the checker prepared out of the literal the call
    /// at `span` was written with, as [`InstKind::PreparedConst`] carries it.
    ///
    /// The whole of this crate's half of that channel. `nvs_types` files what
    /// it prepared under the **call's** span — which is the only address this
    /// frame holds — and the fact is read out of the same table every other
    /// resolved fact about the call comes from, so a checking run and a lowering
    /// run cannot disagree about which pattern was prepared.
    ///
    /// A call the fold did not read emits the zero word rather than no
    /// instruction: the slot is part of the member's ABI, and a path that
    /// skipped it would leave the helper reading past its own arguments.
    /// Emitted before the receiver is opened and not refcounted, for
    /// [`Self::producer_source`]'s reasons exactly.
    pub(crate) fn prepared_constant(&mut self, b: BlockId, span: nvs_diagnostics::Span) -> ValueId {
        let fact = self
            .exprs
            .prepared(span)
            .map(|prepared| match prepared.fact {
                nvs_types::expr_table::PreparedFact::RegexTier(nvs_types::RegexTier::Linear) => {
                    Prepared::RegexLinear
                }
                nvs_types::expr_table::PreparedFact::RegexTier(
                    nvs_types::RegexTier::Backtracking,
                ) => Prepared::RegexBacktracking,
                nvs_types::expr_table::PreparedFact::CldrPattern => Prepared::CldrPattern,
                nvs_types::expr_table::PreparedFact::SecretDirective => Prepared::SecretDirective,
                nvs_types::expr_table::PreparedFact::ApplicationCall => Prepared::ApplicationCall,
                nvs_types::expr_table::PreparedFact::CapGrants(mask) => Prepared::CapGrants(mask),
                nvs_types::expr_table::PreparedFact::OwnFile(word) => Prepared::OwnFile(word),
            });
        self.emit(b, Ty::Int, InstKind::PreparedConst { fact }).0
    }
    /// The string a member on `nvs_stdlib::registry::PATH_GRAPH_MEMBERS` takes
    /// as its last argument: the classes its path can reach, encoded as `as
    /// propertyPath<T>`'s run-time check reads them, or the empty string where
    /// the checker bound `T` to no class.
    ///
    /// A fresh [`InstKind::ConstStr`], so it is staged as a temporary and
    /// released with the call's other borrowed arguments, for
    /// [`Self::written_enum_constant`]'s reason. Every caller emits it after
    /// its temporaries mark.
    pub(crate) fn path_graph_constant(
        &mut self,
        b: BlockId,
        nodes: Option<&[nvs_types::expr_table::PathNode]>,
    ) -> ValueId {
        let encoded = nodes.map(convert::encode_path_graph).unwrap_or_default();
        let (v, _) = self.emit(b, Ty::Str, InstKind::ConstStr(encoded));
        self.own_temporary(v);
        v
    }
    /// The string a member on `nvs_stdlib::registry::ANSWERED_COUNT_MEMBERS`
    /// takes as its last argument: a line `name count` for each method the
    /// answers name. Staged as [`Self::path_graph_constant`] is.
    ///
    /// # Panics
    ///
    /// Panics naming the member when the checker recorded no counts, which is
    /// one run's two halves disagreeing.
    pub(crate) fn answered_counts_constant(
        &mut self,
        b: BlockId,
        call: &nvs_types::expr_table::ResolvedCall,
    ) -> ValueId {
        let counts = call.written().answered.as_ref().unwrap_or_else(|| {
            panic!(
                "nvs-ir: `{}::{}` needs the parameter count of each method it answers, and \
                 nvs_types recorded none",
                call.class, call.method
            )
        });
        let mut encoded = String::new();
        for (name, count) in counts {
            encoded.push_str(name);
            encoded.push(' ');
            encoded.push_str(&count.to_string());
            encoded.push('\n');
        }
        let (v, _) = self.emit(b, Ty::Str, InstKind::ConstStr(encoded));
        self.own_temporary(v);
        v
    }
    /// Appends one instruction that cannot fail. In a debug build a property
    /// read carries its statement, which the lend check names when the read
    /// finds a lent slot's poison ([`InstKind::LendPoison`]).
    pub(crate) fn emit(&mut self, b: BlockId, ty: Ty, kind: InstKind) -> (ValueId, Ty) {
        let v = self.ids.next_value();
        let raise_site = (cfg!(debug_assertions)
            && matches!(kind, InstKind::FieldGet { .. } | InstKind::StaticGet { .. }))
        .then(|| self.source());
        self.blocks[b.index() as usize].insts.push(Inst {
            result: Some(v),
            ty: Some(ty),
            kind,
            on_error: None,
            raise_site,
        });
        (v, ty)
    }
    /// [`Self::emit`] for a call-shaped instruction: the same append, plus
    /// `rule:errors/propagation`'s error edge to
    /// a landing block built for this exact program point.
    ///
    /// Every instruction that returns a status goes through here, and nothing
    /// else does — see [`Inst::on_error`]'s own doc comment for that split.
    pub(crate) fn emit_fallible(
        &mut self,
        b: BlockId,
        ty: Ty,
        kind: InstKind,
        env: &Env,
    ) -> (ValueId, Ty) {
        let landing = self.landing_block(env);
        let v = self.ids.next_value();
        self.blocks[b.index() as usize].insts.push(Inst {
            result: Some(v),
            ty: Some(ty),
            kind,
            on_error: Some(landing),
            raise_site: None,
        });
        (v, ty)
    }
    /// [`Self::emit_fallible`] for an instruction `nvs-codegen` raises
    /// **inline** rather than through a callee: the same error edge, and
    /// beside it the site that raise renders itself from
    /// ([`crate::ir::Inst::raise_site`]).
    ///
    /// The checked arithmetic rows are the whole of what comes through here,
    /// and the site is [`Self::source`] — the very datum a `throw` in this
    /// statement would be compiled with, so whichever of the two raises, the
    /// exception names the same place
    /// (`rule:errors/a-record-names-where-it-was-produced`).
    pub(crate) fn emit_raising(
        &mut self,
        b: BlockId,
        ty: Ty,
        kind: InstKind,
        env: &Env,
    ) -> (ValueId, Ty) {
        let landing = self.landing_block(env);
        let site = self.source();
        let v = self.ids.next_value();
        self.blocks[b.index() as usize].insts.push(Inst {
            result: Some(v),
            ty: Some(ty),
            kind,
            on_error: Some(landing),
            raise_site: Some(site),
        });
        (v, ty)
    }
    /// A copy of `env` for a branch arm, a loop header or a join with no edge. It is
    /// written into a map an earlier join freed when one has room for it, so it
    /// allocates only when none does.
    pub(crate) fn fork_env(&mut self, env: &Env) -> Env {
        // A map with the same number of buckets first, else the smallest with room. The pool
        // has at most `ENV_POOL` maps, so the search reads a few lengths.
        let pick = self
            .env_pool
            .iter()
            .position(|kept| kept.capacity() == env.capacity())
            .or_else(|| {
                self.env_pool
                    .iter()
                    .enumerate()
                    .filter(|(_, kept)| kept.capacity() >= env.len())
                    .min_by_key(|(_, kept)| kept.capacity())
                    .map(|(at, _)| at)
            });
        let Some(at) = pick else {
            return env.clone();
        };
        let mut fork = self.env_pool.swap_remove(at);
        if fork.capacity() == env.capacity() {
            // The same number of buckets: the table is copied as it is, with no rehash.
            fork.clone_from(env);
        } else {
            fork.extend(env.iter().map(|(name, value)| (Rc::clone(name), *value)));
        }
        fork
    }

    /// An empty environment with room for `room` locals: the smallest map an earlier
    /// function or join freed that has the room, else a new one.
    pub(crate) fn fresh_env(&mut self, room: usize) -> Env {
        let pick = self
            .env_pool
            .iter()
            .enumerate()
            .filter(|(_, kept)| kept.capacity() >= room)
            .min_by_key(|(_, kept)| kept.capacity())
            .map(|(at, _)| at);
        match pick {
            Some(at) => self.env_pool.swap_remove(at),
            None => Env::with_capacity_and_hasher(room, Default::default()),
        }
    }

    /// Keeps `env`'s room for a later [`Self::fork_env`], once nothing reads it.
    pub(crate) fn recycle_env(&mut self, mut env: Env) {
        if env.capacity() > 0 && env.capacity() <= ENV_ROOM && self.env_pool.len() < ENV_POOL {
            env.clear();
            self.env_pool.push(env);
        }
    }

    /// Merges `incoming` into `env`, as [`Self::merge_envs`] does, and keeps the replaced
    /// map's room for a later [`Self::fork_env`].
    pub(crate) fn merge_into<E: EdgeEnv>(
        &mut self,
        merge_block: BlockId,
        incoming: Vec<(BlockId, E)>,
        pre_branch_env: &Env,
        env: &mut Env,
    ) {
        let merged = self.merge_envs(merge_block, incoming, pre_branch_env);
        let replaced = std::mem::replace(env, merged);
        self.recycle_env(replaced);
    }
    /// A fresh landing block for a failure raised at this program point: what
    /// this frame owes on the error path, and where control goes next.
    ///
    /// One block per call site rather than one shared per region, because a
    /// `catch` handler's phis need a distinct predecessor per site — see
    /// [`Inst::on_error`].
    ///
    /// The two exits release different things, and the asymmetry is the whole
    /// point:
    ///
    /// * **Propagating** out of the frame, every refcounted local still live
    ///   here is dropped, exactly the sweep [`Self::release_all_locals`]
    ///   already performs at an ordinary `return`. Without it a throw would
    ///   leak every one of them.
    /// * **Reaching a `catch` in this same frame** releases nothing the
    ///   handler still names: it and everything after it name those locals,
    ///   and the binding each one has on the exception path travels through
    ///   this site's entry in [`TryFrame::edges`] into the handler's phis.
    ///   That exit is taken on a `THROWN` alone, so it comes with a second
    ///   block for every other non-`OK` status — [`Terminator::Catch`]'s
    ///   `onward` — which performs exactly the sweep the propagating exit
    ///   above does, since such a status leaves the frame without the handler
    ///   ever naming a thing.
    ///
    /// **The catchable exit is a block of its own**, and that block rather
    /// than this one is what goes on [`TryFrame::edges`]. A landing site is
    /// the one place two exits leave through a single block, so anything
    /// written into it lands on both — and [`Self::merge_envs`] writes into
    /// its incoming blocks. See the body for the double release that avoids.
    ///
    /// That block is also where [`InstKind::SeedRaiseSite`] goes, carrying
    /// [`Self::source`] in [`Inst::raise_site`]: reaching a handler in this
    /// frame is the one exception path that pushes no frame label, so it is
    /// the one place a failure raised with no site of its own — a helper's
    /// fault — would be caught naming nowhere.
    ///
    /// [`Self::owned_temporaries`] has no `Env` entry for a handler to find a
    /// value through, so the entries the abandoned expression staged are
    /// released ahead of **both** exits. Those are the ones above
    /// [`TryFrame::entered`]. An entry below it belongs to an expression
    /// around the region — `f(g(), h() catch (E) => 5)` still passes `g()`'s
    /// result after the arm — so only the `onward` exit releases it. Every
    /// value is defined in a block that dominates this one, so the releases
    /// need no phi of their own.
    ///
    /// The sweep covers what a producer actually **staged**, and reads no
    /// [`TemporaryKind`]: a transferred argument is as much this frame's to
    /// drop on the way to a call it never reached as an owned one is.
    ///
    /// Every by-reference argument still on [`Self::pending_refs`] is released
    /// beside them, split at the same point, out of its slot: the slot owns one reference
    /// ([`Ty::Ref`]'s refcounting section), and the copy-back that would have
    /// moved it into the holder sits on the normal edge only. The holder keeps
    /// its pre-call value, so a callee's write before it threw is dropped, as
    /// `rule:statements/inout-is-the-by-reference-spelling` states.
    pub(crate) fn landing_block(&mut self, env: &Env) -> BlockId {
        let b = self.new_block();
        // The block's list takes its room once, so a landing block allocates at most once for
        // its releases, however many there are.
        let refs = self
            .pending_refs
            .iter()
            .map(|staged| {
                2 * usize::from(staged.ty.is_refcounted()) + usize::from(staged.held.is_some())
            })
            .sum::<usize>();
        // With no handler in reach, this block also releases every local, so its room
        // counts them too, and `release_all_locals` finds the room already there.
        let caught = self.try_stack.iter().any(|frame| frame.handler.is_some());
        let locals = match caught {
            true => 0,
            false => env.values().filter(|(_, ty)| ty.is_refcounted()).count(),
        };
        self.blocks[b.index() as usize]
            .insts
            .reserve(self.owned_temporaries.len() + refs + locals);
        // The innermost frame that actually has a handler — not simply the
        // innermost frame. See [`TryFrame::handler`] for the one shape that
        // sits on the stack without being a destination.
        let innermost = self
            .try_stack
            .iter()
            .rposition(|frame| frame.handler.is_some());
        let entered = innermost.map_or(InFlight::default(), |at| self.try_stack[at].entered);
        let staged = self.in_flight();
        self.release_in_flight(b, entered, staged);
        match innermost.map(|at| (at, self.try_stack[at].handler)) {
            Some((at, Some(handler))) => {
                // The catchable exit gets a block of its own, and it is that
                // one — never `b` — the region records as an incoming edge.
                // `Self::merge_envs` writes into an incoming block
                // (`Self::release_merged_away`), and what it writes there is
                // owed on the way *into* the handler alone: a name the
                // dispatch drops is still swept by `onward` below on the way
                // out of the frame. Recording `b` would put that release ahead
                // of a terminator both exits leave through, so a `FATAL` raised
                // under a `try` holding any conditionally-bound refcounted
                // name — a `foreach`'s own reserved binding is the one every
                // program has — would release it twice.
                let caught = self.new_block();
                // The one edge on which nothing ever names where the failure
                // happened: no frame is unwound out of a throw caught in its
                // own frame, and a helper's fault renders no site of its own.
                // The statement whose call failed is that site, and the
                // instruction writes only where nothing else already did —
                // `InstKind::SeedRaiseSite` owns the rest.
                let site = self.source();
                self.blocks[caught.index() as usize].insts.push(Inst {
                    result: None,
                    ty: None,
                    kind: InstKind::SeedRaiseSite,
                    on_error: None,
                    raise_site: Some(site),
                });
                self.seal(caught, Terminator::Jump(handler));
                // A call after another with no rebinding between them reaches
                // the handler with the same bindings, so the edges share them.
                let shared = match self.try_stack[at].edges.last() {
                    Some((_, last)) if **last == *env => Rc::clone(last),
                    _ => Rc::new(self.fork_env(env)),
                };
                self.try_stack[at].edges.push((caught, shared));
                // The uncatchable-status exit, and the one place this frame's
                // locals are dropped on a path that neither returns nor enters
                // a handler — see `Terminator::Catch`'s own doc comment. What
                // was staged around the region is dropped here too, because no
                // expression goes on after this exit.
                let onward = self.new_block();
                self.release_in_flight(onward, InFlight::default(), entered);
                self.release_all_locals(onward, env, None);
                let frame = self.frame_label();
                self.seal(onward, Terminator::Propagate { frame });
                self.seal(
                    b,
                    Terminator::Catch {
                        handler: caught,
                        onward,
                    },
                );
            }
            Some((_, None)) => unreachable!("rposition only matches a frame with a handler"),
            None => {
                self.release_all_locals(b, env, None);
                let frame = self.frame_label();
                self.seal(b, Terminator::Propagate { frame });
            }
        }
        b
    }
    /// The heights of the two in-flight stacks now, which a region records
    /// as it is entered.
    fn in_flight(&self) -> InFlight {
        InFlight {
            temporaries: self.owned_temporaries.len(),
            refs: self.pending_refs.len(),
        }
    }
    /// Releases into `b` every value staged from `from` up to `to`, and takes
    /// none off its stack: the normal edge still has them.
    fn release_in_flight(&mut self, b: BlockId, from: InFlight, to: InFlight) {
        for at in from.temporaries..to.temporaries {
            let (v, _) = self.owned_temporaries[at];
            self.emit_release(b, v);
        }
        for at in from.refs..to.refs {
            let (slot, ty) = (self.pending_refs[at].slot, self.pending_refs[at].ty);
            if ty.is_refcounted() {
                let (v, _) = self.emit(b, ty, InstKind::RefLoad { slot });
                self.emit_release(b, v);
            }
        }
        for at in from.refs..to.refs {
            if let Some(object) = self.pending_refs[at].held {
                self.emit_release(b, object);
            }
        }
    }
    /// This frame's backtrace label, `Class::method() at <file>:<line>`.
    ///
    /// `<file>` is the source's name exactly as it was opened — the path as
    /// given on the command line — so the rendered trace is byte-for-byte
    /// identical on every platform. `<line>` is the enclosing statement's,
    /// from the span `rule:testing/debug-probes`'s per-statement id already carries.
    ///
    /// Both halves of that position come from [`Self::source`], so the record
    /// `rule:errors/a-record-names-where-it-was-produced` asks a producer for
    /// and this string cannot disagree about where a statement is.
    ///
    /// **The rendered string is a backtrace spelling, and no record is built
    /// from it.** An envelope carries content rather than presentation
    /// (`rule:errors/diagnostic-record`), so a reader wanting the file alone
    /// would have to parse it back apart. Its leading half is a *frame* name
    /// rather than a member — a script frame's is `script` or
    /// [`file_script_label`]'s `file#<digest>$script`, exactly where
    /// [`Self::member`] is `None`. And it exists only where a landing block
    /// does, reaching compiled code through [`Terminator::Propagate`] alone,
    /// so a producer called from a statement that needs no error path has no
    /// constant here at all and gets one emitted at its own call.
    ///
    /// The label, the file and the line are kept apart
    /// ([`FrameLabel`](crate::ir::FrameLabel)): the label is the function's
    /// shared string and the file is [`shared_file_name`]'s, so a landing
    /// block builds no string.
    pub(crate) fn frame_label(&mut self) -> crate::ir::FrameLabel {
        crate::ir::FrameLabel {
            label: std::sync::Arc::clone(&self.fn_label),
            at: Some(self.source()),
        }
    }
    /// The one-based line of the statement being lowered, as
    /// [`Self::source`] gives it.
    fn line(&self) -> u32 {
        let (line, _) = self.src.line_col(self.cur_stmt_span.start);
        u32::try_from(line + 1).expect("far more lines than a source file can hold")
    }
    /// Where the statement being lowered is, in
    /// `rule:errors/a-record-names-where-it-was-produced`'s three parts: the
    /// file as the program named it, its one-based line, and the enclosing
    /// `Class::member` where there is one.
    ///
    /// **This is the one derivation of that datum**, and both readers the rule
    /// names come off it — a record's envelope, through the constant emitted at
    /// the producer's own call, and [`Self::frame_label`], by rendering it. Two
    /// spellings that agree today is the thing the rule exists to rule out, so
    /// nothing else builds one.
    ///
    /// No second position table is read for it: the line is the one the span
    /// `rule:testing/debug-probes`'s per-statement id already carries, and the
    /// member is [`Self::member`], which a script frame has none of.
    ///
    /// The file and member are this frame's [`crate::ir::SitePart`], made at
    /// the first site and shared by every site after it. That first site's
    /// line is the part's base line, and each site keeps its offset from it.
    pub(crate) fn source(&self) -> crate::ir::Site {
        let line = self.line();
        let part = self.site_part.get_or_init(|| {
            std::sync::Arc::new(crate::ir::SitePart {
                file: shared_file_name(self.src),
                member: self.member.clone(),
                first_line: line,
            })
        });
        let offset = i64::from(line) - i64::from(part.first_line);
        crate::ir::Site {
            part: std::sync::Arc::clone(part),
            offset: i32::try_from(offset).expect("far more lines than a source file can hold"),
        }
    }
    /// Appends an [`InstKind::Safepoint`] to `b`, with the error edge `env`
    /// gives every fallible instruction. It is the one emitter of a poll, at a
    /// function's entry and on a loop's back edge alike.
    ///
    /// A poll that stops the request returns `FATAL` from the middle of the
    /// frame, and every local bound in `env` is still this frame's. The
    /// landing block releases them, as [`crate::ir::Inst::on_error`]'s doc
    /// says every status needs. At a function's entry `env` holds the
    /// parameters, so the entry poll is emitted after the last
    /// [`InstKind::Param`]: a stop there, or the recursion error its stack
    /// check raises, releases the arguments the callee owns
    /// (`rule:errors/stack-depth`).
    pub(crate) fn emit_safepoint(&mut self, b: BlockId, env: &Env) {
        let landing = self.landing_block(env);
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::Safepoint,
            on_error: Some(landing),
            raise_site: None,
        });
    }
    /// Appends `rule:classes/revocable-objects`'s [`InstKind::CheckRevoked`]
    /// on `object` to `b`, before a property read or write, a method call or a
    /// `clone`, when the member the access resolved to belongs to `class` and
    /// `class` may hold a revocable object. A class outside
    /// `nvs_types::revocable::RevocableTypes` has no revocable subclass, so an
    /// access through it compiles nothing, and a program with no revocable
    /// class compiles no check at all. Only an object operand is checked: an
    /// access through `mixed` is checked inside the runtime's erased entry.
    ///
    /// `object` must already be staged where the frame owes its release, so
    /// the landing block drops it if the check throws.
    pub(crate) fn emit_revoked_check(
        &mut self,
        b: BlockId,
        object: ValueId,
        object_ty: Ty,
        class: &str,
        env: &Env,
    ) {
        if object_ty != Ty::Object
            || !self.exprs.has_revocable()
            || !self.exprs.may_be_revocable_class(class)
        {
            return;
        }
        let source = Some(self.source());
        let (site, _) = self.emit(
            b,
            Ty::ClassDesc,
            InstKind::SourceConst {
                source,
                restricted: None,
            },
        );
        let landing = self.landing_block(env);
        let raise_site = self.source();
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::CheckRevoked { object, site },
            on_error: Some(landing),
            raise_site: Some(raise_site),
        });
    }
    /// Appends one [`InstKind::DeprecationCheck`] to `b` for each check in
    /// `checks`, each with the error edge `env` gives every fallible
    /// instruction.
    pub(crate) fn emit_deprecation_checks(
        &mut self,
        b: BlockId,
        checks: &[nvs_types::expr_table::DeprecationCheck],
        env: &Env,
    ) {
        for check in checks {
            let landing = self.landing_block(env);
            self.blocks[b.index() as usize].insts.push(Inst {
                result: None,
                ty: None,
                kind: InstKind::DeprecationCheck {
                    message: check.message.clone(),
                    at: check.at.clone(),
                },
                on_error: Some(landing),
                raise_site: None,
            });
        }
    }
    /// Appends an [`InstKind::Retain`] on `v` to `b` — see the module docs'
    /// refcounting-policy section for when a call site actually wants one;
    /// this just emits the instruction unconditionally, since every caller
    /// has already checked [`Ty::is_refcounted`] itself.
    pub(crate) fn emit_retain(&mut self, b: BlockId, v: ValueId) {
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::Retain { operand: v },
            on_error: None,
            raise_site: None,
        });
    }
    /// Appends an [`InstKind::Release`] on `v` to `b` — see [`Self::emit_retain`].
    pub(crate) fn emit_release(&mut self, b: BlockId, v: ValueId) {
        self.blocks[b.index() as usize]
            .insts
            .push(Self::release_inst(v));
    }
    /// The [`InstKind::Release`] of `v` that [`Self::emit_release`] appends,
    /// for a caller that already borrows the block's list.
    pub(crate) fn release_inst(v: ValueId) -> Inst {
        Inst {
            result: None,
            ty: None,
            kind: InstKind::Release { operand: v },
            on_error: None,
            raise_site: None,
        }
    }
    /// Reconciles the representation an expression produced with the one the
    /// position it lands in declares — the **one** place
    /// [`InstKind::Tag`]/[`InstKind::Untag`] are emitted.
    ///
    /// The two representations can differ for exactly one reason: the checker
    /// accepted an assignment, an argument or a `return` whose declared type
    /// is wider than the value's own. That is [`Ty::Tagged`] for every wider
    /// type but one (see its own doc comment), so most of this is widening
    /// into it or narrowing back out of it; any mismatch not in the table
    /// below is a bug in this crate rather than a conversion, and is left
    /// alone for the instruction that consumes it to reject.
    ///
    /// The exception is `rule:types/conversion`'s implicit `int`/`uint` → `float`
    /// widening, whose target is a machine representation rather than a tag,
    /// and which **can fail** — so unlike the two tag instructions it is a
    /// helper call carrying an error edge, and it is why this takes `env`.
    ///
    /// Ownership is unchanged in every direction: `Tag`/`Untag` transfer the
    /// operand's reference to their result and the numeric rows have no
    /// reference to transfer, so no caller needs a retain or a release around
    /// one, and the [`is_aliasing_read`]-keyed retain every boundary already
    /// emits still applies exactly once — to whichever of the two values that
    /// boundary ends up storing.
    pub(crate) fn coerce(
        &mut self,
        cur: BlockId,
        v: ValueId,
        from: Ty,
        to: Ty,
        env: &mut Env,
    ) -> ValueId {
        match (from, to) {
            (a, b) if a == b => v,
            // `rule:types/conversion`'s one implicit conversion: "`int` or `uint`
            // widening into a `float` position", which is exactly what a
            // declared type wider than the value's own is here. It is the
            // *same* conversion `$n as float` performs — exact, or throwing
            // above 2^53 where an `f64` stops representing every integer —
            // and `rule:types/implicit-widening` says so outright, so it is the same
            // fallible helper and
            // not a `fcvt_from_sint` this function could emit on its own.
            //
            // That is why this one takes `env`, and why every caller passes
            // it: a conversion carrying `rule:errors/propagation`'s error edge needs the
            // frame's landing block, which only the environment names.
            (Ty::Int | Ty::Uint, Ty::Float) => {
                let helper = if from == Ty::Int {
                    Helper::IntToFloat
                } else {
                    Helper::UintToFloat
                };
                self.emit_fallible(
                    cur,
                    Ty::Float,
                    InstKind::HelperCall {
                        helper,
                        args: crate::ir::Args::from([v]),
                    },
                    env,
                )
                .0
            }
            // The union `rule:types/arithmetic` gives integer `/` reaches a declared
            // `float` the same way, but its representation is already
            // [`Ty::Tagged`] rather than an integer one, so the row is the
            // one that reads the runtime tag. `nvs_types` is what decided the
            // position accepts it (`expr::assign::is_assignable`); this only
            // performs it.
            (Ty::Tagged, Ty::Float) => {
                self.emit_fallible(
                    cur,
                    Ty::Float,
                    InstKind::HelperCall {
                        helper: Helper::TaggedToFloat,
                        args: crate::ir::Args::from([v]),
                    },
                    env,
                )
                .0
            }
            // `rule:types/class-reference`'s `?class<T>`: `null` into a class-reference
            // position is the *null descriptor*, which is the zero word
            // relabelled — see [`Ty::ClassDesc`] for why that representation
            // holds `null` at all, and [`InstKind::Reinterpret`] for why a
            // relabelling is free. Ahead of the tagging rows below only in
            // reading order; neither target overlaps.
            (Ty::Null, Ty::ClassDesc) => {
                let (zero, _) = self.emit(cur, Ty::Int, InstKind::ConstInt(0));
                self.emit(cur, Ty::ClassDesc, InstKind::Reinterpret { operand: zero })
                    .0
            }
            (_, Ty::Tagged) => self.emit(cur, Ty::Tagged, InstKind::Tag { operand: v }).0,
            (Ty::Tagged, _) => self.emit(cur, to, InstKind::Untag { operand: v }).0,
            _ => v,
        }
    }
    /// The machine word behind a [`Ty::ClassDesc`] operand, as a [`Ty::Int`] a
    /// `BinOp` has a row for — and the zero word for the literal `null`, which
    /// is the same value a missed [`InstKind::ClassDescIn`] answers with.
    ///
    /// The one question every site asking "is this `?class<T>` null?" reduces
    /// to. [`Ty::ClassDesc`]'s own doc comment lists those sites and owns why
    /// they cannot read `Ty::Tagged` off the operand instead.
    pub(crate) fn class_desc_word(&mut self, v: ValueId, ty: Ty, cur: BlockId) -> ValueId {
        match ty {
            Ty::Null => self.emit(cur, Ty::Int, InstKind::ConstInt(0)).0,
            _ => {
                self.emit(cur, Ty::Int, InstKind::Reinterpret { operand: v })
                    .0
            }
        }
    }
    /// Appends an [`InstKind::RefStore`] to `b` — see that variant's own doc
    /// comment for the release-the-old half it performs itself, and
    /// [`Ty::Ref`] for the invariant the pair maintains.
    pub(crate) fn emit_ref_store(&mut self, b: BlockId, slot: ValueId, value: ValueId) {
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::RefStore { slot, value },
            on_error: None,
            raise_site: None,
        });
    }
    /// Appends an [`InstKind::FieldSet`] to `b` — see
    /// [`Self::lower_reassignment`]'s property-target arm for the retain/
    /// release policy wrapped around this.
    pub(crate) fn emit_field_set(
        &mut self,
        b: BlockId,
        object: ValueId,
        class: std::sync::Arc<str>,
        field: std::sync::Arc<str>,
        value: ValueId,
    ) {
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::FieldSet {
                object,
                class,
                field,
                value,
            },
            on_error: None,
            raise_site: None,
        });
    }
    /// Appends an [`InstKind::StaticSet`] to `b` — see
    /// [`Self::lower_store`]'s static-property arm for the retain/release
    /// policy wrapped around this, which is [`Self::emit_field_set`]'s
    /// unchanged.
    pub(crate) fn emit_static_set(
        &mut self,
        b: BlockId,
        class: std::sync::Arc<str>,
        name: std::sync::Arc<str>,
        value: ValueId,
    ) {
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::StaticSet { class, name, value },
            on_error: None,
            raise_site: None,
        });
    }
    /// Appends an [`InstKind::ReleaseHold`] to `b`.
    pub(crate) fn emit_release_hold(&mut self, b: BlockId, on: bool) {
        self.blocks[b.index() as usize].insts.push(Inst {
            result: None,
            ty: None,
            kind: InstKind::ReleaseHold { on },
            on_error: None,
            raise_site: None,
        });
    }
    /// Appends an [`InstKind::ArraySet`] to `b`, yielding the array that now
    /// holds the entry — see that variant's own doc comment for the
    /// consume-one-reference-yield-one protocol, and
    /// [`Self::lower_reassignment`]'s `Index`-target arm for the retain policy
    /// wrapped around this and for where the result is written back to.
    pub(crate) fn emit_array_set(
        &mut self,
        b: BlockId,
        array: ValueId,
        key: ValueId,
        value: ValueId,
    ) -> ValueId {
        self.emit(
            b,
            Ty::Array,
            InstKind::ArraySet {
                array,
                key,
                value,
                lent: false,
            },
        )
        .0
    }
    /// Appends an [`InstKind::ArrayAppend`] to `b`, yielding the array that
    /// now holds the entry — see [`Self::emit_array_set`], whose protocol this
    /// shares.
    ///
    /// Unlike that one it goes through [`Self::emit_fallible`]: an append is
    /// the one array write with an outcome other than success, since PHP
    /// refuses one whose next integer key is already live
    /// (`nvs_runtime::array`'s *the append is the one array write with a fault
    /// channel*). Neither operand needs anything of the landing block — the
    /// refusal releases the value it was handed and leaves the array's
    /// reference where the frame's own slot already names it.
    pub(crate) fn emit_array_append(
        &mut self,
        b: BlockId,
        array: ValueId,
        value: ValueId,
        env: &mut Env,
    ) -> ValueId {
        self.emit_fallible(b, Ty::Array, InstKind::ArrayAppend { array, value }, env)
            .0
    }
    /// Binds `name` to `(v, ty)` in `env` — every `var`/typed local
    /// declaration and every plain reassignment goes through here, `source`
    /// being the already-lowered right-hand-side expression. This is the
    /// declare/reassign half of the module docs' refcounting policy (the
    /// function-exit half is [`Self::release_all_locals`]):
    ///
    /// - If `ty` [`Ty::is_refcounted`] and `source` [`is_aliasing_read`] (a
    ///   bare `$other` variable read, or a compile-time-known property read),
    ///   this bind creates a *second* durable owner of a value some other
    ///   binding already owns — retain `v` first. A fresh literal, `new`, or
    ///   a call's own result already has exactly one natural owner, so none
    ///   of those need a retain here.
    /// - If `name` already held a refcounted value — an overwrite, not a
    ///   fresh declaration — release the *old* value, always *after* the
    ///   retain above so a self-assignment (`$x = $x;`) never observes a
    ///   transient zero refcount.
    pub(crate) fn bind_local(
        &mut self,
        cur: BlockId,
        env: &mut Env,
        name: String,
        v: ValueId,
        ty: Ty,
        source: &Expr,
    ) {
        let aliasing = self.sole_operand_borrowed(source);
        self.bind_local_value(cur, env, name, v, ty, aliasing);
    }
    /// The value half of [`Self::lower_store`]: `(value, representation,
    /// whether it aliases storage another owner keeps)`.
    pub(crate) fn lower_stored(
        &mut self,
        stored: &Stored<'_>,
        expected: Option<Ty>,
        env: &mut Env,
        cur: &mut BlockId,
    ) -> (ValueId, Ty, bool) {
        match stored {
            Stored::Expr(e) => {
                let (v, ty) = self.lower_expr(e, expected, env, cur);
                (v, ty, self.sole_operand_borrowed(e))
            }
            Stored::Value(v, ty) => (*v, *ty, false),
        }
    }
    /// [`Self::bind_local`] for a value with no right-hand-side expression to
    /// judge — a read-modify-write's combined result, which is a fresh
    /// producer by construction (see [`Self::lower_read_modify_write`]).
    pub(crate) fn bind_local_value(
        &mut self,
        cur: BlockId,
        env: &mut Env,
        name: String,
        v: ValueId,
        ty: Ty,
        aliasing: bool,
    ) {
        if ty.is_refcounted() && aliasing {
            self.emit_retain(cur, v);
        }
        if let Some(&(old_v, old_ty)) = env.get(name.as_str())
            && old_ty.is_refcounted()
        {
            self.emit_release(cur, old_v);
        }
        // `$v = e` where `$v` is a `foreach (… as inout $v)` binding writes the
        // entry too — see `Self::write_through_element`, and note that the
        // header's own per-iteration binding does not come through here.
        self.write_through_element(cur, env, &name, v, ty);
        if ty.is_refcounted() {
            self.record_shared_names(env, &name, v);
        }
        env.bind(&name, (v, ty));
    }
    /// Re-points whatever holds `base` at `written`, the array an
    /// [`InstKind::ArraySet`]/[`InstKind::ArrayAppend`] just yielded.
    ///
    /// With [`RootRef::Held`], the write took the slot's own reference with a
    /// hold on, and the hold ends here once the slot has the new array.
    ///
    /// With [`RootRef::Retained`], the write took a reference of its own to a plain
    /// property's or static property's array (`Lowering::lendable_root`), so
    /// the store reads the slot's old value before it and releases it after,
    /// as every replacement of a slot does. The ownership pass lends the slot
    /// to the write and removes all three where nothing can see the slot in
    /// between. With the pass off, the write copies the array.
    ///
    /// **Otherwise no retain and no release.** Those two instructions consume one
    /// reference to the array they were given and produce one to the array
    /// they yield (see [`InstKind::ArraySet`]'s own doc comment); the
    /// reference consumed is the holder's, and the one produced replaces it in
    /// the same slot. When nothing else held the array the two are the same
    /// reference to the same allocation and this is a pure bookkeeping change
    /// with no runtime cost at all — which is the whole point of `rule:types/arrays`'s copy-on-write being a *write*-side cost.
    ///
    /// The holders that can be written back to are exactly the ones
    /// [`is_aliasing_read`] already recognises as durable storage: a bare
    /// local, a compile-time-known property, and a static property. That the
    /// list is the same list is the whole reason the paragraph above holds —
    /// a durable slot's read hands over no reference of its own, so the one
    /// the array instruction consumed was the holder's and the one it produced
    /// belongs back in the same place. A nested subscript
    /// (`$grid[0][1] = 5`) never reaches here as `base` at all:
    /// [`Self::lower_reassignment`] flattens the whole chain first and hands
    /// this its *root*, having already separated and re-pointed every level
    /// in between. Any other base is a write into a temporary and has no
    /// holder to speak of, so it panics naming itself rather than silently
    /// dropping the separation.
    ///
    /// The property arm's own `else` is unreachable, and its message carries
    /// the proof: a `PropertyAccess` span carries a `HookedProperty`, a
    /// `ShapeProperty`, a `Property` or nothing, and only a `Property`
    /// survives to here. A *hooked* property (`rule:classes/property-hooks`) is a pair of accessors
    /// rather than a slot and an *erased* one (`rule:types/erased-member-access`) is resolved by
    /// name at run time, so neither could be written back to at all;
    /// `nvs_types::expr::assign`'s `check_write_target` refuses both where the
    /// write is written, as `E0478` — PHP's own "indirect modification of
    /// overloaded property" — and `E0480`. Nothing recorded means the access
    /// was diagnosed instead, and a body holding a diagnostic is never
    /// lowered. That is the whole reason this function needs no rule for any
    /// of the others.
    ///
    /// `changed` is the [`Ty::Bool`] that says whether the element changed. A
    /// caller gives it for a property of a class that implements
    /// `PropertyChangeObserver`, and `None` for every other root.
    pub(crate) fn write_back_array(
        &mut self,
        base: &Expr,
        written: ValueId,
        root_ref: RootRef,
        changed: Option<ValueId>,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        // `($a)["0"] = "y"` writes `$a["0"]`, here and in PHP alike: the holder
        // is whatever the parentheses wrap. Every caller flattens through them
        // as well, so this is the belt to that braces.
        let base = base.unparenthesized();
        let retained = root_ref == RootRef::Retained;
        match &base.kind {
            ExprKind::Variable(name_span) => {
                let name = strip_sigil(span_text(self.src, *name_span)).to_owned();
                // `$a[] = e` where `$a` is an `inout` parameter: the holder is
                // the caller's slot, reached through the reference the
                // parameter is bound to, so the separated array goes back
                // through that slot — the store `Self::lower_store`'s
                // reference arm makes, minus its retain and release, because
                // the reference the `ArraySet` consumed was the slot's and the
                // one it produced replaces it (the paragraph above). The `Env`
                // entry stays the reference: re-pointing it at the array would
                // leave the caller's slot holding the consumed reference and
                // every later read of `$a` on a binding that is not the slot,
                // which is one write the caller never sees and one release
                // too many at the end of the frame.
                if let Some(&(slot, Ty::Ref)) = env.get(name.as_str()) {
                    let pointee = self.pointee_of(&name);
                    let written = self.coerce(*cur, written, Ty::Array, pointee, env);
                    self.emit_ref_store(*cur, slot, written);
                    if root_ref == RootRef::Held {
                        self.emit_release_hold(*cur, false);
                    }
                    return;
                }
                // A narrowed `?array<T>` root was *read* at `Ty::Array`
                // (`Lowering::untag_narrowed`), but the local it is written
                // back into is still the one tagged slot its declaration gave
                // it, and the narrowing ends with the guard. Re-tagging keeps
                // the binding's representation the one every path out of the
                // guard agrees on; the `Tag` transfers the separated array's
                // reference exactly as this arm's plain store does.
                let held = env.get(name.as_str()).map(|&(_, ty)| ty);
                let (written, ty) = if held == Some(Ty::Tagged) {
                    (
                        self.coerce(*cur, written, Ty::Array, Ty::Tagged, env),
                        Ty::Tagged,
                    )
                } else {
                    (written, Ty::Array)
                };
                // `$v[0] = e` where `$v` is a `foreach (… as inout $v)` binding:
                // the separated row is what the entry now holds.
                self.write_through_element(*cur, env, &name, written, ty);
                env.bind(&name, (written, ty));
            }
            ExprKind::PropertyAccess { object, .. } => {
                // `rule:types/a-member-every-class-of-a-union-declares`: the
                // array goes back into the slot of whichever class the
                // receiver is, one branch per class.
                if let Some(ExprInfo::UnionMember { arms }) = self.member_record(base.span) {
                    self.lower_union_member(
                        &object.expr(),
                        false,
                        arms,
                        false,
                        base,
                        env,
                        cur,
                        |this, env, cur| {
                            this.write_back_array(base, written, root_ref, changed, env, cur);
                            (written, Ty::Void)
                        },
                    );
                    return;
                }
                let Some(ExprInfo::Property {
                    class,
                    name,
                    observer,
                    change,
                    ..
                }) = self.member_record(base.span)
                else {
                    unreachable!(
                        "nvs-ir reaches an element write back through the property at {:?} \
                         carrying anything but an `ExprInfo::Property` only if a gate above \
                         it let one through, and none can — this is an invariant, not a gap. \
                         A `PropertyAccess` span carries exactly one of three entries or \
                         none: `nvs_types::expr::members::check_property_member` records \
                         `HookedProperty`, `ShapeProperty` or `Property` on every access it \
                         returns a resolved type from, and reports a diagnostic on every \
                         path it records nothing on, so a body reaching here at all had an \
                         entry. `nvs_types::expr::assign::check_write_target` then refuses \
                         the first two where the write is written — `E0478` for the pair of accessors of \
                         `rule:classes/property-observer`, `E0480` for `rule:types/erased-member-access`'s erased \
                         receiver — for all four write spellings alike, leaving `Property` \
                         as the only entry an element write's holder can still carry",
                        base.span
                    );
                };
                let class_label = class.shared();
                let field_name = name.clone();
                let (object_v, receiver_ty) = self.lower_expr(&object.expr(), None, env, cur);
                // A narrowed `?T` receiver is still one tagged slot wide, so it
                // arrives here as a `Ty::Tagged` — see
                // `Lowering::untag_receiver`, which every other write through a
                // property already goes through. Without it the `FieldSet`
                // below stores through a 128-bit "pointer" and cranelift
                // rejects the function rather than anything panicking here.
                let (object_v, receiver_ty) = self.untag_receiver(object_v, receiver_ty, *cur);
                let old = retained.then(|| {
                    self.emit(
                        *cur,
                        Ty::Array,
                        InstKind::FieldGet {
                            object: object_v,
                            class: class_label.clone(),
                            field: field_name.clone(),
                        },
                    )
                    .0
                });
                self.emit_field_set(*cur, object_v, class_label, field_name.clone(), written);
                let held = self.temporaries_mark();
                if observer.is_some() || change.is_some() {
                    self.hold_observed_write(
                        Some((object_v, receiver_ty)),
                        Some((written, Ty::Array)),
                        *cur,
                    );
                }
                if let Some(old) = old {
                    self.emit_release(*cur, old);
                }
                if root_ref == RootRef::Held {
                    self.emit_release_hold(*cur, false);
                }
                // `rule:classes/property-observer-pipeline`: an element write
                // and an element `unset` report the whole array once it is
                // stored: to `onPropertySet`, and then to `onPropertyChanged`
                // where the element changed. The root's read reported nothing
                // (see `Self::silenced_gets`).
                self.emit_after_write(
                    (object_v, receiver_ty),
                    &field_name,
                    (written, Ty::Array),
                    observer.as_deref(),
                    change.as_deref().zip(changed),
                    base.span,
                    env,
                    cur,
                );
                self.release_temporaries_since(held, *cur);
            }
            // `Class::$prop[k] = v` — `Self::static_property_of` answers the
            // slot's whole identity out of the typed-expression table, so
            // there is no receiver to evaluate and nothing that could run user
            // code a second time; the store is the field arm above minus every
            // step that needs one.
            ExprKind::StaticPropertyAccess { .. } => {
                let (class, name, _) = self.static_property_of(base);
                let old = retained.then(|| {
                    self.emit(
                        *cur,
                        Ty::Array,
                        InstKind::StaticGet {
                            class: class.clone(),
                            name: name.clone(),
                        },
                    )
                    .0
                });
                self.emit_static_set(*cur, class, name, written);
                if let Some(old) = old {
                    self.emit_release(*cur, old);
                }
                if root_ref == RootRef::Held {
                    self.emit_release_hold(*cur, false);
                }
            }
            other => guarded_by!(
                code::E_ELEMENT_WRITE_ROOT_NOT_A_PLACE,
                "nvs-ir reached an array-element write back through {other:?}. \
                 `nvs_types::expr::assign::check_write_target` refuses every root but a bare \
                 local, a compile-time-known property and a static property where the write is \
                 written, because `rule:types/arrays`'s copy-on-write separation has to be \
                 written back to whatever holds the array, so this body was not checked with \
                 the same table"
            ),
        }
    }
    /// Silences `onPropertyGet` on the root of the element path `target` when
    /// that root is a property, and returns the mark [`Self::silenced_gets`]
    /// is truncated back to once the root has been read.
    pub(crate) fn silence_root_get(&mut self, target: &Expr) -> usize {
        let mark = self.silenced_gets.len();
        let mut root = target.unparenthesized();
        if !matches!(root.kind, ExprKind::Index { .. }) {
            return mark;
        }
        while let ExprKind::Index { base, .. } = &root.kind {
            root = base.unparenthesized();
        }
        if matches!(root.kind, ExprKind::PropertyAccess { .. }) {
            self.silenced_gets.push(root.span);
        }
        mark
    }
    /// The declared type behind the `inout $name` parameter `name` — the pointee
    /// representation [`Self::ref_locals`] remembers, which the parameter's
    /// own `Env` entry cannot carry (it holds [`Ty::Ref`]).
    ///
    /// # Panics
    ///
    /// Panics for a name whose `Env` entry is a [`Ty::Ref`] that
    /// [`lower_method`] never registered — an internal inconsistency, since
    /// the two are written together and nothing else produces a [`Ty::Ref`]
    /// binding.
    pub(crate) fn pointee_of(&self, name: &str) -> Ty {
        *self.ref_locals.get(name).unwrap_or_else(|| {
            panic!(
                "nvs-ir: `${name}` is bound as a `Ty::Ref` but no pointee representation was \
                 recorded for it — bug in lower_method's by-reference parameter binding"
            )
        })
    }
    /// The top of [`Self::pending_refs`], taken by a call site before it
    /// lowers its argument list and handed back to
    /// [`Self::flush_ref_writebacks`] once its call has returned.
    ///
    /// See [`Self::pending_refs`] for why a call site needs a mark rather than
    /// draining the whole list: an enclosing call's arguments are already
    /// staged by the time a nested one is lowered.
    pub(crate) fn pending_refs_mark(&self) -> usize {
        self.pending_refs.len()
    }
    /// Emits the copy-back of every by-reference argument staged since `mark`,
    /// in staging order, and pops those entries off [`Self::pending_refs`].
    ///
    /// Each one is an [`InstKind::RefLoad`] out of the slot the call may have
    /// written, then a re-point of the holder ([`Self::write_back_holder`]).
    /// Called by the call site itself, into the block the call returned into,
    /// so the write lands where PHP's does — at the call, not at the enclosing
    /// statement. See [`Self::pending_refs`] for why `mark` is what keeps a
    /// nested call from flushing its caller's staging, and [`Ty::Ref`] for the
    /// whole representation.
    ///
    /// A copy-back into a revoked object throws. The entries after it are
    /// still staged then, and `result`, the call's own value, and the entry's
    /// object are this frame's temporaries, so the landing block releases all
    /// of them.
    pub(crate) fn flush_ref_writebacks(
        &mut self,
        mark: usize,
        (result, result_ty): (ValueId, Ty),
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        let temporaries = self.temporaries_mark();
        if result_ty.is_refcounted() {
            self.own_temporary(result);
        }
        while self.pending_refs.len() > mark {
            let staged = self.pending_refs.remove(mark);
            let object = self.temporaries_mark();
            if let Some(held) = staged.held {
                self.own_temporary(held);
            }
            let (v, _) = self.emit(*cur, staged.ty, InstKind::RefLoad { slot: staged.slot });
            self.write_back_holder(&staged.holder, v, staged.ty, env, cur);
            self.release_temporaries_since(object, *cur);
        }
        self.forget_temporaries_since(temporaries);
    }
    /// One branch per class of a union for an access that touches no local:
    /// the read and the copy-back of an `inout` property argument. `arms` is
    /// [`RefHolder::UnionField`]'s list. Every class but the last is one
    /// [`InstKind::ClassTest`], and the last is the fall-through, as in
    /// [`Self::lower_union_member`]. `each` emits into the block it is given,
    /// which it may leave on a later one,
    /// with the declaring class's label, and returns the arm's value when
    /// `ty` is `Some`. The values are joined in one phi, and `cur` is left
    /// on the joined block.
    pub(crate) fn branch_on_union_class(
        &mut self,
        object: ValueId,
        arms: &[(String, String)],
        ty: Option<Ty>,
        span: Span,
        cur: &mut BlockId,
        mut each: impl FnMut(&mut Self, &mut BlockId, &str) -> Option<ValueId>,
    ) -> Option<ValueId> {
        let done = self.new_block();
        let mut values = Vec::with_capacity(arms.len());
        for (index, (tested, declaring)) in arms.iter().enumerate() {
            let mut block = if index + 1 < arms.len() {
                let (is_class, _) = self.emit(
                    *cur,
                    Ty::Bool,
                    InstKind::ClassTest {
                        value: object,
                        class: TestedClass::Named(tested.clone()),
                    },
                );
                let this_class = self.new_block();
                let next = self.new_block();
                let this_edge = self.ids.next_edge(span);
                let next_edge = self.ids.next_edge(span);
                self.seal(
                    *cur,
                    Terminator::Branch {
                        cond: is_class,
                        then_block: this_class,
                        then_edge: this_edge,
                        else_block: next,
                        else_edge: next_edge,
                    },
                );
                *cur = next;
                this_class
            } else {
                *cur
            };
            if let Some(v) = each(self, &mut block, declaring) {
                values.push((block, v));
            }
            self.seal(block, Terminator::Jump(done));
        }
        *cur = done;
        ty.map(|ty| self.emit(done, ty, InstKind::Phi { incoming: values }).0)
    }
    /// Re-points `holder` at `written`, the value an [`InstKind::RefLoad`]
    /// just read back out of a by-reference argument's staged slot after the
    /// call returned.
    ///
    /// This is the copy-back half of [`Ty::Ref`]'s representation, and it
    /// **releases the holder's previous value** (when `ty` is
    /// [`Ty::is_refcounted`]) without retaining `written`: the slot owned one
    /// reference from the moment [`Self::lower_call_args`] staged it, and that
    /// reference transfers into the holder here. The staging retain and this
    /// release are the balanced pair — see [`Ty::Ref`]'s refcounting section,
    /// which owns the whole policy and the one path (a throwing callee) that
    /// does not reach this.
    ///
    /// Deliberately not [`Self::write_back_array`]: that one re-points a
    /// holder at a copy-on-write separation and owns *no* release at all,
    /// because [`InstKind::ArraySet`] consumed the very reference it replaces.
    /// Folding the two into one function would mean a flag deciding which
    /// ownership rule applies, which is the thing worth keeping apart.
    pub(crate) fn write_back_holder(
        &mut self,
        holder: &RefHolder,
        written: ValueId,
        ty: Ty,
        env: &mut Env,
        cur: &mut BlockId,
    ) {
        match holder {
            RefHolder::Local(name) => {
                // `f(inout $p)` where `$p` is this function's own `inout`
                // parameter: the holder is the caller's cell, so the value is
                // stored there and the binding stays the cell's address.
                // Stored first and released last, as `Self::lower_store` does.
                if let Some(&(slot, Ty::Ref)) = env.get(name.as_str()) {
                    let pointee = self.pointee_of(name);
                    let written = self.coerce(*cur, written, ty, pointee, env);
                    let old_v = pointee
                        .is_refcounted()
                        .then(|| self.emit(*cur, pointee, InstKind::RefLoad { slot }).0);
                    self.emit_ref_store(*cur, slot, written);
                    if let Some(old_v) = old_v {
                        self.emit_release(*cur, old_v);
                    }
                    return;
                }
                // The binding's representation wins, as in `Self::lower_store`:
                // a `?T` local a guard narrowed is passed at `T`, and the next
                // join reads it at the one type its declaration gave it.
                let (written, ty) = match env.get(name.as_str()) {
                    Some(&(_, held)) => (self.coerce(*cur, written, ty, held, env), held),
                    None => (written, ty),
                };
                if let Some(&(old_v, old_ty)) = env.get(name.as_str())
                    && old_ty.is_refcounted()
                {
                    self.emit_release(*cur, old_v);
                }
                // `f(inout $v)` where `$v` is a `foreach (… as inout $v)` binding: what
                // the callee wrote back reaches the entry too, the same way
                // an assignment to it does.
                self.write_through_element(*cur, env, name, written, ty);
                env.bind(name, (written, ty));
            }
            RefHolder::Field {
                object,
                class,
                field,
            } => {
                self.check_written_back_object(*cur, *object, class, written, ty, env);
                self.write_back_field(*cur, *object, class, field, written, ty);
            }
            RefHolder::UnionField {
                object,
                arms,
                field,
                span,
            } => {
                if let Some(tested) = arms
                    .iter()
                    .map(|(tested, _)| tested.clone())
                    .find(|tested| self.exprs.may_be_revocable_class(tested))
                {
                    self.check_written_back_object(*cur, *object, &tested, written, ty, env);
                }
                self.branch_on_union_class(
                    *object,
                    arms,
                    None,
                    *span,
                    cur,
                    |this, block, class| {
                        this.write_back_field(*block, *object, class, field, written, ty);
                        None
                    },
                );
            }
        }
    }
    /// [`Self::write_back_holder`]'s `rule:classes/revocable-objects` check of
    /// an `inout` property's object before the value is written back. The
    /// callee may have revoked the object, so the read's check is not enough.
    /// `written` is this frame's until the store, so a throw releases it.
    fn check_written_back_object(
        &mut self,
        cur: BlockId,
        object: ValueId,
        class: &str,
        written: ValueId,
        ty: Ty,
        env: &Env,
    ) {
        let mark = self.temporaries_mark();
        if ty.is_refcounted() {
            self.own_temporary(written);
        }
        self.emit_revoked_check(cur, object, Ty::Object, class, env);
        self.forget_temporaries_since(mark);
    }
    /// [`Self::write_back_holder`]'s store into one class's slot: `written` is
    /// stored, then the old value is released, so a `finally` the release runs
    /// reads the new value.
    fn write_back_field(
        &mut self,
        cur: BlockId,
        object: ValueId,
        class: &str,
        field: &str,
        written: ValueId,
        ty: Ty,
    ) {
        let old_v = ty.is_refcounted().then(|| {
            self.emit(
                cur,
                ty,
                InstKind::FieldGet {
                    object,
                    class: class.into(),
                    field: field.into(),
                },
            )
            .0
        });
        self.emit_field_set(cur, object, class.into(), field.into(), written);
        if let Some(old_v) = old_v {
            self.emit_release(cur, old_v);
        }
    }
    /// The table's record for the member access at `span`, or the one
    /// class's record [`Self::lower_union_member`] is lowering it through
    /// ([`Self::union_arm`]).
    pub(crate) fn member_record(&self, span: Span) -> Option<&'a ExprInfo> {
        match self.union_arm {
            Some((arm_span, record)) if arm_span == span => Some(record),
            _ => self.exprs.lookup(span),
        }
    }
    /// Releases every refcounted local still live in `env`, in a fixed
    /// (name-sorted) order for deterministic output — the function-exit half
    /// of the module docs' refcounting policy (see [`Self::bind_local`] for
    /// the declare/reassign half). `except`, when given, is the one local
    /// name whose value is transferring out as the function's own return
    /// value rather than being dropped here — `Self::lower_stmt`'s
    /// `StmtKind::Return` arm passes it exactly when the returned expression
    /// is itself a bare `$name` read, the only shape that can currently
    /// alias a still-live local; anything else (a fresh literal, or no
    /// return value at all) has no local to exclude, so every live local is
    /// released.
    ///
    /// A `static` method's parameter 0 needs no exclusion here: it is a
    /// [`Ty::ClassDesc`], which is not refcounted and never enters `env` at
    /// all (see [`lower_method`]).
    pub(crate) fn release_all_locals(&mut self, cur: BlockId, env: &Env, except: Option<&str>) {
        let mut order = RELEASE_ORDER.with_borrow_mut(std::mem::take);
        order.extend(
            env.iter()
                .filter(|(name, (_, ty))| ty.is_refcounted() && Some(&***name) != except)
                .map(|(name, &(v, _))| (Rc::clone(name), v)),
        );
        order.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        // One growth of the block's list for every release, not one per doubling.
        self.blocks[cur.index() as usize].insts.reserve(order.len());
        for (_, v) in order.drain(..) {
            self.emit_release(cur, v);
        }
        RELEASE_ORDER.with_borrow_mut(|kept| *kept = order);
    }
    /// Consumes the builder of a method, a hook or a script frame whose blocks
    /// are all sealed, and lowers the anonymous functions, callables and shapes
    /// its body produced beside it. `param_checks` is left empty: the caller
    /// fills it, since it holds the layouts the class arm reads.
    fn into_lowered(mut self, name: &str, params: Vec<Ty>, entry: BlockId) -> Lowered {
        let pending = std::mem::take(&mut self.anon_fns);
        // Beside the anonymous functions, and out the same channel: see `Lowering::callables`.
        let callables = std::mem::take(&mut self.callables);
        // Beside the anonymous functions, and out the same channel: see `Lowering::shapes`.
        let shapes = std::mem::take(&mut self.shapes);
        let debug_returns_secret = self.debug_returns_secret();
        let (src, exprs, checked_types, enums) =
            (self.src, self.exprs, self.checked_types, self.enums);
        let ret = self.ret_ty;
        let own_entry_loops = std::mem::take(&mut self.own_entry_loops);
        let form_candidates = std::mem::take(&mut self.form_candidates);
        let form_infos = std::mem::take(&mut self.form_infos);
        // Every caller names a function by its frame label, so the two share one string.
        let name = if *self.fn_label == *name {
            std::sync::Arc::clone(&self.fn_label)
        } else {
            std::sync::Arc::from(name)
        };
        let (blocks, stmt_spans, edge_spans, debug_slots, debug_catches) = self.finish();
        let (anon_fns, mut classes) =
            drain_anon_fns(pending, callables, src, exprs, checked_types, enums);
        classes.extend(shapes);
        Lowered {
            function: Function {
                name,
                params,
                ret,
                blocks,
                entry,
                stmt_spans,
                edge_spans,
                debug_slots,
                debug_returns_secret,
                debug_catches,
                own_entry_loops,
                form_candidates,
                form_infos,
                stub: None,
                param_checks: crate::ir::ParamChecks::default(),
            },
            anon_fns,
            classes,
        }
    }

    /// [`crate::ir::Function::debug_returns_secret`] for the function being
    /// lowered.
    pub(crate) fn debug_returns_secret(&self) -> bool {
        self.debug.as_ref().is_none_or(|debug| !debug.plain_return)
    }

    /// Consumes the builder, pairing up every block's id, instructions and
    /// terminator.
    ///
    /// # Panics
    ///
    /// Panics if any block was never sealed — see the module docs for why
    /// every block this lowering creates is expected to reach a terminator
    /// one way or another; hitting this would be a lowering bug, not a
    /// malformed input program.
    pub(crate) fn finish(self) -> Finished {
        let (stmt_spans, edge_spans) = self.ids.into_spans();
        let (debug_slots, debug_catches) = match self.debug {
            Some(debug) => (Some(debug.slots), debug.catches),
            None => (None, Vec::new()),
        };
        let mut building = self.blocks;
        // Every block's instructions go into one list, and each block keeps its
        // range of it. The lists are a freed function's where the pool has one.
        let (mut all, mut blocks) =
            pooled_function_lists(building.iter().map(|b| b.insts.len()).sum(), building.len());
        let list = std::sync::Arc::get_mut(&mut all).expect("a new list is shared with nothing");
        for Building {
            id,
            mut insts,
            term,
        } in building.drain(..)
        {
            let start = list.len();
            list.append(&mut insts);
            give_back_list(insts);
            blocks.push(BasicBlock {
                id,
                insts: crate::ir::InstList::pending(start, list.len()),
                term: term.unwrap_or_else(|| {
                    panic!(
                        "nvs-ir: bb{} was never sealed with a terminator",
                        id.index()
                    )
                }),
            });
        }
        for block in &mut blocks {
            block.insts.share(&all);
        }
        give_back_blocks(building);
        give_back_envs(self.env_pool);
        (blocks, stmt_spans, edge_spans, debug_slots, debug_catches)
    }

    /// Under the debug switch, records the classes the enclosing `try`
    /// blocks catch for `stmt`, when there are any.
    pub(crate) fn note_catches(&mut self, stmt: crate::ids::StmtId) {
        let Some(debug) = &mut self.debug else {
            return;
        };
        let classes: Vec<String> = self
            .try_stack
            .iter()
            .rev()
            .flat_map(|frame| frame.catches.iter().cloned())
            .collect();
        if !classes.is_empty() {
            debug.catches.push(crate::ir::DebugCatch {
                stmt: stmt.index(),
                classes,
            });
        }
    }

    /// Under the debug switch, the classes `types` name, for a [`TryFrame`].
    /// Empty without the switch.
    pub(crate) fn catch_labels<'t>(
        &self,
        types: impl IntoIterator<Item = &'t Type>,
    ) -> Vec<String> {
        if self.debug.is_none() {
            return Vec::new();
        }
        types
            .into_iter()
            .map(|ty| self.caught_class_label(ty))
            .collect()
    }

    /// Under the debug switch, adds `classes` to the statement being lowered:
    /// what a `catch` expression catches has no statement of its own.
    pub(crate) fn note_expr_catches(&mut self, classes: &[String]) {
        let Some(stmt) = self.ids.last_stmt() else {
            return;
        };
        let Some(debug) = &mut self.debug else {
            return;
        };
        match debug.catches.last_mut() {
            Some(last) if last.stmt == stmt.index() => {
                last.classes.splice(0..0, classes.iter().cloned());
            }
            _ => debug.catches.push(crate::ir::DebugCatch {
                stmt: stmt.index(),
                classes: classes.to_vec(),
            }),
        }
    }
}

/// Reads a numeric-literal span's text with `_` digit separators stripped. A literal with no
/// separator is the source's own text, so it copies nothing.
fn clean_digits(src: &SourceFile, span: nvs_diagnostics::Span) -> Cow<'_, str> {
    let text = span_text(src, span);
    if text.contains('_') {
        Cow::Owned(text.chars().filter(|&c| c != '_').collect())
    } else {
        Cow::Borrowed(text)
    }
}

/// A fractional literal's text as `rule:types/decimal`'s `(mantissa, scale)` —
/// [`nvs_types::defaults::decimal_literal_parts`], the one reading a folded
/// `decimal` constant also takes, so a placed literal and a constant written
/// with the same digits are the same value. A literal it refuses has already
/// been diagnosed by the checker, so the caller panics rather than folding a
/// wrong value.
pub(crate) fn decimal_literal_parts(text: &str) -> Option<(u128, u8)> {
    nvs_types::defaults::decimal_literal_parts(text)
}

/// Cooks a plain, non-interpolated string literal's span — `nvs_syntax::ast::ExprKind::Str`'s
/// own doc comment: a single-quoted string, or a double-quoted/heredoc/nowdoc string with no
/// interpolation in it — into its runtime bytes.
///
/// All three spellings live in [`nvs_types::string_lit::cook_string_literal`], which owns the
/// escape grammar and the flexible-heredoc strip; this wrapper exists only so the call sites
/// below keep reading as one local name. Sharing rather than duplicating is the same call
/// `crate::string_lit`'s own module docs already record for the double-quoted half: the checker
/// has to diagnose exactly the cooking that happens here, so one routine has to perform both —
/// unlike [`int_literal_digits`], where the crate boundary runs the other way.
pub(crate) fn cook_str_literal(src: &SourceFile, span: nvs_diagnostics::Span) -> String {
    nvs_types::string_lit::cook_string_literal(src, span)
}

/// Splits a cooked integer-literal span into the radix its prefix names and
/// the digit run to parse against it — `nvs_syntax::Lexer::lex_number` emits
/// one `IntLiteral` token for all four forms (`0x…`/`0o…`/`0b…`, or a plain
/// decimal run; a legacy leading-zero octal spelling like PHP's `0755` is
/// deliberately *not* one of them, so `0755` lexes as decimal 755 with no
/// prefix to strip), and this is the one place that distinction has to be
/// undone before `str::from_str_radix` can parse the value.
/// `nvs_types::expr::literals::infer_int_literal` range-checks the same digits (mirroring this
/// function to do so, since this crate has no reverse dependency on that one) and reports `rule:types/arithmetic`'s diagnostic before lowering ever runs — see its doc comment — so [`Lowering::lower_int_literal`] can
/// treat an out-of-range literal as unreachable input, the same "trusts `nvs_types::check_program`
/// already ran" contract every other panic in this crate relies on.
pub(crate) fn int_literal_digits(
    src: &SourceFile,
    span: nvs_diagnostics::Span,
) -> (u32, Cow<'_, str>) {
    let digits = clean_digits(src, span);
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if digits.starts_with(prefix) {
            let rest = match digits {
                Cow::Borrowed(text) => Cow::Borrowed(&text[prefix.len()..]),
                Cow::Owned(mut text) => {
                    text.drain(..prefix.len());
                    Cow::Owned(text)
                }
            };
            return (radix, rest);
        }
    }
    (10, digits)
}

/// One `foreach` binding's declared representation.
///
/// # Panics
///
/// A written type lowers as any annotation does. A `var` binding's type is the
/// one the checker gave it and recorded under the keyword's span, erased the
/// way [`lower_decl_type`] erases a written annotation's recorded type, so the
/// two spellings of one loop lower alike.
///
/// # Panics
///
/// Panics naming `which` binding it was for a header that writes neither a
/// type nor `var` (`nvs_syntax`'s parser already reported the omission, see
/// [`ForeachBindingTy::Omitted`]), or for a `var` binding the checker recorded
/// no type for. Lowering never runs on such a file.
fn binding_ty(
    binding: &ForeachBinding,
    which: &str,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> Ty {
    match &binding.ty {
        ForeachBindingTy::Written(ty) => lower_decl_type(ty, exprs, checked_types),
        ForeachBindingTy::Var(var) => {
            let id = exprs.declared_ty(*var).unwrap_or_else(|| {
                panic!(
                    "nvs-ir: a `foreach` {which} binding written `var` has no recorded type — \
                     this program did not pass nvs_types::check_program with the same table"
                )
            });
            erase_checked_ty(id, checked_types)
        }
        ForeachBindingTy::Omitted => panic!(
            "nvs-ir: a `foreach` {which} binding reached lowering with no declared type — \
             nvs_syntax already reports that omission, so this file should never have been \
             lowered"
        ),
    }
}

/// Lowers a *declared* type straight off the AST — every scalar atom, plus
/// `TypeAtom::Name(_)` (a plain class/interface/enum name) as
/// [`Ty::Object`], `TypeAtom::Array(_)` (bare `array` or `array<T>`) as
/// [`Ty::Array`], and `TypeAtom::Mixed` as [`Ty::Tagged`]. A plain name needs
/// no resolution to lower this way: `rule:types/declaration` already requires it to be
/// spelled out in full, and this crate erases class identity entirely (see
/// [`Ty::Object`]'s own doc comment), so "is this atom a class name at all"
/// is the only question that matters here — which class doesn't need
/// answering until a call/`new` on it does, via [`erase_checked_ty`] instead.
/// `array<T>`'s own type argument is discarded the same way — [`Ty::Array`]'s
/// own doc comment explains why no lowering decision needs it at this level.
///
/// `self`/`static`/`parent` lower to [`Ty::Object`] alongside a plain name,
/// and need no enclosing-class context to do it: each resolves to *some*
/// class, and this crate erases which one. That erasure is exactly why the
/// three cannot be left here — the class a `static` return type names is
/// decided at the call site, not the declaration, and nothing about that
/// question is a *representation* question. `new static()`'s and
/// `static::m()`'s actual class travels as a value instead
/// ([`Ty::ClassDesc`]), which is what [`Lowering::lsb`] produces. `rule:types/class-reference`'s
/// `class<T>` is the one annotation that names that representation directly,
/// and it answers the *representation* question without answering the identity
/// one either — see [`Ty::ClassDesc`].
///
/// # Panics
///
/// Every atom `rule:types/grammar` has is answered by name, so neither panic
/// here is a shape this crate refuses. `TypeAtom::Member(..)` and its
/// three-part form `TypeAtom::MemberCase(..)` are the atoms the AST cannot
/// answer alone, and are guaranteed by
/// [`ExprTypeTable::declared_ty`](nvs_types::expr_table::ExprTypeTable::declared_ty),
/// whose entry the shortcut above takes first; the trailing arm exists because
/// `nvs_syntax::ast::TypeKind` and `TypeAtom` are `#[non_exhaustive]`, and a
/// spelling landing in it is a bug in the change that added it.
pub(crate) fn lower_decl_type(
    ty: &Type,
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
) -> Ty {
    // The checker already resolved this exact annotation and recorded the
    // answer (`ExprTypeTable::declared_ty`) — take it whenever it exists, so a
    // name-shaped atom whose meaning depends on resolution comes out right.
    // `rule:enums/closed-integer-type`'s enum is the case that forces this: `Rank $r` is an integer
    // binding and `Dog $d` is an object one, and nothing in the AST tells the
    // two apart. The match below stays as the answer for an annotation the
    // checker never visited, where every atom is its own answer anyway.
    if let Some(id) = exprs.declared_ty(ty.span) {
        return erase_checked_ty(id, checked_types);
    }
    match &ty.kind {
        TypeKind::Atom(TypeAtom::SelfTy | TypeAtom::StaticTy | TypeAtom::Parent) => Ty::Object,
        TypeKind::Atom(TypeAtom::Bool) => Ty::Bool,
        TypeKind::Atom(TypeAtom::Int) => Ty::Int,
        TypeKind::Atom(TypeAtom::Uint) => Ty::Uint,
        TypeKind::Atom(TypeAtom::Float) => Ty::Float,
        TypeKind::Atom(TypeAtom::Decimal) => Ty::Decimal,
        TypeKind::Atom(TypeAtom::Void) => Ty::Void,
        TypeKind::Atom(TypeAtom::String) => Ty::Str,
        TypeKind::Atom(TypeAtom::Bytes) => Ty::Bytes,
        // `rule:types/single-value-types` again, for the one annotation shape that can be
        // answered without resolution. `TypeAtom::Member(..)` cannot: whether
        // it erases to a string, an int or an enum tag is exactly the question
        // the checker answered, so it takes the `declared_ty` shortcut above
        // or it is a bug.
        TypeKind::Atom(TypeAtom::SingleValueString(_)) => Ty::Str,
        TypeKind::Atom(TypeAtom::SingleValueInt(_)) => Ty::Int,
        // `rule:types/grammar`'s two `bool` singletons, which `nvs_types::ty::Ty::True`
        // records are that same rule read on `bool`'s two values — so they
        // erase to `bool`'s representation exactly as the two atoms above
        // erase to theirs.
        TypeKind::Atom(TypeAtom::True | TypeAtom::False) => Ty::Bool,
        // `object` — `rule:types/grammar`'s opaque top of every class type, which is
        // the same pointer a named class is. See `erase_checked_ty`, which is
        // the arm this annotation actually takes whenever the checker visited
        // it.
        TypeKind::Atom(TypeAtom::Name(..) | TypeAtom::Object) => Ty::Object,
        // `rule:types/class-reference`'s class reference. Its argument is erased exactly the
        // way a class name is erased one arm above — see [`Ty::ClassDesc`] for
        // why nothing below this boundary asks `class<T>` what `T` was.
        TypeKind::Atom(TypeAtom::ClassRef(_)) => Ty::ClassDesc,
        // `rule:types/property-key`'s property key, whose values are names — see
        // [`erase_checked_ty`]'s own arm, which is the one this annotation
        // takes whenever the checker visited it, for what the argument costs
        // and where the set it erases went.
        TypeKind::Atom(
            TypeAtom::PropertyKey(_) | TypeAtom::PropertyPath(_) | TypeAtom::StringHoles { .. },
        ) => Ty::Str,
        // `rule:types/callable-is-the-only-function-type`'s one function type. Its *representation* is an object
        // — see the `ExprKind::Fn` arm of `Lowering::lower_expr`, which
        // synthesizes one class per literal to hold the captured environment
        // — so it erases here exactly the way a class name does.
        TypeKind::Atom(TypeAtom::Callable) => Ty::Object,
        // `rule:types/callable-signature`'s written signature erases to the
        // same object for the same reason: what a signature buys is a proof
        // the checker holds, and no part of it has a representation below this
        // boundary.
        TypeKind::Atom(TypeAtom::CallableSig { .. }) => Ty::Object,
        TypeKind::Atom(TypeAtom::Array(..)) => Ty::Array,
        // `mixed` — `rule:types/grammar`. See `Ty::Tagged`'s own doc comment for
        // exactly how much this representation does and doesn't do yet: a
        // local/parameter/return/call-argument round-trips, nothing else.
        TypeKind::Atom(TypeAtom::Mixed | TypeAtom::SecretMixed) => Ty::Tagged,
        TypeKind::Paren(inner) => lower_decl_type(inner, exprs, checked_types),
        // `rule:security/tainted-qualifier` and `rule:security/secret-qualifier`:
        // a qualifier is a bit on the *checker's* type and adds no runtime
        // representation at all, so each qualified spelling erases to the base
        // it shares a tag and an allocation with — the same answer
        // [`erase_checked_ty`]'s own arm gives the checked type, and that arm
        // owns what the erasure costs and where the one decision that needs a
        // qualifier back is recorded instead.
        TypeKind::Atom(
            TypeAtom::TaintedString | TypeAtom::SecretString | TypeAtom::SecretTaintedString,
        ) => Ty::Str,
        TypeKind::Atom(
            TypeAtom::TaintedBytes | TypeAtom::SecretBytes | TypeAtom::SecretTaintedBytes,
        ) => Ty::Bytes,
        // `rule:types/anonymous-object`'s shape is an ordinary refcounted
        // instance with no methods and no name, so its representation is the
        // object pointer a class already is — see [`erase_checked_ty`]'s arm
        // for what the erasure drops and why no site below this boundary wants
        // the field list.
        TypeKind::Atom(TypeAtom::Shape(_)) => Ty::Object,
        // `null` alone is one value with one representation.
        TypeKind::Atom(TypeAtom::Null) => Ty::Null,
        // `never` is return-only (`rule:types/grammar`) and a frame that cannot
        // come back hands its caller nothing, which is the representation
        // `void` already is. [`erase_checked_ty`]'s own `Never` arm carries why
        // the difference between the two is control flow and is not encoded in
        // a representation.
        TypeKind::Atom(TypeAtom::Never) => Ty::Void,
        // `iterable` is PHP's `array|Traversable` (`rule:iteration/two-interfaces`):
        // two runtime shapes, so the tagged representation every other
        // multi-shape position uses. Deliberately not `Ty::Object`, for the
        // reason [`erase_checked_ty`]'s arm gives — an `array<T>` is not an
        // object pointer.
        TypeKind::Atom(TypeAtom::Iterable) => Ty::Tagged,
        // All three admit more than one runtime shape, so all three are tagged
        // — see `Ty::Tagged`. Reached only for an annotation the checker never
        // visited; everything it did visit takes the `declared_ty` shortcut
        // above and goes through `erase_checked_ty`, which is the *narrower*
        // answer since `rule:types/single-value-types`'s fold lives there: it folds `"a"|"b"`
        // back to the one representation its members share, which needs the
        // resolved members and so cannot be answered from the AST alone. An
        // intersection folds the same way there and is tagged here for a
        // second reason as well: `nvs_types::expr::assign` has no arm making
        // anything assignable to one, so the answer is wrong for no value.
        TypeKind::Nullable(_) | TypeKind::Union(_) | TypeKind::Intersection(_) => Ty::Tagged,
        // `rule:enums/closed-integer-type`'s `Suit::Hearts` written as a type,
        // and the one atom this match cannot answer: whether it erases to an
        // `int`, a `string` or an enum's tag is the resolution the checker
        // performed, and the AST carries the name alone. Every annotation the
        // checker visited is answered by the `declared_ty` shortcut above, so
        // arriving here means the table lost an entry it records — a bug in
        // whatever built it rather than a representation this crate is
        // missing.
        TypeKind::Atom(TypeAtom::Member(..) | TypeAtom::MemberCase(..)) => panic!(
            "nvs-ir: a member-constant type annotation reached lowering with no \
             `ExprTypeTable::declared_ty` entry, which the checker records for every annotation \
             it visits — this is a bug"
        ),
        // `nvs_syntax::ast::TypeKind` and `TypeAtom` are both `#[non_exhaustive]`,
        // so this arm is where a spelling added to the grammar lands rather
        // than a row missing above: every atom `rule:types/grammar` has is
        // answered by name, and `lower_decl_type_answers_every_type_atom_the_grammar_has`
        // counts them. A new one arriving here is a bug in the change that
        // added it.
        other => {
            panic!("nvs-ir: the type grammar grew {other:?} without an answer — this is a bug")
        }
    }
}

/// The per-slot constants recorded for the `Ty::CoreShape` parameter at
/// `index` — what a slot the written literal does not fill passes.
/// `nvs_types::core_lib` synthesizes exactly one entry per such parameter, so
/// a bag or a shape parameter always has one.
///
/// Two variants carry it and the split is the parameter's own optionality,
/// which that function's docs own: an omittable bag records its fills as the
/// parameter's own default (`ConstArg::Options`, `rule:core-api/shape-rules` R2), and a shape
/// parameter a call must write records them without becoming optional
/// (`ConstArg::RequiredShape`, `rule:core-api/shape-flattens-at-the-abi`). Both flatten identically here —
/// the whole point of the merged list is that a call site reads one order.
///
/// # Panics
///
/// Panics if that parameter's recorded default is absent or is neither
/// variant, which would mean the signature table and the parameter type
/// disagree about what the parameter is.
fn shape_fills(
    defaults: &[Option<nvs_types::ConstArg>],
    index: usize,
) -> &[(String, nvs_types::ConstArg)] {
    match defaults.get(index) {
        Some(Some(
            nvs_types::ConstArg::Options(fills) | nvs_types::ConstArg::RequiredShape(fills),
        )) => fills,
        other => panic!(
            "nvs-ir: parameter {index} is a shape but its recorded default is {other:?} — \
             nvs_types::core_lib is trusted to record one fill list per bag and per shape"
        ),
    }
}

/// The label the class synthesized for an `rule:types/anonymous-object` anonymous object carries
/// — `$shape{x,y}` for `{ x: 1, y: 2 }`, from the field names **already
/// sorted**.
///
/// A label, not a name: it identifies the class in [`crate::ir::Program`]'s
/// table and nowhere else, and it is never a symbol, since a shape class has
/// no methods to emit one for. `$` cannot start an Novis identifier, so no
/// declaration can collide with it — the same guarantee the `Owner$fn0` a
/// callable's environment class carries relies on.
///
/// Keyed on the sorted field names alone, so two literals with the same
/// fields share one class whatever their field *types* are: a class carries
/// slot names, not slot types, and both sides count slots the same way.
///
/// So a wire contract, which is per-field types and nothing else, is not this
/// class's to carry — the crate's module docs own where it rides instead, and
/// why widening this label to name the types was refused.
///
/// The string itself is [`nvs_types::derive::shape_class_label`]: a call site
/// writing a shape as its type argument names this same class one crate
/// earlier, when the checker records what that site wrote, so the two spellings
/// of one label are one function.
pub(crate) fn shape_class_label(sorted_fields: &[String]) -> String {
    nvs_types::derive::shape_class_label(sorted_fields)
}

/// The key one inline shape's wire contract is filed and named by — the
/// counterpart of [`shape_class_label`] for the half a class label cannot
/// carry, and what [`crate::ir::InstKind::ShapeCodecConst`] holds.
///
/// It renders **every column that makes two contracts different**, so two call
/// sites writing the same fields at the same wire types share one
/// `nvs_runtime::ShapeCodec` and two writing `{ n: int }` and `{ n: string }` — one
/// class, by that label's own rule — get one table each. Nothing outside this
/// compile reads the spelling: `nvs-codegen` mangles it into a relocation
/// symbol, and both ends of that relocation derive the name from a key built
/// here, so what it looks like is this function's business alone.
pub(crate) fn shape_codec_key(fields: &[nvs_types::CodecField]) -> String {
    let mut out = String::from("$codec{");
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&field.key);
        // `rule:types/shape-type`'s own marker for the field that may be
        // absent, which is `rule:core-api/required-optional-and-nullable`'s
        // first column and independent of the second one below.
        if !field.required {
            out.push('?');
        }
        out.push(':');
        out.push_str(&format!("{:?}", field.ty));
        if let Some(element) = &field.element {
            // Every level of it: `array<Tag>` and `array<array<Tag>>` are two
            // contracts and decode differently, so a key that rendered only
            // the outermost element would file them under one table.
            push_element_key(element, &mut out);
        }
        if let Some(class) = &field.class {
            out.push('@');
            out.push_str(class);
        }
        // Two enums erase to one `CodecTy::Enum` and are told apart by the
        // roster alone, so a key that dropped it would decode one enum's
        // document against another's accepted values.
        if let Some(cases) = &field.cases {
            out.push_str(&format!("({cases:?})"));
        }
        if field.nullable {
            out.push_str("|null");
        }
    }
    out.push('}');
    out
}

/// One list field's element chain, appended to the key [`shape_codec_key`] is
/// building — `<Str>`, `<List<Str>>`, one pair of angle brackets per level.
fn push_element_key(element: &nvs_types::CodecElement, out: &mut String) {
    out.push('<');
    out.push_str(&format!("{:?}", element.ty));
    if let Some(inner) = &element.element {
        push_element_key(inner, out);
    }
    out.push('>');
}

/// One inline shape's [`nvs_types::derive::DerivedCodec`], as the field list
/// `nvs_runtime::ShapeCodec` holds.
///
/// [`codec_fields`]'s counterpart, and shorter than it for one reason: a class's
/// field list is joined against `nvs_types::layout`'s slot order, and a shape
/// has no layout to join against — the class synthesized for it lays its slots
/// out in the sorted field-name order this list is already in, so a field's
/// index **is** its slot and its constructor parameter alike.
fn shape_codec_fields(codec: &nvs_types::derive::DerivedCodec) -> Vec<nvs_types::CodecField> {
    codec
        .fields
        .iter()
        .enumerate()
        .map(|(slot, field)| nvs_types::CodecField {
            key: field.key.clone(),
            slot,
            param: Some(slot),
            ty: field.ty,
            element: field.element.clone(),
            // The label and the roster ride down untouched, for
            // [`codec_fields`]'s reasons: `nvs-codegen` is the first place a
            // descriptor exists, and a case list is already the values
            // themselves.
            class: field.class.clone(),
            cases: field.cases.clone(),
            allowed: field.allowed.clone(),
            shape: nested_shape_key(field),
            nullable: field.nullable,
            required: field.required,
            // A shape declares no constructor, so there is no default to carry
            // — `nvs_runtime::CodecField::default`.
            default: None,
        })
        .collect()
}

/// The [`nvs_types::CodecField::shape`] a derived field carries: the key of the
/// table holding an inline shape field's own per-field wire types, and `None`
/// for every other wire type.
///
/// The class half of the same erasure needs nothing here — `nvs_types::derive`
/// already named it, and it rides down as the field's `class` label like a
/// nested class's does.
fn nested_shape_key(field: &nvs_types::derive::DerivedField) -> Option<String> {
    let nested = field.shape.as_deref()?;
    Some(shape_codec_key(&shape_codec_fields(nested)))
}

/// Every inline shape reached through a field of `codec`, and through one of
/// theirs: the contract each decodes against, and the class each decodes into.
///
/// A shape written as a **type argument** is registered where its call site
/// lowers ([`Lowering::written_type_constants`]). One reached as a *field* has
/// no site to lower at — a class may declare `{ n: int }` in a program that never
/// writes a literal of it — so both halves are collected here instead, which is
/// what leaves `nvs-codegen` two resolvable pointers rather than one label and a
/// null.
fn nested_shapes(
    codec: &nvs_types::derive::DerivedCodec,
    codecs: &mut Vec<crate::ir::ShapeCodec>,
    classes: &mut Vec<crate::ir::Class>,
) {
    for field in &codec.fields {
        let Some(nested) = field.shape.as_deref() else {
            continue;
        };
        let fields = shape_codec_fields(nested);
        let names: Vec<String> = nested
            .fields
            .iter()
            .map(|nested_field| nested_field.property.clone())
            .collect();
        classes.push(tagged_shape_class(names));
        codecs.push(crate::ir::ShapeCodec {
            key: shape_codec_key(&fields),
            fields,
        });
        // A shape's own field may be a shape, and the contract it decodes
        // against is one more table to publish.
        nested_shapes(nested, codecs, classes);
    }
}

/// The class of an inline shape whose slots something other than a lowered write fills: a
/// native decoder, or `nvs test`'s generated inputs. Its label is [`shape_class_label`] over
/// `sorted_names`.
///
/// `Ty::Tagged` on every slot, on [`Lowering::record_shape_class`]'s terms: there is no tag
/// to promise, and a literal of the same field names merges onto that same answer.
fn tagged_shape_class(sorted_names: Vec<String>) -> crate::ir::Class {
    let field_count = sorted_names.len();
    crate::ir::Class {
        label: shape_class_label(&sorted_names),
        fields: sorted_names,
        field_reprs: vec![Ty::Tagged; field_count],
        secret_fields: vec![false; field_count],
        secret_returns: Vec::new(),
        secret_params: Vec::new(),
        public_fields: vec![true; field_count],
        protected_fields: vec![false; field_count],
        readonly_fields: Vec::new(),
        lateinit_fields: Vec::new(),
        field_types: Vec::new(),
        field_classes: Vec::new(),
        field_checks: Vec::new(),
        constants: Vec::new(),
        attributes: Vec::new(),
        conforms: Vec::new(),
        methods: Vec::new(),
        hooks: Vec::new(),
        codec: Vec::new(),
        db_codec: Vec::new(),
        ctor_arity: 0,
        defaults: Vec::new(),
        is_callable: false,
        no_instances: false,
        parent: None,
    }
}

/// The class of every anonymous object a folded class constant or attribute
/// payload holds, at any depth, so `Core\Reflect` builds one with no literal of
/// those field names anywhere in the program (`rule:core-classes/reflect`).
///
/// `Ty::Tagged` on every slot, as [`tagged_shape_class`] gives it: what fills
/// the slots is the runtime, not a lowered write. A literal of the same field
/// names merges onto it in the dedup that follows.
///
/// **Cost:** one walk over every class's folded constants and payloads per
/// compile, and one class per distinct field set, as a literal's.
fn reflected_shapes(classes: &mut Vec<crate::ir::Class>) {
    fn walk(value: &nvs_types::ConstArg, found: &mut Vec<crate::ir::Class>) {
        use nvs_types::ConstArg;
        match value {
            ConstArg::Shape(fields) => {
                let mut names: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
                names.sort_unstable();
                found.push(tagged_shape_class(names));
                for (_, field) in fields {
                    walk(field, found);
                }
            }
            ConstArg::Array(entries) => {
                for (_, entry) in entries {
                    walk(entry, found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for class in classes.iter() {
        let constants = class.constants.iter().filter_map(|c| c.value.as_ref());
        let payloads = class
            .attributes
            .iter()
            .flat_map(|attribute| attribute.fields.iter().filter_map(|(_, v)| v.as_ref()));
        for value in constants.chain(payloads) {
            walk(value, &mut found);
        }
    }
    classes.extend(found);
}

/// The class of every inline shape a `#[Property]` method's generated inputs build
/// (`rule:testing/property-testing`): each shape reached from a property's parameters and from
/// the constructor arguments of each class they create. The runner builds those values with no
/// literal of their own, and a program may write none, so nothing else registers the class.
///
/// **Memory:** one class per distinct field-name set, per compile, and only in a program that
/// declares a property.
fn property_shapes(exprs: &nvs_types::ExprTypeTable, classes: &mut Vec<crate::ir::Class>) {
    fn walk(generator: &nvs_types::property::Gen, classes: &mut Vec<crate::ir::Class>) {
        use nvs_types::property::Gen;
        match generator {
            Gen::Shape(fields) => {
                let mut names: Vec<String> =
                    fields.iter().map(|field| field.name.clone()).collect();
                names.sort_unstable();
                classes.push(tagged_shape_class(names));
                for field in fields {
                    walk(&field.generator, classes);
                }
            }
            Gen::List { element, .. } | Gen::Nullable(element) => walk(element, classes),
            Gen::OneOf(arms) => {
                for arm in arms {
                    walk(arm, classes);
                }
            }
            _ => {}
        }
    }
    for label in exprs.test_classes() {
        for case in exprs.properties(label).unwrap_or_default() {
            let rows = case.classes.iter().flat_map(|class| &class.args);
            for generator in case.params.iter().chain(rows) {
                walk(generator, classes);
            }
        }
    }
}

/// The class label a member on `nvs_stdlib::registry::WRITTEN_CLASS_MEMBERS` is
/// handed as its first argument, from what the checker recorded at the call
/// site — the one place all three call paths read it, so they cannot disagree
/// about what a missing one means.
///
/// A written **shape** answers the class synthesized for it, which is the same
/// descriptor a `{ n: 1 }` literal of those field names builds; what that label
/// cannot carry is the field *types*, and
/// [`Lowering::written_type_constants`] is where the contract holding them is
/// emitted beside it.
///
/// # Panics
///
/// Panics naming the member when the checker recorded neither a written class
/// nor a written shape, which is one run's two halves disagreeing rather than
/// anything a program wrote.
pub(crate) fn written_class_label(call: &nvs_types::expr_table::ResolvedCall) -> String {
    if let Some(shape) = &call.written().written_shape {
        return shape.label.clone();
    }
    call.written()
        .written_class
        .as_ref()
        .unwrap_or_else(|| {
            panic!(
                "nvs-ir: `{}::{}` needs the class written at its call site, and nvs_types \
                 recorded none — did this program pass nvs_types::check_program with the \
                 same table?",
                call.class, call.method
            )
        })
        .to_string()
}

/// Translates an already-*checked* type — a [`TypeId`] recorded in an
/// [`ExprInfo::Call`]/[`ExprInfo::New`]/[`ExprInfo::Property`] entry, naming a
/// call's resolved parameter/return type or a property's declared field type
/// — into this crate's own [`Ty`]. Distinct from [`lower_decl_type`], which
/// reads a type straight off the AST instead: this one exists because a
/// resolved call's parameter/return types (and a property's field type) come
/// from `nvs_types`' own interner, not from a `Type` AST node this crate can
/// lower directly (there may be no local `Type` node at all, e.g. an
/// inherited method's parameter declared on a different class's source).
/// `Class` erases to [`Ty::Object`], same as [`lower_decl_type`]'s `Name`
/// case — see that variant's own doc comment for why identity doesn't need to
/// survive this translation. `Enum` does *not* join it: `rule:enums/closed-integer-type` makes an enum
/// a closed integer type, so it lowers to [`Ty::Enum`] carrying the backing
/// type `nvs_types::ty::Ty::Enum` already knows (see that variant for why the
/// backing rides in the checker's type rather than in a side table). `String`
/// erases to [`Ty::Str`] and `Bytes` to [`Ty::Bytes`] — the same
/// representations [`lower_decl_type`] already gives a local/parameter/return
/// type spelled directly in source — see [`crate::lower`]'s module docs for
/// the retain policy this needs at a call-argument/return/property-field
/// boundary, which [`Lowering::bind_local`], [`Lowering::lower_call_args`] and
/// `StmtKind::Return`'s own arm all apply via [`is_aliasing_read`].
///
/// Every row of the checker's type answers here, so nothing this function is
/// asked has to be asked as a question: a union folds by erasing each member
/// (`rule:types/single-value-types`'s "zero additional runtime representation"),
/// and a member that once had no row is what made that fold an [`Option`].
///
/// # Panics
///
/// Neither panic is a shape this crate refuses. [`CheckedTy::CoreShape`] is a
/// `Core` options bag, which is not one value at all — the arm names what
/// flattens it before any type is erased — and the trailing arm exists because
/// `nvs_types::ty::Ty` is `#[non_exhaustive]`, so a row added upstream lands
/// there rather than going unnoticed.
///
/// Everything else erases. `object` is [`Ty::Object`] with
/// [`CheckedTy::Class`], [`CheckedTy::Callable`] and [`CheckedTy::Shape`];
/// [`CheckedTy::Never`] is [`Ty::Void`], the representation of "the caller
/// receives nothing", and that arm owns why the call site keeps its ordinary
/// fall-through; `mixed` is [`Ty::Tagged`] — see that variant's own doc
/// comment for exactly how much this boundary does and doesn't do with one
/// yet. A **union** is [`Ty::Tagged`] unless every member erases to one and the
/// same representation, in which case it is that one.
pub(crate) fn erase_checked_ty(id: TypeId, checked_types: &TypeInterner) -> Ty {
    match checked_types.get(id) {
        CheckedTy::Bool => Ty::Bool,
        CheckedTy::Int => Ty::Int,
        CheckedTy::Uint => Ty::Uint,
        CheckedTy::Float => Ty::Float,
        CheckedTy::Decimal => Ty::Decimal,
        CheckedTy::Void => Ty::Void,
        CheckedTy::String => Ty::Str,
        CheckedTy::Bytes => Ty::Bytes,
        // `rule:security/tainted-qualifier` and `rule:security/secret-qualifier`: `tainted` and `secret` are two
        // independent bits on the *checker's* type and add **zero** runtime
        // representation, exactly as `rule:types/single-value-types`'s single-value types do above. So
        // every qualified atom erases to the base it shares a tag and an
        // allocation with, and everything below this boundary sees a plain
        // `string` or `bytes`.
        //
        // What that costs is one thing, and it is paid for: a lowering
        // decision that genuinely depends on a qualifier cannot read it back
        // here. `rule:security/secret-comparison-is-constant-time`'s constant-time `==` is the only such decision,
        // and the checker records it at the comparison instead
        // (`nvs_types::ExprTypeTable::compares_secret`).
        CheckedTy::TaintedString | CheckedTy::SecretString | CheckedTy::SecretTaintedString => {
            Ty::Str
        }
        CheckedTy::TaintedBytes | CheckedTy::SecretBytes | CheckedTy::SecretTaintedBytes => {
            Ty::Bytes
        }
        // A shape joins them: `rule:types/anonymous-object` makes a shape value an ordinary
        // refcounted instance with no methods and no name of its own, so its
        // representation is the object pointer a class already has. What the
        // erasure drops is the field list, and nothing below this boundary
        // wants it — a field read carries its own slot index, resolved where
        // the type still existed (`InstKind::SlotGet`).
        //
        // Plain `object` is the same representation with the field list never
        // present in the first place — `rule:types/grammar`'s opaque top of every
        // class type. A member access through one is `rule:types/erased-member-access`'s fully
        // erased half: the checker records the field's *name* and nothing
        // else, and `InstKind::SlotGet`/`SlotSet` find it on the concrete
        // descriptor or throw.
        //
        // A `callable` carrying a written signature erases here too, and to the
        // same pointer: `rule:types/callable-signature` moves the *check* to
        // where the call is written, so what is left below this boundary is the
        // callable object the bare type already lowered to, with nothing about
        // its parameters left to represent.
        // `Core\Task::all`'s own parameter joins them, and for the same
        // reason: `rule:concurrency/all-answers-a-typed-shape` accepts a shape
        // and nothing else, so the value below this boundary is that shape's
        // object pointer. It is the one checker type here that survives
        // substitution — it is what the argument is *checked against* — so it
        // reaches this boundary rather than being rewritten before it.
        CheckedTy::Class(..)
        | CheckedTy::Callable
        | CheckedTy::CallableSig { .. }
        | CheckedTy::Shape(_)
        | CheckedTy::ShapeOfCallables(_)
        | CheckedTy::Object => Ty::Object,
        // `rule:types/class-reference`: a class reference's value is the run-time descriptor
        // `new static` already carries, so it erases to that representation and
        // its argument goes the way `Class`'s identity goes one arm above.
        CheckedTy::ClassRef(_) => Ty::ClassDesc,
        // `rule:types/property-key`: **a key is a name**, so its values are exactly the
        // `string`s `T`'s public properties are declared under and the
        // representation is the one a `string` already has — no descriptor
        // field, no tag of its own, and `rule:types/property-key`'s `property<T>` → `string` row
        // free by construction.
        //
        // The argument is dropped here the way `class<T>`'s is one arm above,
        // and it costs the same thing in the same place: the *set* a key may
        // hold does not survive, so the rule's checked rows cannot re-derive it
        // below this boundary. They do not have to — the checker records the
        // resolved roster at the conversion
        // (`nvs_types::expr_table::ExprInfo::PropertyKey`) and
        // `Lowering::property_key_set` reads it back, which is the same
        // "record it where the type still existed" the erased member access one
        // arm above already relies on.
        CheckedTy::PropertyKey(_) => Ty::Str,
        // `rule:types/property-path`'s path is its dotted text, for the key's
        // reason above; `ExprInfo::PropertyPath` carries what the walk reads.
        CheckedTy::PropertyPath(_) => Ty::Str,
        // `rule:types/string-holes`: a string with holes is its text, and
        // `ExprInfo::StringHoles` carries what the run-time check reads.
        CheckedTy::StringHoles { .. } => Ty::Str,
        // `rule:types/single-value-types`: a single-value type and an enum-case type add **zero**
        // runtime representation. Each erases to the base it shares a tag and
        // payload with, so the singleton-ness stops at this boundary and
        // nothing below it learns a new type -- which is the whole of what
        // that section promises.
        CheckedTy::SingleValueString(_) => Ty::Str,
        CheckedTy::SingleValueInt(_) => Ty::Int,
        // `true` and `false` are the same rule on `bool`'s two values
        // (`rule:types/grammar`'s atoms, read by `nvs_types::ty::Ty::True`), so they erase
        // to `bool`. The union arm below then folds `true|false` back to one
        // `Ty::Bool` for free.
        CheckedTy::True | CheckedTy::False => Ty::Bool,
        CheckedTy::Enum(_, backing) | CheckedTy::EnumCase(_, backing, _) => {
            Ty::Enum(match backing {
                nvs_types::EnumBacking::Int => EnumRepr::Int,
                nvs_types::EnumBacking::Uint => EnumRepr::Uint,
            })
        }
        // The element `TypeId` is discarded — same erasure `lower_decl_type`
        // already gives `TypeAtom::Array(_)`, see `Ty::Array`'s own doc
        // comment for why this crate has no lowering decision that needs it.
        CheckedTy::Array(..) => Ty::Array,
        CheckedTy::Mixed | CheckedTy::SecretMixed => Ty::Tagged,
        // The type of a place that already reported an error. A program with
        // an error does not compile, so lowering never meets it, and a debug
        // build stops here to say so. A release build lowers it as `mixed`.
        CheckedTy::Error => {
            if cfg!(debug_assertions) {
                unreachable!(
                    "the checker's error type reached lowering: a program with an error \
                     diagnostic compiled (rule:types/one-mistake-reports-once)"
                );
            }
            Ty::Tagged
        }
        // `null` alone is one value with one representation; anything that
        // admits *more* than one runtime shape is tagged. `?T` reaches here as
        // `Union([Null, T])` — the checker has no separate nullable type — so
        // the two arms below are the whole of `rule:expressions/nullable-conversion`'s representation.
        CheckedTy::Null => Ty::Null,
        // `rule:types/single-value-types` again, and the whole of what it means: there is no
        // second representation, so a union whose members all erase to one
        // `Ty` **is** that `Ty`. `"a"|"b"` is a `Ty::Str`, `1|2` a `Ty::Int`
        // and `Mode::Read|Mode::Write` the enum's own tag — the erasure the
        // three atom arms above already perform, applied once more to the
        // union that collects them. Everything else still admits more than
        // one runtime shape and is tagged, `?T` (`Union([Null, T])`) included:
        // `Ty::Null` and `Ty::Str` are two representations, not one.
        CheckedTy::Union(members) => shared_erasure(members, checked_types),
        // An intersection takes the *same* rule, for the same reason and with
        // a different argument for it. A union is one of its members at run
        // time; an intersection is all of them at once — but either way the
        // question here is only how many runtime shapes the position admits,
        // and a value satisfying `Marker&Other` is one object pointer exactly
        // as a value satisfying `Marker|Other` is. So `A&B` over two class
        // atoms is `Ty::Object`, and a spellable-but-uninhabitable pair like
        // `int&string` is `Ty::Tagged` rather than a panic — the answer that
        // is wrong for no value, since no value reaches it.
        //
        // `rule:types/grammar` admits the type and `nvs_types::expr::assign` has no
        // arm making anything assignable to one, so nothing can inhabit an
        // intersection today; this arm is what lets the *declaration* compile
        // rather than panic below a checker that accepted it.
        CheckedTy::Intersection(members) => shared_erasure(members, checked_types),
        // `iterable` is PHP's `array|Traversable` and Novis keeps that reading
        // (`rule:iteration/two-interfaces`): two runtime shapes, so the representation is the
        // tagged one `mixed` and every other multi-shape position already
        // uses. Deliberately **not** `Ty::Object` — an `array<T>` is not an
        // object pointer, so the object erasure would be a correctness trap
        // waiting for the day `assign` grows the arm that makes an array
        // assignable here. Nothing is assignable to `iterable` today, so this
        // arm is likewise the declaration's, not any value's.
        CheckedTy::Iterable => Ty::Tagged,
        // `never` is the one atom whose *value* question has no value in it:
        // `rule:types/grammar` makes it return-only, and a frame that cannot come back
        // hands its caller nothing. That is the representation `void` already
        // is, so `never` erases to it — the caller of a `never` member reads no
        // slot, exactly as the caller of a `void` one does.
        //
        // **The difference between the two is control flow, and it is not
        // encoded here.** A `never` callee leaves its frame by throwing or by
        // exiting, and *that* is the terminator: the call site takes `rule:errors/propagation`'s
        // unwind edge to its landing pad, which the lowering already emits for
        // every call. The alternative — sealing the call site's fall-through
        // with an unreachable on the strength of the annotation — was rejected
        // rather than merely not written. It encodes the same fact a second
        // time, and it converts any hole in the checker's "this body leaves the
        // frame" analysis from a missed refusal into unreachable code that
        // executes. Erasing to `void` is wrong for no program: a `never` member
        // that did return would fall through to the caller's next instruction,
        // which is the safe answer rather than the undefined one.
        //
        // The checker is what makes the annotation true: a `never` body that
        // reaches its own end is refused (`E0739`, in
        // `nvs_types::check::check_body_exits`), and that refusal is what lets
        // `nvs_types::returns` count a call to a `never` member as leaving
        // the frame the way a `throw` does. Both are facts about the source,
        // not representation questions, so they live there and not here.
        CheckedTy::Never => Ty::Void,
        // A type variable reaches a lowering through exactly one door, and it
        // is not a call: `rule:classes/delegation-by-property`'s synthesized
        // forward declares the *interface's* own parameter and return types
        // (`crate::lower::call::delegation_forward`), and where that interface
        // is one of `rule:iteration/two-interfaces`' compiler-owned generics
        // those types are still the variables `nvs_types::signatures::MethodSig`
        // substitutes at a call site. So the forward's slots are the one
        // position here whose type is genuinely unconstrained, and `Ty::Tagged`
        // is what every such position already is — the same answer `mixed`
        // gets, which is also what an unbound variable substitutes to.
        CheckedTy::TypeVar(_) => Ty::Tagged,
        // A `Core` options bag is the one checker type with no representation
        // here, because it is not one argument: `rule:core-api/shape-flattens-at-the-abi`
        // makes it one per slot of the merged field list, and
        // `Lowering::lower_fixed_arg` reads the parameter's *checked* type to
        // send it to `Lowering::lower_options_arg` before `ArgSig::expectation`
        // erases anything.
        // `rule:core-api/shape-parameter` keeps the type spellable in the `Core`
        // registry alone, so no annotation, no written `callable` signature, no
        // union member and no interface a class may delegate can name one, and
        // no value of it ever arrives. Reaching this is a bug in whatever
        // lowered a `Core` parameter as a value.
        CheckedTy::CoreShape(_) => panic!(
            "nvs-ir: a `Core` shape parameter was erased as one value — \
             `Lowering::lower_options_arg` flattens it into one argument per merged slot before \
             its type is asked for; this is a bug"
        ),
        // `nvs_types::ty::Ty` is `#[non_exhaustive]`, so this arm is where a
        // row added to the checker's type lands rather than a row missing
        // above: every one it has today is answered by name, and
        // `erase_checked_ty_answers_every_checked_type_a_value_can_have` counts
        // them. A new one arriving here is a bug in the change that added it.
        other => {
            panic!("nvs-ir: the checker's type grew {other:?} without an erasure — this is a bug")
        }
    }
}

/// The one runtime shape a member list admits, or [`Ty::Tagged`] where it
/// admits more than one.
///
/// Shared by the union and intersection arms of [`erase_checked_ty`]: both ask
/// the same question — how many representations does this position hold — and
/// `rule:types/single-value-types`'s "there is no second representation" is what makes the answer
/// a fold rather than a case analysis.
fn shared_erasure(members: &[TypeId], checked_types: &TypeInterner) -> Ty {
    let mut shared: Option<Ty> = None;
    for member in members {
        match (erase_checked_ty(*member, checked_types), shared) {
            (ty, None) => shared = Some(ty),
            (ty, Some(seen)) if ty == seen => {}
            // `rule:types/class-reference`'s `?class<T>` — the one pair of *different*
            // erasures that is still one representation, and the reason this
            // fold is not simply "every member erases the same way". A
            // descriptor is an address and no class lives at address zero, so
            // [`Ty::ClassDesc`] has a spare value that means "no class" and
            // `null` is spelled with it. See that variant's own doc comment
            // for the sites that then have to ask a `ClassDesc` whether it is
            // null rather than reading `Ty::Tagged` off the operand.
            (Ty::Null, Some(Ty::ClassDesc)) | (Ty::ClassDesc, Some(Ty::Null)) => {
                shared = Some(Ty::ClassDesc);
            }
            _ => return Ty::Tagged,
        }
    }
    shared.unwrap_or(Ty::Tagged)
}

/// What an assignment stores, once its target's address is settled.
///
/// [`Lowering::lower_store`] lowers the target either way; only where the
/// value comes from differs. A read-modify-write (`$x += 1`, `$x++`) has
/// combined its value before the store runs and has no expression left to
/// hand over — see [`Lowering::lower_read_modify_write`].
pub(crate) enum Stored<'a> {
    /// `$t = e;` — lowered against the target's declared representation, and
    /// judged by [`Lowering::sole_operand_borrowed`] like any other read.
    Expr(&'a Expr),
    /// A value already in hand. Always a **fresh producer**: the only thing
    /// that builds one is a binary operator's result, which no durable slot
    /// holds yet.
    Value(ValueId, Ty),
}

impl<'a> Stored<'a> {
    /// The expressions the store lowers after its target's receiver and keys:
    /// the value, or nothing for a value already in hand.
    pub(crate) fn later(&self) -> &[&'a Expr] {
        match self {
            Stored::Expr(e) => std::slice::from_ref(e),
            Stored::Value(..) => &[],
        }
    }
}

pub(crate) fn is_aliasing_read(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Variable(_)
            | ExprKind::PropertyAccess { .. }
            | ExprKind::Index { .. }
            // `Class::$prop` reads a slot the *request* owns, which outlives
            // every frame that can read it — so it is an aliasing read with no
            // base to recurse into, the one shape here that is durable by
            // construction rather than by whatever it was read out of.
            | ExprKind::StaticPropertyAccess { .. }
    )
}

/// The one method an `rule:types/anonymous-function`
/// callable's environment class answers, as the method table spells it.
pub(crate) const FN_INVOKE: &str = "invoke";

/// The label every callable's environment class conforms to, and that no class a
/// program declares does: `rule:types/callable-values` makes `callable` a
/// question about one shape of value, and a `conforms` edge is the one thing a
/// descriptor already carries that answers it — so `$x is callable` is the
/// descriptor walk [`crate::ir::InstKind::ClassTest`] emits rather than a
/// mechanism of its own.
///
/// A label and not a name, on [`shape_class_label`]'s terms: `$` cannot start an
/// Novis identifier, so no declaration can collide with it and no source can
/// name this class to implement it by hand.
///
/// The descriptor is emitted into every program whether or not the file writes a
/// callable ([`lower_program_reusing`]), for the exception tree's reason: a walk needs
/// something to compare against before it can answer `false`.
///
/// **Cost:** one field-less, method-less descriptor per compiled unit — once per
/// unit, never per request or per task.
pub(crate) const CALLABLE_MARKER: &str = "$callable";

/// The reserved **first** field of every callable's environment class: how many
/// parameters [`FN_INVOKE`] declares, not counting the receiver.
///
/// `Core\Arr` hands every callback `($value, $key)` and lets it declare
/// fewer parameters — so a native caller has to know how many the callable
/// actually wants before it can pass, and retain, the right number. A
/// descriptor carries no arity, so the callable object carries it, in a slot
/// whose index `nvs_runtime::CALLABLE_ARITY_SLOT` restates and
/// `nvs-codegen`'s `a_callable_object_carries_its_own_arity_in_slot_zero`
/// holds the two together.
///
/// One 16-byte slot per callable, per evaluation of the anonymous function or
/// method reference — bought
/// against a second class-descriptor field that every non-callable class would
/// carry too.
pub(crate) const FN_ARITY: &str = "fn#arity";

/// The reserved **second** field of every callable's environment class: which
/// runtime tag each parameter of [`FN_INVOKE`] requires, packed one nibble
/// per parameter into the slot's `int` payload, parameter 0 in the least
/// significant nibble.
///
/// # Why the object carries it
///
/// `rule:types/anonymous-function`
/// gives `callable` no parameter list, so **no checker can compare a call site
/// against the body it will reach** — and the compiled `invoke` reads argument
/// slot *i* at its own declared representation, which turns a mismatch into an
/// arbitrary dereference rather than a fault. That is a security hole, so
/// the one party that still knows the declared types — this lowering, at the
/// literal — writes them down for the one party that can act on them:
/// `nvs_runtime::call_callable`, which compares before it passes.
///
/// A nibble is the `nvs_runtime::Tag` discriminant the argument must carry,
/// so the reader needs no table of its own; [`param_tag_nibble`] is the map
/// and `nvs-codegen`'s `param_tag_nibbles_are_the_runtime_tag_bytes` holds it
/// against `nvs_codegen::ty::tag_of`, which is the same fact one crate over.
/// [`FN_PARAM_TAG_ANY`] is the one nibble that is not a tag: a `mixed`, `?T`
/// or union parameter is `Ty::Tagged`, whose representation *is* a tag byte
/// chosen at run time, so nothing about the argument can be wrong.
///
/// # The bound, and what happens past it
///
/// Sixteen parameters fit ([`FN_PARAM_TAGS_CAPACITY`]). A callable declaring
/// more gets no nibble for its seventeenth onward, and `nvs_runtime` refuses
/// the *call* rather than passing a parameter it cannot check — fail-closed,
/// under this repository's priority ordering, and unreachable from a callback
/// a `Core` member takes, which is handed two arguments.
///
/// One further 16-byte slot per callable, per evaluation of it, beside
/// [`FN_ARITY`]'s — memory footprint spent on security, and bought against a
/// per-parameter slot, which would cost the same at two parameters and more at
/// every count above.
pub(crate) const FN_PARAM_TAGS: &str = "fn#params";

/// How many parameters [`FN_PARAM_TAGS`] describes: one nibble each, in the
/// 64 bits of a slot's `int` payload.
pub(crate) const FN_PARAM_TAGS_CAPACITY: usize = 16;

/// The reserved **third** field of a *method reference*'s class: what the
/// target declares its parameters to be **called**, comma-separated in
/// declaration order — and absent from an anonymous function's class, which is the
/// whole of how a native reader tells the two apart.
///
/// # Why the object carries it
///
/// `rule:security/isolate-shares-nothing` binds
/// an isolate's `arguments:` to its entry's parameters **by name**, and
/// `rule:concurrency/an-upgrade-is-spawn-shaped` makes
/// `Core\Socket::upgrade(Chat::run(...), arguments: {…})` one of those entries. The
/// `spawn script Class::method` construct has the names as a constant this
/// lowering writes into the call (`Lowering::spawn_method_entry`); a `Core`
/// member's entry is one ordinary argument with no constant beside it, so the
/// names have to ride on the value. [`FN_ARITY`] and [`FN_PARAM_TAGS`] are the
/// precedent and the reason is theirs: this lowering is the last party that
/// can see a declaration, and the party that needs the fact runs much later.
///
/// # Why only a method reference's class
///
/// `nvs_types::expr::isolate` admits exactly a path or a `Class::method(...)`
/// where an entry is expected and refuses an anonymous function with `E0802`, so an
/// anonymous function's names could never be read — and paying a slot per callable
/// evaluation for a field nothing reads is the wrong trade under this
/// repository's priority ordering. The absence is *load-bearing* rather than
/// an omission: `nvs_runtime::callable_param_names` asks the descriptor for a
/// field of this name, so an anonymous function's callable answers `None` instead of
/// having its first capture read as a name list.
///
/// Placed third, ahead of [`FCC_RECV`](anon_fn::FCC_RECV), so
/// the index `nvs_runtime::CALLABLE_PARAM_NAMES_SLOT` restates is a *hint* that
/// hits on the first probe for every callable that has one.
///
/// One 16-byte slot per written `(...)`, per evaluation of it, holding an
/// interned constant — and nothing at all on the anonymous functions every
/// `Core\Arr` callback is.
pub(crate) const FN_PARAM_NAMES: &str = "fn#names";

/// The [`FN_PARAM_TAGS`] nibble for a parameter no argument can be wrong for.
///
/// Deliberately not a `nvs_runtime::Tag` discriminant, and parked at the
/// **top** of the nibble rather than one past the roster's end so that it
/// stays that way: the discriminant just past the tags is `rule:classes/an-unwritten-property-read-throws`'s never-written
/// storage state, and a nibble chosen as "one past the last tag" is a nibble
/// that collides the next time the roster grows. `nvs-codegen`'s
/// `the_any_nibble_denotes_no_tag_at_all` is the guard.
pub const FN_PARAM_TAG_ANY: u8 = 15;

/// The [`FN_PARAM_TAGS`] nibble a parameter represented as `ty` requires.
///
/// The whole of this map is "the tag a value of that representation carries",
/// which is `nvs_codegen::ty::tag_of` one crate over — `nvs-ir` cannot name
/// `nvs_runtime::Tag` (it does not depend on it) and neither can `nvs-runtime`
/// name this, so the two are held together by a test in `nvs-codegen`, which
/// sees both. That is the same shape [`FN_ARITY`] and
/// `nvs_runtime::CALLABLE_ARITY_SLOT` already stand in.
///
/// Exhaustive on purpose: a new [`Ty`] variant is a decision about what a
/// callable parameter of that representation admits, and this is where it gets
/// taken rather than defaulted.
///
/// Because the key is a representation and not a declared type, a `?T`
/// parameter's nibble checks as much as a `mixed` one's does, which is
/// nothing: both erase to [`Ty::Tagged`] and take [`FN_PARAM_TAG_ANY`]. A
/// nibble names one tag, so `T`-or-null cannot be spelled here. The callable's
/// `invoke` row checks the rest of the declared type on a call that proved
/// nothing, so `?string $k` refuses an `int`
/// (`tests/conformance/core/arr-a-nullable-callback-parameter-is-checked-against-its-declared-type.nvst`).
///
/// [`Ty::Object`]'s nibble is the one row where the representation is not the
/// whole answer. Every class name erases onto it, so this word admits a
/// callable declaring the wrong class — and a named-class binding, unlike an
/// erased receiver (`rule:types/erased-member-access`), is read and written at a *fixed offset* against
/// its label, so admitting one is a type confusion rather than a wrong answer.
/// The label four bits have no room for is checked at the callable's **entry**
/// instead, one class test per class-declared parameter
/// (`lower::anon_fn::check_param_class`); `rule:types/callable-signature`
/// says why that boundary pays rather than every
/// named-class property access, and
/// `tests/conformance/core/out-a-callback-parameter-naming-a-class-checks-the-argument-class-at-entry.nvst`
/// pins both lines — this one around objecthood, that one around ancestry.
///
/// On a method row, what a nibble cannot name is the row's own check: each
/// parameter's admitted classes and the rest of its type
/// ([`crate::ir::Function::param_checks`]), which a call by name runs after
/// this word's tag step.
pub fn param_tag_nibble(ty: Ty) -> u8 {
    match ty {
        // `Ref` rides in the payload of an otherwise-`null` slot, exactly as
        // `tag_of` says; an `inout $x` parameter is refused before it gets here.
        Ty::Null | Ty::Ref => 0,
        Ty::Bool => 1,
        Ty::Int => 2,
        Ty::Uint => 3,
        Ty::Float => 4,
        Ty::Str => 5,
        Ty::Array => 6,
        Ty::Object => 7,
        // `rule:enums/representation`'s enum tags, one per backing type. The
        // tag names no enum, so two enums over one backing pass each other's
        // check —
        // `tests/conformance/core/arr-a-callback-enum-parameter-checks-the-enum-tag.nvst`
        // pins both halves.
        Ty::Enum(EnumRepr::Int) => 8,
        Ty::Enum(EnumRepr::Uint) => 9,
        Ty::Decimal => 10,
        Ty::Bytes => 11,
        // A class value's tag (`rule:types/class-reference`, *At run time*).
        // The zero word of a `?class<T>` arrives as `null`, and
        // `nvs_runtime::callable`'s check admits that one `null` here.
        Ty::ClassDesc => 13,
        // `Tagged` accepts every tag by construction. `Void` is not a value
        // and cannot be written in a parameter position at all, so it has no
        // argument to judge either.
        Ty::Tagged | Ty::Void => FN_PARAM_TAG_ANY,
    }
}

/// The [`FN_PARAM_TAGS`] word for a parameter list already lowered to its
/// representations: one [`param_tag_nibble`] each, in declaration order, least
/// significant first.
///
/// The one implementation of that packing. Its two callers pack the same word
/// for two readers that must agree — `lower::anon_fn`'s
/// `param_tags_word` writes it into a callable object for
/// `nvs_runtime::call_callable`, and `nvs-codegen` writes it into a
/// `nvs_runtime::MethodRow` for the erased call `rule:types/erased-member-access` defers — and both
/// readers are one `check_param_tags`, so two packings would be two chances
/// for the shift or the capacity to be read differently.
///
/// Parameters past [`FN_PARAM_TAGS_CAPACITY`] contribute no nibble, which is
/// what makes the reader refuse the call rather than pass an argument it
/// cannot judge. The receiver is **not** one of these: a caller fills the
/// declared parameters and the callee's own slot 0 is its receiver, so both
/// callers hand over the explicit list alone.
pub fn pack_param_tags(params: impl IntoIterator<Item = Ty>) -> u64 {
    let mut word: u64 = 0;
    for (i, ty) in params.into_iter().take(FN_PARAM_TAGS_CAPACITY).enumerate() {
        word |= u64::from(param_tag_nibble(ty)) << (i * 4);
    }
    word
}

/// How many `array<…>` levels one [`array_element_tags`] word describes: a
/// [`param_tag_nibble`] each, packed into a `u64`.
///
/// `nvs_types::expr::operators` refuses a target that nests deeper
/// (`E0711`) — that module's `ARRAY_ELEMENT_TAG_LEVELS` is the same `64 / 4`
/// and the rule's one home — so a deeper annotation never reaches this crate.
pub const ARRAY_ELEMENT_TAG_LEVELS: usize = u64::BITS as usize / 4;

/// The word `rule:types/conversion`'s `array<T> as array<U>` row carries to the runtime:
/// one [`param_tag_nibble`] per level of `U`, outermost first. `array<int>`
/// is one nibble, `2`; `array<array<int>>` is two, `6` then `2`; and
/// `array<mixed>` is [`FN_PARAM_TAG_ANY`], the "every tag" nibble that makes
/// the walk a formality.
///
/// **The row's check is a tag per element and nothing wider**, which is the
/// same four bits a callable parameter's entry check compares
/// ([`param_tag_nibble`]'s own doc comment) and the reason the two share this
/// encoding rather than inventing a second one. A helper argument is stored as
/// an `nvs_runtime::Value`, so an integer is what can travel; a class
/// descriptor cannot, which is exactly why an element type naming a class is
/// refused a phase up rather than lowered here.
///
/// A nibble of `Ty::Array` means "and the next nibble describes *its*
/// elements", so the chain is self-terminating: every array level writes the
/// level below it, and a leaf writes nothing after itself.
///
/// `None` where the target is not an array at all, where a level's type is one
/// no tag decides — a class, a shape, a `callable`, an enum, a single-value type, a
/// union — or where it nests past [`ARRAY_ELEMENT_TAG_LEVELS`]. The roster is
/// `nvs_types::expr::operators`' `reject_uncheckable_element_type`, which owns
/// the rule and refuses each of those where it is written (`E0711`), so the
/// only `None` that survives to here is the one that refusal exempts: the
/// **identical type**, `array<Foo> as array<Foo>`, which is
/// [`Lowering::convert`](crate::lower::Lowering::convert)'s free row and wants
/// no walk at all. That is why the caller falls through rather than asserting.
fn array_element_tags(id: TypeId, checked_types: &TypeInterner) -> Option<u64> {
    // `rule:expressions/nullable-conversion`'s `as ?array<U>` asks the same question of the same target, and
    // the `T` node inside the sugar records no checked type of its own
    // (`Lowering::nullable_target_atoms` says why) — so the `?T` is unwrapped
    // here, where the interned `Union([Null, T])` still has it.
    let id = match checked_types.get(id) {
        CheckedTy::Union(members) => {
            let mut named = members
                .iter()
                .filter(|member| !matches!(checked_types.get(**member), CheckedTy::Null));
            let only = *named.next()?;
            if named.next().is_some() {
                return None;
            }
            only
        }
        _ => id,
    };
    let CheckedTy::Array(element, _) = checked_types.get(id) else {
        return None;
    };
    let mut current = *element;
    let mut word = 0u64;
    for level in 0..ARRAY_ELEMENT_TAG_LEVELS {
        // The allowlist is spelled out rather than taken from
        // `erase_checked_ty`, because what a level needs is not "does this
        // have a representation" but "is its representation the *whole* of
        // it": every type below admits exactly the values one tag admits, and
        // one that admits fewer would be asserted rather than checked.
        let repr = match checked_types.get(current) {
            CheckedTy::Null => Ty::Null,
            CheckedTy::Bool => Ty::Bool,
            CheckedTy::Int => Ty::Int,
            CheckedTy::Uint => Ty::Uint,
            CheckedTy::Float => Ty::Float,
            CheckedTy::Decimal => Ty::Decimal,
            CheckedTy::String
            | CheckedTy::TaintedString
            | CheckedTy::SecretString
            | CheckedTy::SecretTaintedString => Ty::Str,
            CheckedTy::Bytes
            | CheckedTy::TaintedBytes
            | CheckedTy::SecretBytes
            | CheckedTy::SecretTaintedBytes => Ty::Bytes,
            CheckedTy::Mixed | CheckedTy::SecretMixed => Ty::Tagged,
            CheckedTy::Array(..) => Ty::Array,
            _ => return None,
        };
        word |= u64::from(param_tag_nibble(repr)) << (level * 4);
        match checked_types.get(current) {
            CheckedTy::Array(inner, _) => current = *inner,
            _ => return Some(word),
        }
    }
    None
}

/// One lowered body, plus everything the `rule:types/anonymous-function` anonymous functions inside it
/// synthesized.
///
/// An anonymous function is an *expression*, so it is met in the middle of
/// lowering some other function's body — but what it produces is a whole
/// second function and a class, neither of which that body can hold. This is
/// how they travel back out to [`lower_file`], which is the only thing that
/// owns a [`crate::ir::Program`].
#[derive(Debug)]
pub struct Lowered {
    /// The body that was asked for.
    pub function: Function,
    /// One `invoke` per anonymous function in it, transitively — an anonymous
    /// function written inside another one's body is in here too.
    pub anon_fns: Vec<Function>,
    /// The captured-environment class each of those is a method of.
    pub classes: Vec<crate::ir::Class>,
}

#[cfg(test)]
mod tests;
