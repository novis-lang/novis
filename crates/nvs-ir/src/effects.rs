//! Each function's effect summary, solved over the whole program's call graph
//! (`rule:types/a-replaced-value-is-changed-in-place`).
//!
//! A [`Summary`] says which properties and static properties a call to a
//! function may read and write, by declaring class and name. It covers
//! everything the function calls, so the ownership pass can ask one question
//! of a call it lends a slot to.
//!
//! A summary does not say whether a call may fail. Every Novis function may
//! throw a catchable `RecursionError` at its entry (`rule:errors/stack-depth`),
//! so every call to one may fail, and the instruction's own error edge already
//! says so.
//!
//! # The resolver
//!
//! [`callee`] names the one body a call reaches while compiling, or `None`.
//! An [`InstKind::Call`] binds to a label only when nothing in the program
//! overrides its declaration (`nvs_types::expr_table::ResolvedCall::overridden`),
//! so its target is the one body. `new` with a constructor reaches that
//! constructor. A virtual call, `new static`, a callable and a name-keyed call
//! may reach more than one body, and have no callee. A callback a `Core`
//! member runs is resolved where the argument is an anonymous function made in
//! the same function: its body is `Class::invoke` ([`callback`]).
//!
//! That body is all a callback runs only where its result holds no object. A
//! member may also run a hook of the result, such as the `compareTo` of a sort
//! key, and no summary names it. Such a call may touch [`Touches::Anything`]
//! ([`runs_a_result`]).
//!
//! # A release
//!
//! The last reference to a suspended generator runs its `finally`, and no type
//! says which generator a value holds. So [`Summaries::finallys`] joins what
//! every such `finally` of the program may do, and a function that may release
//! a value ([`may_release`]) has it in its summary. What a `finally` reads
//! counts there as written too: a lent slot names a value it does not own, so
//! a `finally` may not even read it. A program with no such generator has an
//! empty join, and loses no lend.
//!
//! Other code could run while such a `finally` does: a handler of the program,
//! another task, or the collector. The runtime puts each of them off until the
//! block has ended (`nvs_runtime::Ctx::runs_an_abandoned_finally`), so no summary
//! has to name them.
//!
//! # A replaced error
//!
//! A `Core\Script::finish()` that replaces an error reports the lost one to the
//! `[log] handler`, which is any code ([`Helper::FinishReplaces`]). In the `finally` of an
//! abandoned generator that handler does not run. The body of a generator runs in both
//! ways, so a [`Summary`] has this handler apart, as [`Summary::reports`]. Every reader
//! gets [`Touches::Anything`] for it, and [`finallys_of`] alone leaves it out.
//!
//! # A poll
//!
//! Another task, or a handler of `Core\Signal`, could run at a poll. No summary
//! names that code: every function polls at its entry, so each would touch
//! anything. The runtime puts both off while a call has a lent slot
//! ([`InstKind::LendHold`]).
//!
//! # A debugged function
//!
//! A debugger may stop at any statement and read or write any slot there. So a
//! function lowered with debug slots may touch anything ([`Own::of`]), and no
//! slot is lent to one.
//!
//! # The fixed point
//!
//! Every summary starts as its function's own instructions. A call with a
//! callee adds that callee's summary, and any other call that may run user
//! code makes the summary [`Touches::Anything`]. The pass repeats until no
//! summary grows, so a recursive group reaches one summary: each grows only
//! to the union of the group's own instructions.
//!
//! **What it spends:** while compiling, one walk per function per round, and
//! the rounds are bounded by the depth of the call graph plus its cycles.
//! Nothing at run time.

use std::borrow::Borrow;
use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ids::ValueId;
use crate::ir::{Function, Helper, InstKind, Slot, Touch, UserCode};
use crate::ty::Ty;

/// A slot by value, so a summary outlives the function it was read from:
/// whether it is static, the declaring class, and the property's name. A clone
/// shares both names, and a set of them is searched with a [`Slot`] and no copy
/// ([`SlotKey`]).
///
/// **What it spends:** two shared names per distinct slot a set holds, while it lives.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct OwnedSlot {
    pub(crate) is_static: bool,
    pub(crate) class: Arc<str>,
    pub(crate) name: Arc<str>,
}

