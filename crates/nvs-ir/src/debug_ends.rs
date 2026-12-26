//! Ends each debug slot before its variable's last reference goes
//! (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
//!
//! [`InstKind::DebugLocals`] copies every variable into its slot at a
//! statement and takes no reference. A debugger reads the slots of every
//! caller at a stop, and a stop can come before the caller's next statement:
//! in a function it calls, in a loop's condition, or in a `finally` that a
//! release runs. By then a call may have taken the variable's only reference,
//! or the end of a scope may have released it, and the slot would name freed
//! memory. This pass puts an [`InstKind::DebugUnset`] just before the
//! instruction that gives up the last reference the frame has, so the slot is
//! never read after it.
//!
//! # How it counts
//!
//! It runs after the ownership pass, on the final retains and releases. For
//! each slot it follows the values that name the slot's object, and how many
//! references to it the frame has at least:
//!
//! - A [`InstKind::DebugLocals`] starts every slot again. Each listed name has
//!   one reference, because every binding of the lowering owns one.
//! - A [`InstKind::Retain`] adds one, where the value names the slot's object
//!   on every path.
//! - An instruction that takes a reference ([`takes`]) removes one, where the
//!   value names the slot's object on any path.
//! - A [`InstKind::Tag`], [`InstKind::Untag`] or [`InstKind::Reinterpret`]
//!   names the object of its operand, and a phi the one of its incoming value.
//!   So does a helper call that returns its argument's own reference
//!   ([`Helper::returns_its_argument`]).
//!
//! At a join the lowest count stands. So a wrong guess can only end a slot
//! early, and the debugger then shows the variable with no value until the
//! next statement. It never leaves a slot that names a freed value.
//!
//! **What it spends:** one walk per function while a debugged program
//! compiles, and one store per ended slot when it runs. No reference count
//! changes, so a debugged program copies and frees where a normal one does. A
//! program compiled without the switch has no slot, and the pass skips it.

use rustc_hash::FxHashMap;

use crate::ids::{BlockId, ValueId};
use crate::ir::{Function, Helper, Inst, InstKind, Terminator};
use crate::ty::Ty;

/// The most references a slot's count goes to. A higher count is cut to it,
/// which can only end a slot early.
const MOST: u8 = 8;

/// What is known of one slot that has a value.
#[derive(Clone, PartialEq, Eq)]
struct Held {
    /// The values that name the slot's object on every path.
    must: Vec<ValueId>,
    /// The values that name it on some path. It has every one of `must`.
    may: Vec<ValueId>,
    /// How many references to it the frame has at least.
    count: u8,
}

/// Every slot of the function, by index. `None` is a slot that is unset, or
/// that has a value with no reference count.
type State = Vec<Option<Held>>;

/// Puts every [`InstKind::DebugUnset`] into `f`, which has none yet. A
/// function with no debug slot is unchanged.
pub(crate) fn run(f: &mut Function) {
    let slots = f.debug_slots.as_ref().map_or(0, Vec::len);
    if slots == 0 || f.is_stub() || f.blocks.is_empty() {
        return;
    }
    let values = Values::of(f);
    let index = crate::pool::block_index(f);
    let at = |id: BlockId| index[&id.index()];

    let mut entries: Vec<Option<State>> = vec![None; f.blocks.len()];
    entries[0] = Some(vec![None; slots]);
    let mut work = vec![0];
    while let Some(b) = work.pop() {
        let Some(mut state) = entries[b].clone() else {
            continue;
        };
        let block = &f.blocks[b];
        let mut flow = |to: BlockId, state: &State| {
            let to = at(to);
            let next = values.enter(state, block.id, &f.blocks[to].insts);
            let changed = match &mut entries[to] {
                Some(known) => join(known, next),
                unknown => {
                    *unknown = Some(next);
                    true
                }
            };
            if changed && !work.contains(&to) {
                work.push(to);
            }
        };
        for inst in &block.insts {
            values.step(&mut state, inst, |_| {});
            if let Some(landing) = inst.on_error {
                flow(landing, &state);
            }
        }
        values.leave(&mut state, &block.term, |_| {});
        for target in block.term.targets() {
            flow(target, &state);
        }
    }

    let terms: Vec<Terminator> = f.blocks.iter().map(|block| block.term.clone()).collect();
    f.rewrite_insts(0, |b, old, insts| {
        let Some(state) = &mut entries[b] else {
            insts.extend(old);
            return;
        };
        for inst in old {
            let mut ended = Vec::new();
            values.step(state, &inst, |slot| ended.push(slot));
            insts.extend(unset(ended));
            insts.push(inst);
        }
        let mut ended = Vec::new();
        values.leave(state, &terms[b], |slot| ended.push(slot));
        insts.extend(unset(ended));
    });
}