/// `slot` by value. The class label and the name are the instruction's own, shared.
pub(crate) fn own(slot: Slot<'_>) -> OwnedSlot {
    let (is_static, class, name) = match slot {
        Slot::Field { class, field } => (false, class, field),
        Slot::Static { class, name } => (true, class, name),
    };
    OwnedSlot {
        is_static,
        class: Arc::clone(class),
        name: Arc::clone(name),
    }
}

/// A slot's parts, so a set of [`OwnedSlot`]s is searched with a borrowed [`Slot`]. Both
/// types hash their parts in the same order, as a derived `Hash` of [`OwnedSlot`] does.
pub(crate) trait SlotKey {
    /// Whether it is static, the declaring class, and the property's name.
    fn key(&self) -> (bool, &str, &str);
}

impl SlotKey for OwnedSlot {
    fn key(&self) -> (bool, &str, &str) {
        (self.is_static, &self.class, &self.name)
    }
}

impl SlotKey for Slot<'_> {
    fn key(&self) -> (bool, &str, &str) {
        match *self {
            Slot::Field { class, field } => (false, class, field),
            Slot::Static { class, name } => (true, class, name),
        }
    }
}

impl<'a> Borrow<dyn SlotKey + 'a> for OwnedSlot {
    fn borrow(&self) -> &(dyn SlotKey + 'a) {
        self
    }
}

impl PartialEq for dyn SlotKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for dyn SlotKey + '_ {}

impl Hash for dyn SlotKey + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (is_static, class, name) = self.key();
        is_static.hash(state);
        class.hash(state);
        name.hash(state);
    }
}

/// Whether `slots` has `slot`, with no copy of its names.
fn has_slot(slots: &FxHashSet<OwnedSlot>, slot: Slot<'_>) -> bool {
    slots.contains(&slot as &dyn SlotKey)
}

/// The storage a summary may read, or may write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Touches {
    /// Any slot: it may run code no summary covers, or touch a slot by name.
    Anything,
    /// These slots and no others.
    Slots(FxHashSet<OwnedSlot>),
}

impl Default for Touches {
    fn default() -> Self {
        Touches::Slots(FxHashSet::default())
    }
}

impl Touches {
    /// Whether this may reach `slot`.
    pub(crate) fn reaches(&self, slot: Slot<'_>) -> bool {
        match self {
            Touches::Anything => true,
            Touches::Slots(slots) => has_slot(slots, slot),
        }
    }

    fn add(&mut self, touch: Touch<'_>) {
        match touch {
            Touch::Nothing => {}
            Touch::Slot(slot) => {
                if let Touches::Slots(slots) = self
                    && !has_slot(slots, slot)
                {
                    slots.insert(own(slot));
                }
            }
            Touch::Anything => *self = Touches::Anything,
        }
    }

    /// Whether this and `other` may reach one slot in common.
    pub(crate) fn meets(&self, other: &Touches) -> bool {
        match (self, other) {
            (Touches::Slots(a), Touches::Slots(b)) => a.iter().any(|s| b.contains(s)),
            (Touches::Slots(a), Touches::Anything) | (Touches::Anything, Touches::Slots(a)) => {
                !a.is_empty()
            }
            (Touches::Anything, Touches::Anything) => true,
        }
    }

    /// Adds what `other` may reach, and returns whether this grew. A slot already here is not
    /// copied.
    pub(crate) fn join(&mut self, other: &Touches) -> bool {
        match (&mut *self, other) {
            (Touches::Anything, _) => false,
            (_, Touches::Anything) => {
                *self = Touches::Anything;
                true
            }
            (Touches::Slots(own), Touches::Slots(more)) => {
                if own.is_empty() {
                    // One table of `more`'s size, in one allocation.
                    own.clone_from(more);
                    return !own.is_empty();
                }
                let missing = more.iter().filter(|slot| !own.contains(*slot)).count();
                if missing == 0 {
                    return false;
                }
                own.reserve(missing);
                for slot in more {
                    if !own.contains(slot) {
                        own.insert(slot.clone());
                    }
                }
                true
            }
        }
    }
}