/// The instruction that ends `slots`, or `None` for an empty list.
fn unset(slots: Vec<u32>) -> Option<Inst> {
    (!slots.is_empty()).then(|| Inst {
        result: None,
        ty: None,
        kind: InstKind::DebugUnset(slots),
        on_error: None,
        raise_site: None,
    })
}

/// Adds what one more path into a block knows to `known`, and returns whether
/// that changed it. A slot unset on one path keeps what the other knows, and
/// ending it twice does no harm.
fn join(known: &mut State, next: State) -> bool {
    let mut changed = false;
    for (known, next) in known.iter_mut().zip(next) {
        let Some(next) = next else {
            continue;
        };
        let Some(held) = known else {
            *known = Some(next);
            changed = true;
            continue;
        };
        let names = held.must.len();
        held.must.retain(|v| next.must.contains(v));
        changed |= held.must.len() != names;
        for v in next.may {
            if !held.may.contains(&v) {
                held.may.push(v);
                changed = true;
            }
        }
        if next.count < held.count {
            held.count = next.count;
            changed = true;
        }
    }
    changed
}

/// What the walk needs to know of the function's values.
struct Values {
    /// The operand of each value that is only another view of it.
    view_of: FxHashMap<ValueId, ValueId>,
    /// The representation of each value.
    tys: FxHashMap<ValueId, Ty>,
}

impl Values {
    fn of(f: &Function) -> Self {
        let mut values = Self {
            view_of: FxHashMap::default(),
            tys: FxHashMap::default(),
        };
        for inst in f.blocks.iter().flat_map(|block| &block.insts) {
            let Some(result) = inst.result else {
                continue;
            };
            if let Some(ty) = inst.ty {
                values.tys.insert(result, ty);
            }
            let operand = match &inst.kind {
                InstKind::Tag { operand }
                | InstKind::Untag { operand }
                | InstKind::Reinterpret { operand } => Some(*operand),
                InstKind::HelperCall { helper, args } if helper.returns_its_argument() => {
                    args.first().copied()
                }
                _ => None,
            };
            if let Some(operand) = operand {
                values.view_of.insert(result, operand);
            }
        }
        values
    }

    /// The value whose reference `v` is a view of, which is `v` itself where
    /// it is no view.
    fn root(&self, mut v: ValueId) -> ValueId {
        while let Some(&operand) = self.view_of.get(&v) {
            v = operand;
        }
        v
    }

    /// Whether `v` can name an object with a reference count. A value whose
    /// type is not recorded counts as one that can.
    fn counted(&self, v: ValueId) -> bool {
        self.tys.get(&v).is_none_or(|ty| ty.is_refcounted())
    }

    /// Changes `state` as `inst` does, and gives each slot that has to end
    /// before `inst` runs to `end`.
    fn step(&self, state: &mut State, inst: &Inst, mut end: impl FnMut(u32)) {
        match &inst.kind {
            InstKind::DebugLocals(stores) => {
                state.fill(None);
                for &(slot, v) in stores.iter().filter(|&&(_, v)| self.counted(v)) {
                    let root = self.root(v);
                    let names = stores.iter().filter(|(_, v)| self.root(*v) == root).count();
                    if let Some(held) = state.get_mut(slot as usize) {
                        *held = Some(Held {
                            must: vec![root],
                            may: vec![root],
                            count: u8::try_from(names).unwrap_or(MOST).min(MOST),
                        });
                    }
                }
            }
            InstKind::DebugUnset(slots) => {
                for &slot in slots {
                    if let Some(held) = state.get_mut(slot as usize) {
                        *held = None;
                    }
                }
            }
            InstKind::Retain { operand } => {
                let root = self.root(*operand);
                for held in state.iter_mut().flatten() {
                    if held.must.contains(&root) {
                        held.count = held.count.saturating_add(1).min(MOST);
                    }
                }
            }
            kind => takes(kind, |v| self.take(state, v, &mut end)),
        }
        // A loop defines the value again, and it then names another object.
        // `enter` does this for a phi.
        if let Some(result) = inst.result
            && !matches!(inst.kind, InstKind::Phi { .. })
        {
            for held in state.iter_mut().flatten() {
                held.must.retain(|v| *v != result);
                held.may.retain(|v| *v != result);
            }
        }
    }