/// What a call to one function may do: everything it and its callees may
/// read and write. [`Self::reads`] and [`Self::writes`] are the whole answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    /// The storage it may read, the `[log] handler` of [`Self::reports`] left out.
    pub(crate) quiet_reads: Touches,
    /// The storage it may write, the `[log] handler` of [`Self::reports`] left out.
    pub(crate) quiet_writes: Touches,
    /// Whether it may report a replaced error to the `[log] handler` ([`reports_an_error`]).
    pub(crate) reports: bool,
}

/// What [`Summary::reads`] and [`Summary::writes`] lend for a body that may run the handler.
static ANY_SLOT: Touches = Touches::Anything;

impl Summary {
    /// The largest summary: every other one joined to it changes nothing.
    const ANYTHING: Self = Self {
        quiet_reads: Touches::Anything,
        quiet_writes: Touches::Anything,
        reports: true,
    };

    /// The storage it may read.
    pub(crate) fn reads(&self) -> &Touches {
        if self.reports {
            &ANY_SLOT
        } else {
            &self.quiet_reads
        }
    }

    /// The storage it may write.
    pub(crate) fn writes(&self) -> &Touches {
        if self.reports {
            &ANY_SLOT
        } else {
            &self.quiet_writes
        }
    }

    /// Adds what `other` may do, and returns whether this grew.
    pub(crate) fn join(&mut self, other: &Summary) -> bool {
        let reads = self.quiet_reads.join(&other.quiet_reads);
        let writes = self.quiet_writes.join(&other.quiet_writes);
        let reports = other.reports && !self.reports;
        self.reports |= other.reports;
        reads | writes | reports
    }
}

/// Whether `kind` runs no program code but the `[log] handler`, for an error that a
/// `Core\Script::finish()` replaced. `nvs_finish_replaces` was read for it: the rest of its
/// body writes the record to the log.
fn reports_an_error(kind: &InstKind) -> bool {
    matches!(
        kind,
        InstKind::HelperCall {
            helper: Helper::FinishReplaces,
            ..
        }
    )
}

/// Whether `name` is the body that runs an abandoned generator's `finally`.
pub(crate) fn runs_a_finally(name: &str) -> bool {
    name.strip_suffix(crate::lower::generator::GEN_UNWIND_METHOD)
        .is_some_and(|class| class.ends_with("::"))
}

/// What a release may do, from the summary of each body [`runs_a_finally`] names. The
/// `[log] handler` of a replaced error is not in it, because the runtime does not run it in
/// the `finally` of an abandoned generator (`nvs_runtime::Ctx::report_replaced`).
pub(crate) fn finallys_of<'s>(bodies: impl IntoIterator<Item = &'s Summary>) -> Summary {
    let mut all = Summary::default();
    for body in bodies {
        all.quiet_reads.join(&body.quiet_reads);
        all.quiet_writes.join(&body.quiet_writes);
        all.quiet_writes.join(&body.quiet_reads);
    }
    all
}

/// Whether `kind` may release a value, itself or in the helper or `Core` member it calls. A
/// call of a Novis body does not count: that body's own releases do. The type of the value is
/// not asked, so a release of a `string` counts too: a walk then builds no map of types, and
/// only a program with a `finally` in a generator can lose a lend by it. An `ArrayNew` releases
/// nothing: its keys all differ, and a literal with one key twice is a chain of `ArraySet`.
fn may_release(kind: &InstKind) -> bool {
    matches!(
        kind,
        InstKind::Release { .. }
            | InstKind::ReleaseHold { .. }
            | InstKind::ArraySet { .. }
            | InstKind::ArrayUnset { .. }
            | InstKind::ArraySpread { .. }
            | InstKind::HelperCall { .. }
            | InstKind::CoreCall { .. }
    )
}

/// Every function's [`Summary`], by name. Each name is the function's own, so a solve copies
/// none.
pub(crate) struct Summaries<'a> {
    by_name: FxHashMap<&'a str, Summary>,
    /// What a release may do: the join of every abandoned generator's `finally`
    /// ([`finallys_of`]).
    finallys: Summary,
    /// Whether [`Self::get`] has run.
    read: Cell<bool>,
}

impl<'a> Summaries<'a> {
    /// Solves every function's summary to a fixed point over the call graph.
    pub(crate) fn of(functions: &'a [Function]) -> Self {
        let parts: Vec<Own> = functions.iter().map(Own::of).collect();
        Self::of_parts(functions, &parts)
    }

    /// [`Self::of`] with each function's parts already taken, in the same order.
    pub(crate) fn of_parts(functions: &'a [Function], parts: &[Own]) -> Self {
        let bodies: Vec<(&'a str, &Own)> = functions.iter().map(|f| &*f.name).zip(parts).collect();
        Self::of_named(&bodies)
    }

    /// [`Self::of`] from each function's name and parts alone, in program order, so it solves
    /// with no function's instructions held.
    pub(crate) fn of_named(bodies: &[(&'a str, &Own)]) -> Self {
        let mut by_name: FxHashMap<&'a str, Summary> =
            FxHashMap::with_capacity_and_hasher(bodies.len(), Default::default());
        for (name, _) in bodies {
            by_name.insert(name, Summary::default());
        }
        let mut summaries = Self {
            by_name,
            finallys: Summary::default(),
            read: Cell::new(false),
        };
        let unwinds: Vec<&'a str> = bodies
            .iter()
            .map(|&(name, _)| name)
            .filter(|name| runs_a_finally(name))
            .collect();
        // Every summary starts empty and only grows, so joining into it in place reaches the
        // same least fixed point a fresh summary per round does, and copies no slot twice.
        loop {
            let mut grew = false;
            for (name, parts) in bodies {
                let slot = summaries
                    .by_name
                    .get_mut(name)
                    .expect("every function has a summary");
                let mut summary = std::mem::take(slot);
                grew |= parts.grow(&mut summary, &summaries);
                *summaries
                    .by_name
                    .get_mut(name)
                    .expect("every function has a summary") = summary;
            }
            if !unwinds.is_empty() {
                let finallys = finallys_of(
                    unwinds
                        .iter()
                        .filter_map(|name| summaries.by_name.get(name)),
                );
                grew |= finallys != summaries.finallys;
                summaries.finallys = finallys;
            }
            if !grew {
                return summaries;
            }
        }
    }

    /// The summary of the function named `name`, or `None` when the program
    /// has no such function.
    pub(crate) fn get(&self, name: &str) -> Option<&Summary> {
        self.read.set(true);
        self.by_name.get(name)
    }

    /// Whether the `finally` of some abandoned generator may write or read a slot of `chain`.
    /// What it reads counts as written ([`finallys_of`]).
    pub(crate) fn a_finally_reaches(&self, chain: &[Slot<'_>]) -> bool {
        self.read.set(true);
        chain
            .iter()
            .any(|&slot| self.finallys.writes().reaches(slot))
    }

    /// No summary at all, to run a pass with. Its [`Self::was_read`] then says whether the pass
    /// read one: a pass that read none gives the same result with any summaries.
    pub(crate) fn none() -> Self {
        Self {
            by_name: FxHashMap::default(),
            finallys: Summary::default(),
            read: Cell::new(false),
        }
    }

    /// Whether a summary has been looked up in this table, found or not.
    pub(crate) fn was_read(&self) -> bool {
        self.read.get()
    }

    /// What `kind` may do, with its callee's summary in place of "any user
    /// code". `callables` names the body of a callback argument, as
    /// [`callback`] does. A call no summary covers is [`Summary::ANYTHING`].
    pub(crate) fn of_inst(
        &self,
        kind: &InstKind,
        tys: &FxHashMap<ValueId, Ty>,
        callables: impl Fn(ValueId) -> Option<String>,
    ) -> Summary {
        if may_park(kind) {
            return Summary::ANYTHING;
        }
        let effects = kind.effects();
        let mut summary = Summary::default();
        summary.quiet_reads.add(effects.reads);
        summary.quiet_writes.add(effects.writes);
        if may_release(kind) {
            self.read.set(true);
            summary.join(&self.finallys);
        }
        match effects.user_code {
            UserCode::No => {}
            UserCode::Yes => match callee(kind).and_then(|name| self.get(name)) {
                Some(callee) => {
                    summary = callee.clone();
                }
                None if reports_an_error(kind) => summary.reports = true,
                None => return Summary::ANYTHING,
            },
            UserCode::ItsCallables => {
                let mut bodies = Vec::new();
                for v in object_operands(kind, tys) {
                    match callables(v) {
                        Some(name) if !runs_a_result(kind, v) => bodies.push(name),
                        _ => return Summary::ANYTHING,
                    }
                }
                for name in bodies {
                    match self.get(&name) {
                        Some(callee) => {
                            summary.join(callee);
                        }
                        None => return Summary::ANYTHING,
                    }
                }
            }
        }
        summary
    }
}

/// The one body `kind` reaches while compiling: a bound call's target or the
/// constructor `new` runs. `None` for every other instruction, and for a call
/// that may reach more than one body.
pub(crate) fn callee(kind: &InstKind) -> Option<&str> {
    match kind {
        InstKind::Call { target, .. } => Some(target),
        InstKind::New {
            ctor: Some(ctor), ..
        } => Some(ctor),
        _ => None,
    }
}

/// The body a callback reaches, when `value` is an anonymous function made
/// by an [`InstKind::New`] with no constructor: `Class::invoke`.
pub(crate) fn callback(kind: &InstKind) -> Option<String> {
    match kind {
        InstKind::New {
            class, ctor: None, ..
        } => Some(format!("{class}::invoke")),
        _ => None,
    }
}

/// The class whose `invoke` body [`callback`] names, with no name built.
fn callback_class(kind: &InstKind) -> Option<&str> {
    match kind {
        InstKind::New {
            class, ctor: None, ..
        } => Some(class),
        _ => None,
    }
}

pub(crate) use crate::pool::types;

/// The instruction that defines each value of `f`, in a map that takes its room once.
fn definitions(f: &Function) -> FxHashMap<ValueId, &InstKind> {
    let defined = || {
        f.blocks
            .iter()
            .flat_map(|block| &block.insts)
            .filter_map(|inst| Some((inst.result?, &inst.kind)))
    };
    let mut defs = FxHashMap::with_capacity_and_hasher(defined().count(), Default::default());
    defs.extend(defined());
    defs
}

/// The `Core` classes none of whose members parks its task. A member of any
/// other class may park: it waits on I/O, a timer, a channel or a group of
/// tasks.
const NEVER_PARKS: &[&str] = &[
    "nvs_core_str_",
    "nvs_core_math_",
    "nvs_core_arr_",
    "nvs_core_regex_",
];

/// Whether `kind` is a `Core` call that may park its task.
///
/// While a task is parked, another task of the same request may run: the
/// callables of a `Core\Task::all` group are children on the same core, and
/// they share the request's objects and static properties. That task may
/// write any slot, so a call that may park counts as one that writes
/// anything, and a lend never crosses it
/// (`rule:types/a-replaced-value-is-changed-in-place`). A callback a member
/// runs is judged by its own summary.
pub(crate) fn may_park(kind: &InstKind) -> bool {
    matches!(kind, InstKind::CoreCall { symbol, .. }
        if !NEVER_PARKS.iter().any(|prefix| symbol.starts_with(prefix)))
}

/// Whether any argument of `kind` may be an object or hold one. See
/// [`object_operands`].
pub(crate) fn takes_an_object(kind: &InstKind, tys: &FxHashMap<ValueId, Ty>) -> bool {
    !object_operands(kind, tys).is_empty()
}

/// Each operand of `kind` that may be an object or hold one, in order. A
/// callable is an object, and a tagged value may hold one. An array argument
/// of an [`InstKind::CoreCall`] counts unless its `plain` bit says it holds no
/// object: the member may run an element's `toString`, `compareTo` or encode
/// hook. An array operand of any other instruction is read as values, and
/// does not count.
pub(crate) fn object_operands(kind: &InstKind, tys: &FxHashMap<ValueId, Ty>) -> Vec<ValueId> {
    let mut found = Vec::new();
    match kind {
        InstKind::CoreCall { args, plain, .. } => {
            for (at, &v) in args.iter().enumerate() {
                if may_be_an_object(tys.get(&v), is_marked(*plain, at)) {
                    found.push(v);
                }
            }
        }
        _ => kind.for_each_operand(|v| {
            if may_be_an_object(tys.get(&v), true) {
                found.push(v);
            }
        }),
    }
    found
}

/// Whether bit `at` of an [`InstKind::CoreCall`]'s `plain` is set. An argument
/// past the last bit is never marked.
fn is_marked(plain: u32, at: usize) -> bool {
    u32::try_from(at)
        .ok()
        .and_then(|at| 1u32.checked_shl(at))
        .is_some_and(|bit| plain & bit != 0)
}

/// The members that only store what their callback gives: `map` puts it into
/// its result, and `reduce` gives it to the next call. Neither compares,
/// converts or tests it, so neither runs its `compareTo` or its `toString`.
const STORES_RESULTS: &[&str] = &["nvs_core_arr_map", "nvs_core_arr_reduce"];

/// Whether a result of `kind`'s callable `callback` may be an object or hold
/// one: its `plain` bit is not set. The member may free such a result, and
/// the last reference to a generator runs its `finally`.
pub(crate) fn gives_an_object(kind: &InstKind, callback: ValueId) -> bool {
    matches!(kind, InstKind::CoreCall { args, plain, .. }
        if args
            .iter()
            .enumerate()
            .any(|(at, &arg)| arg == callback && !is_marked(*plain, at)))
}

/// Whether `kind` may run program code through a result of its callable
/// `callback`, such as the `compareTo` of the keys that the `by` function of
/// `Core\Arr::sort` gives. The callable's own summary does not have that
/// code.
pub(crate) fn runs_a_result(kind: &InstKind, callback: ValueId) -> bool {
    let InstKind::CoreCall { symbol, .. } = kind else {
        return false;
    };
    let member = symbol.strip_suffix("_owned").unwrap_or(symbol);
    !STORES_RESULTS.contains(&member) && gives_an_object(kind, callback)
}

/// Whether a value of representation `ty` may be an object or hold one. An
/// array counts unless it is `plain`. A value whose type is not known counts.
///
/// [`Ty::ClassDesc`] counts too, and that is needed: a member that takes a
/// class builds instances of it, so it runs their constructors.
/// `Core\Arr::shapeAs` never parks ([`NEVER_PARKS`]), so this argument is the
/// one thing that says it may run any code.
pub(crate) fn may_be_an_object(ty: Option<&Ty>, plain: bool) -> bool {
    match ty {
        Some(Ty::Array) => !plain,
        Some(
            Ty::Bool
            | Ty::Int
            | Ty::Uint
            | Ty::Float
            | Ty::Decimal
            | Ty::Null
            | Ty::Str
            | Ty::Bytes
            | Ty::Enum(_),
        ) => false,
        _ => true,
    }
}

/// One function's summary taken apart: what its own instructions read and write, and the name
/// of each body it calls, whose summary the fixed point joins in.
///
/// A function's summary is `own` joined with each callee's summary, and with
/// [`Summaries::finallys`] where it releases. It is [`Summary::ANYTHING`] when a callee is not
/// in the program. That is the same summary [`Summaries::of_inst`] gives
/// instruction by instruction. A stub ([`crate::ir::Stub`]) carries the one its function had, so
/// it takes part in the fixed point with no instruction held.
///
/// **What it spends:** per stub, its own slots and its callees' names in one exact string,
/// held with the stub.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Own {
    /// What the function's instructions read and write, with no callee joined. Every slot when
    /// one of them may park or runs code no callee names.
    pub(crate) own: Summary,
    /// The name of each body a call or a callback reaches, each once, in first-use order.
    pub(crate) callees: Callees,
    /// Whether one of its instructions may release a value ([`may_release`]).
    pub(crate) releases: bool,
}

/// The names of a function's callees, each ended by a NUL, in one string of exactly their
/// length. A function with no callee holds an empty string and allocates nothing.
///
/// [`Own::of`] gathers the names in its thread's scratch string ([`CALLEE_SCRATCH`]) and
/// copies them once, so a function makes one allocation for its callees. A list made one per
/// callee, and more as it grew. A name never holds a NUL: it is a `Class::method` label.
///
/// **What it spends:** per thread that takes effect parts, the scratch string's room for the
/// largest function's callee names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Callees(Box<str>);

thread_local! {
    /// The string [`Own::of`] gathers a function's callee names in.
    static CALLEE_SCRATCH: std::cell::RefCell<String> =
        const { std::cell::RefCell::new(String::new()) };
}

/// Frees the thread's callee buffer.
pub(crate) fn free_spares() {
    CALLEE_SCRATCH.take();
}

impl Callees {
    /// Each name, in first-use order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.split_terminator('\0')
    }

    /// The list of `names`, each once, in the order given.
    pub(crate) fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut text = String::new();
        for name in names {
            add_callee(&mut text, name, "");
        }
        Self(text.into_boxed_str())
    }
}

/// Adds `head` followed by `tail` to the NUL-ended names in `text`, unless that name is there
/// already. The name is compared in its two parts, so a repeat builds nothing.
fn add_callee(text: &mut String, head: &str, tail: &str) {
    debug_assert!(!head.contains('\0') && !tail.contains('\0'));
    let known = text
        .split_terminator('\0')
        .any(|known| known.strip_prefix(head).is_some_and(|rest| rest == tail));
    if !known {
        text.push_str(head);
        text.push_str(tail);
        text.push('\0');
    }
}

impl Own {
    /// `f`'s parts: its stub's record, or a walk of its instructions. The value types and the
    /// definitions are built at the first instruction that runs its callables, and the callee
    /// names are copied once, into one exact string.
    pub(crate) fn of(f: &Function) -> Self {
        if let Some(stub) = &f.stub {
            return stub.effects.clone();
        }
        CALLEE_SCRATCH.with(|scratch| {
            let mut names = scratch.take();
            names.clear();
            let mut own = Self::walk(f, &mut names);
            if f.debug_slots.is_some() {
                own = Summary::ANYTHING;
            }
            let parts = Self {
                own,
                callees: Callees(Box::from(names.as_str())),
                releases: f
                    .blocks
                    .iter()
                    .flat_map(|block| &block.insts)
                    .any(|inst| may_release(&inst.kind)),
            };
            names.clear();
            *scratch.borrow_mut() = names;
            parts
        })
    }