    /// [`Self::step`] for the end of a block. A `return` gives its value to
    /// the caller, and the frame runs nothing after it, so it ends no slot.
    fn leave(&self, state: &mut State, term: &Terminator, mut end: impl FnMut(u32)) {
        if let Terminator::Throw { value, .. } = term {
            self.take(state, *value, &mut end);
        }
    }

    /// Removes one reference to the object `v` names.
    fn take(&self, state: &mut State, v: ValueId, end: &mut impl FnMut(u32)) {
        let root = self.root(v);
        for (slot, known) in (0u32..).zip(state.iter_mut()) {
            let Some(held) = known else {
                continue;
            };
            if !held.may.contains(&root) {
                continue;
            }
            held.count = held.count.saturating_sub(1);
            if held.count == 0 {
                *known = None;
                end(slot);
            }
        }
    }

    /// `state` on the edge from block `from` into the block with `insts`,
    /// whose phis name what they get on that edge.
    fn enter<'a>(
        &self,
        state: &State,
        from: BlockId,
        insts: impl IntoIterator<Item = &'a Inst>,
    ) -> State {
        let phis: Vec<(ValueId, Option<ValueId>)> = insts
            .into_iter()
            .filter_map(|inst| match (&inst.kind, inst.result) {
                (InstKind::Phi { incoming }, Some(result)) => {
                    let value = incoming.iter().find(|&&(pred, _)| pred == from);
                    Some((result, value.map(|&(_, v)| self.root(v))))
                }
                _ => None,
            })
            .collect();
        let mut next = state.clone();
        for held in next.iter_mut().flatten() {
            for names in [&mut held.must, &mut held.may] {
                // Every phi reads its value before any of them is defined.
                let named: Vec<ValueId> = phis
                    .iter()
                    .filter(|(_, v)| v.is_some_and(|v| names.contains(&v)))
                    .map(|&(phi, _)| phi)
                    .collect();
                names.retain(|v| phis.iter().all(|(phi, _)| phi != v));
                names.extend(named);
            }
        }
        next
    }
}