    /// What `f`'s own instructions read and write. Each callee's name is added to `names`.
    fn walk(f: &Function, names: &mut String) -> Summary {
        type Looked<'f> = (
            crate::pool::PooledMap<ValueId, Ty>,
            FxHashMap<ValueId, &'f InstKind>,
        );
        let mut looked: Option<Looked<'_>> = None;
        let mut own = Summary::default();
        for inst in f.blocks.iter().flat_map(|block| &block.insts) {
            let kind = &inst.kind;
            if may_park(kind) {
                own = Summary::ANYTHING;
                continue;
            }
            let effects = kind.effects();
            match effects.user_code {
                UserCode::No => {
                    own.quiet_reads.add(effects.reads);
                    own.quiet_writes.add(effects.writes);
                }
                UserCode::Yes => match callee(kind) {
                    Some(name) => add_callee(names, name, ""),
                    None if reports_an_error(kind) => own.reports = true,
                    None => own = Summary::ANYTHING,
                },
                UserCode::ItsCallables => {
                    own.quiet_reads.add(effects.reads);
                    own.quiet_writes.add(effects.writes);
                    let (tys, defs) = looked.get_or_insert_with(|| (types(f), definitions(f)));
                    for v in object_operands(kind, tys) {
                        match defs.get(&v).and_then(|kind| callback_class(kind)) {
                            Some(class) if !runs_a_result(kind, v) => {
                                add_callee(names, class, "::invoke");
                            }
                            _ => own = Summary::ANYTHING,
                        }
                    }
                }
            }
        }
        own
    }

    /// Joins into `summary` what these parts make with each callee's summary as it stands, and
    /// returns whether it grew. `summary` is the function's own summary of the last round, or
    /// empty, so a function that calls itself reads nothing it does not already have.
    fn grow(&self, summary: &mut Summary, summaries: &Summaries<'_>) -> bool {
        let mut grew = summary.join(&self.own);
        if self.releases {
            grew |= summary.join(&summaries.finallys);
        }
        for name in self.callees.iter() {
            if *summary == Summary::ANYTHING {
                break;
            }
            match summaries.get(name) {
                Some(callee) => grew |= summary.join(callee),
                None => {
                    grew |= *summary != Summary::ANYTHING;
                    *summary = Summary::ANYTHING;
                    break;
                }
            }
        }
        grew
    }
}