/// Calls `f` with each operand whose reference `kind` takes, once per
/// reference. One exhaustive `match`, as [`InstKind::effects`] is, so a new
/// kind has to say what it takes. An operand that is taken only when the
/// instruction succeeds is listed too.
///
/// A row that lists too much ends a slot early. One that lists too little
/// leaves a slot that names a freed value, so an operand is left out only
/// where the variant's documentation says that it is borrowed.
fn takes(kind: &InstKind, mut f: impl FnMut(ValueId)) {
    match kind {
        InstKind::Release { operand } => f(*operand),
        InstKind::Call { receiver, args, .. } | InstKind::CallVirtual { receiver, args, .. } => {
            receiver.iter().chain(args.iter()).copied().for_each(f);
        }
        InstKind::New { args, .. } | InstKind::NewDynamic { args, .. } => {
            args.iter().copied().for_each(f);
        }
        // An owning entry takes its subject alone, and every other argument of
        // a `Core` member is borrowed. An entry that is not owning takes
        // nothing.
        InstKind::CoreCall {
            symbol,
            args,
            subject: Some(subject),
            ..
        } if symbol.ends_with("_owned") => {
            args.get(*subject as usize).copied().into_iter().for_each(f);
        }
        InstKind::HelperCall { helper, args } => {
            let taken: &[usize] = match helper {
                Helper::ArrayWriteThrough | Helper::ArrayInoutWrite => &[0, 3],
                Helper::ArrayStrAppendThrough
                | Helper::ArrayUnsetThrough
                | Helper::CloneOperandNotAnObject => &[0],
                _ => &[],
            };
            taken
                .iter()
                .filter_map(|&at| args.get(at).copied())
                .for_each(f);
        }
        InstKind::StrAppend { target, .. } => f(*target),
        // It takes its first piece only where that is a string. Any other
        // piece has no reference count.
        InstKind::Concat { pieces } => pieces.first().map(|p| p.value).into_iter().for_each(f),
        InstKind::FieldSet { value, .. }
        | InstKind::StaticSet { value, .. }
        | InstKind::RefStore { value, .. }
        | InstKind::RefSlot { init: value } => f(*value),
        InstKind::ArrayNew { entries } => entries.iter().for_each(|&(_, value)| f(value)),
        InstKind::ArraySet {
            array, key, value, ..
        } => [*array, *key, *value].into_iter().for_each(f),
        InstKind::ArrayAppend { array, value } => [*array, *value].into_iter().for_each(f),
        InstKind::ArraySole { array } | InstKind::ArrayUnset { array, .. } => f(*array),
        InstKind::ArraySpread {
            array,
            subject,
            owned,
        } => {
            f(*array);
            if *owned {
                f(*subject);
            }
        }
        InstKind::StmtMarker(..)
        | InstKind::DebugLocals(..)
        | InstKind::DebugUnset(..)
        | InstKind::Safepoint
        | InstKind::DeprecationCheck { .. }
        | InstKind::Revoke { .. }
        | InstKind::IsRevoked { .. }
        | InstKind::CheckRevoked { .. }
        | InstKind::MutantOn(..)
        | InstKind::ConstBool(..)
        | InstKind::ConstInt(..)
        | InstKind::ConstUint(..)
        | InstKind::ConstFloat(..)
        | InstKind::ConstDecimal { .. }
        | InstKind::ConstNull
        | InstKind::ConstUnset
        | InstKind::ConstStr(..)
        | InstKind::ConstArray { .. }
        | InstKind::ConstBytes(..)
        | InstKind::ConstMarkup(..)
        | InstKind::ConstDuration(..)
        | InstKind::ConstZone(..)
        | InstKind::Param(..)
        | InstKind::BinOp { .. }
        | InstKind::UnOp { .. }
        | InstKind::Phi { .. }
        | InstKind::ClassDescConst { .. }
        | InstKind::ShapeCodecConst { .. }
        | InstKind::SourceConst { .. }
        | InstKind::PreparedConst { .. }
        | InstKind::QuerySiteConst { .. }
        | InstKind::ClassDescOf { .. }
        | InstKind::ClassDescIn { .. }
        | InstKind::FieldGet { .. }
        | InstKind::FieldTake { .. }
        | InstKind::LendPoison { .. }
        | InstKind::ReleaseHold { .. }
        | InstKind::LendHold
        | InstKind::CopyCount { .. }
        | InstKind::FieldIsInit { .. }
        | InstKind::FieldSlot { .. }
        | InstKind::StaticGet { .. }
        | InstKind::SlotGet { .. }
        | InstKind::SlotProbe { .. }
        // The runtime retains what a write by name or by key stores.
        | InstKind::SlotSet { .. }
        | InstKind::KeyGet { .. }
        | InstKind::KeySet { .. }
        | InstKind::ClassTest { .. }
        | InstKind::TakeThrown
        | InstKind::SeedRaiseSite
        | InstKind::Retain { .. }
        | InstKind::RefLoad { .. }
        | InstKind::Clone { .. }
        | InstKind::Reinterpret { .. }
        | InstKind::Tag { .. }
        | InstKind::Untag { .. }
        | InstKind::IsNull { .. }
        | InstKind::TagIs { .. }
        | InstKind::ArrayGet { .. }
        | InstKind::ArrayHasKey { .. }
        | InstKind::ArrayNextSlot { .. }
        | InstKind::ArrayKeyAt { .. }
        | InstKind::ArrayValueAt { .. }
        | InstKind::CoreCall { .. }
        | InstKind::ExtensionCall { .. } => {}
    }
}
