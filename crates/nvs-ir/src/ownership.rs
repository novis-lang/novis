//! The ownership pass: it decides every move from the lowered IR, after
//! lowering and before code generation (`rule:types/a-replaced-value-is-changed-in-place`).
//!
//! The lowering decides nothing about moves. It emits a plain retain for every
//! argument a callee owns that another holder still has, and a plain release
//! wherever a holder's reference ends. This pass then reads each call and asks
//! one question of the IR: is the reference the call could take released on
//! every path after the call, exactly once, and read by nothing else? Where it
//! is, the call takes that reference, and the retain and those releases go.
//! The callee then holds the only reference, so its change is in place when
//! nothing else shares the value.
//!
//! # The two kinds of call
//!
//! - **A Novis callee** ([`InstKind::Call`], [`InstKind::CallVirtual`]) owns
//!   each argument on every path, its error exit included. The pass removes
//!   the [`InstKind::Retain`] the lowering put just before the call, and every
//!   release of the value on the paths from the call, the error edge
//!   included.
//! - **An owning `Core` member** ([`InstKind::CoreCall`]) takes its subject's
//!   reference only when it succeeds, and leaves it with the caller on an
//!   error (`nvs_runtime::owned`). The pass switches the call to the member's
//!   owning entry (`nvs_stdlib::owning_entry`), and removes the releases on
//!   the paths from the call's normal exit. The error edge keeps its releases.
//!   The switch is made only where [`InstKind::CoreCall::subject`] equals the
//!   entry's own slot, so a wrong slot can only miss a move.
//!
//! # The check
//!
//! A forward walk from the call follows every edge, error edges, loop back
//! edges and a generator's resume included, because they are all edges of
//! the IR. It fails, and the call keeps borrowing or keeps its retain, when a
//! path from the call:
//!
//! - reads the value in any way except one [`InstKind::Release`], a phi on
//!   that path's edge included;
//! - releases it twice, so a second holder had a reference of its own;
//! - leaves the function without releasing it, so a slot or a caller still
//!   holds that reference.
//!
//! Each release it found must also be unreachable from the function's entry
//! without passing the call, or another path would lose its release.
//!
//! # Two more decisions
//!
//! - **A reference nobody needs is released at the last use that needs
//!   one.** Where every path from a candidate call releases the value twice
//!   or more, and reads it no other way, the first release on each path moves
//!   to just before the call. The other holder's reference still covers the
//!   call, and the move check then sees one release.
//! - **A by-value `foreach` whose body writes only its own entry holds no
//!   reference of its own.** The lowering records each such loop in
//!   [`Function::own_entry_loops`], and `drop_loop_reference` makes the walk
//!   read the variable's current array and drops the loop's retain.
//! - **A join and a literal's first spread take what they open with.** A
//!   [`InstKind::Concat`] of strings always consumes its first piece, so a
//!   local it opens with moves in as into a Novis callee: `$s = $s . $x` and
//!   `$s = "{$s}x"` write into `$s`'s buffer. A literal's first
//!   [`InstKind::ArraySpread`] into its empty array is switched to `owned`
//!   where its local subject moves, as an owning `Core` call is switched to
//!   its owning entry, and it leaves the subject with the caller on an error.
//!   A slot is not lent to a spread: an item after it can fail, and its
//!   landing would free the array the slot still names.
//!
//! # The lend
//!
//! `slot = M(slot, …)` with an owning `Core` member `M`, where the slot is a
//! plain property, a static property or a property reached through plain
//! properties, gives `M` the slot's own reference. The call switches to the
//! owning entry, and the store's second read of the old value and its release
//! go. `Lend::of` reads each instruction's [`InstKind::effects`] between the
//! slot's read and its store, never the source: nothing there may run user
//! code, write a slot on the chain or read the lent slot again. A callback the
//! member runs is allowed when it is an anonymous function whose effect
//! summary ([`crate::effects`]) writes none of those slots, because a member runs
//! its callbacks before it changes anything. A hook, a guard and an observer
//! are calls, so a slot that has one is never lent.
//!
//! `slot .= e` and `slot = slot . e` are the same lend. Their
//! [`InstKind::StrAppend`] and [`InstKind::Concat`] always consume the
//! target ([`InstKind::consumes`]), so the lend switches no symbol and
//! removes the retain the lowering put before it.
//!
//! An element write, an element `.=` and an element `unset` whose root is
//! such a slot are the same lend, one level and nested. The instruction that
//! consumes the root is the write, the removal, the nested helper call, or
//! the last store of a nested `unset`'s climb. A nested `unset` reads rows
//! from the root before that store. Such a read borrows the root, and is
//! allowed where its row is read only before the store.
//!
//! An element of an array such a slot holds, `slot[k] = M(slot[k], …)` with
//! the same `string` or `int` key, is lent the same way. The array must be
//! the entry's only holder, so the pass makes it sole right after the
//! slot's read ([`InstKind::ArraySole`]) and stores it back, and the write
//! puts the result over the entry without releasing the old value, which
//! the call took ([`InstKind::ArraySet`]'s `lent`). An array a local owns,
//! `$a[k] = M($a[k], …)`, is lent the same way: it is made sole just before
//! the element's read, and the write and the error landings between take the
//! sole array in the local's place, so nothing may read the local between
//! the two. **What it spends:** a shared array is copied at the read, where
//! the write would have copied it.
//!
//! `slot = f(slot, …)` with a known Novis callee `f` is the same lend, made
//! after every function's own moves ([`lend_to_callees`]). The callee must
//! write no slot on the chain by its effect summary. The call is pointed at
//! the callee's lent body for that parameter (`lent::body`), which leaves the
//! slot's value with the caller on every error exit and copies only at a
//! change after which a failure or a read of the slot is reachable.
//!
//! A local whose move into a known Novis callee was refused only because the
//! call's error edge reads it, as inside a `try` whose `catch` reads it, is
//! lent the same way ([`lend_local`]). The call takes the local's reference
//! with no retain, the releases on its normal paths go, and the error edge
//! keeps the local's value and its releases.
//!
//! An element write or `unset` that is lent its slot releases the old element
//! while the slot names an array the write owns. That release can run the
//! `finally` of a generator, which could replace the slot. So the pass puts an
//! [`InstKind::ReleaseHold`] around such a write, and the `finally` runs where
//! the old array's release was, after the store. A release of any other value
//! between the slot's read and its store refuses the lend where it can run a
//! `finally`, because holding that one back would change the program's order.
//!
//! A poll inside a lent call could give the core to another task of the
//! request, and that task could replace the slot and free the lent value. No
//! effect summary names a sibling's code, because every function polls. So the
//! pass puts an [`InstKind::LendHold`] just before each call that is lent a
//! value a slot still names and that may poll ([`Lent::polls`]), and the task
//! keeps its core until the call ends. Outside the call nothing between the
//! slot's read and its store may poll or wait ([`Lend::quiet`]).
//!
//! A lent property is poisoned in a debug build ([`InstKind::LendPoison`]):
//! from just after its read to just before the call, where nothing in that
//! window can fail, and from the call's normal exit to the store. A compiled
//! read that finds the poison stops the request and names its statement, so
//! a wrong effect decision fails the debug suite at once. The call itself is
//! not covered, because a callback and a lent body may read the old value.
//! `NOVIS_LEND_IGNORE_EFFECTS` makes a debug build lend with no regard to
//! effects, which is how the trap's own test reaches it.
//!
//! **What it spends:** while compiling, one walk per candidate call over the
//! code after it, and the effect summaries [`crate::effects`] solves. At run
//! time the program makes one retain and one release fewer for each move and
//! each lend. Each copy the pass keeps of an `array`, a `string` or `bytes`
//! whose call or change gives the same type is counted
//! ([`InstKind::CopyCount`]): one runtime call each time that site runs,
//! which tests one context field unless the request is recorded.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::copies::{KeptCopy, Reason};
use crate::effects::{
    OwnedSlot, Summaries, Summary, callback, gives_an_object, may_park, object_operands, own,
    runs_a_result, takes_an_object, types,
};
use crate::ids::ValueId;
use crate::ir::{Function, Helper, Inst, InstKind, Slot, Terminator, UserCode};
use crate::ty::Ty;

#[cfg(any(test, debug_assertions))]
mod borrows;
mod lent;

#[cfg(any(test, debug_assertions))]
pub use borrows::{Refusal, verify as verify_borrows};

/// Decides every move and every lend in `functions`, appends the lent body
/// of each function and parameter a call lends a slot to, and returns every
/// copy it keeps ([`crate::copies`]). Each copy it can count gets an
/// [`InstKind::CopyCount`] with its row's id (`count_copies`).
///
/// In a test or debug build it then runs the borrow verifier
/// ([`verify_borrows`]) on every function, and panics with the first
/// refusal.
///
/// It also returns, by position, the parts of each function's effect summary as it read them,
/// the summary it solved, each function's copy rows and the callees it lends to, so a function
/// a later reload does not lower again keeps them on its stub ([`crate::ir::Program::stub`]).
///
/// **A stub** ([`crate::ir::Stub`]) is not decided again: its rows go into the list at its
/// position, and its copy sites are numbered with their new ids. `lent` is the stubs of the
/// lent bodies the last link kept, which go after every body this link builds. `rebuilt` is,
/// while a stub is in the program, the functions lowered now that no stub calls
/// ([`crate::lower::reuse::rebuilt`]). A lowered function may lend to one of those, because
/// its lent body is built from IR this link has, with the slots of every caller. A lowered
/// function that lends to any other callee gives `None`, and the program is lowered again
/// whole.
pub(crate) fn run(
    functions: &mut Vec<Function>,
    lent: Vec<Function>,
    rebuilt: Option<&FxHashSet<std::sync::Arc<str>>>,
) -> Option<Owned> {
    let parts: Vec<crate::effects::Own> = functions.iter().map(crate::effects::Own::of).collect();
    // The functions are edited while the summaries are read, so the summaries borrow a list of
    // their names. Each is the function's own shared string, so the list copies no text.
    let names: Vec<std::sync::Arc<str>> = functions.iter().map(|f| f.name.clone()).collect();
    let named: Vec<(&str, &crate::effects::Own)> = names.iter().map(|n| &**n).zip(&parts).collect();
    let summaries = Summaries::of_named(&named);
    let ignore = ignore_effects();
    let mut refused: Vec<(usize, Decided, KeptCopy)> = Vec::new();
    for (at, f) in functions.iter_mut().enumerate() {
        if let Some(stub) = &f.stub {
            refused.extend(
                stub.linked
                    .copies
                    .iter()
                    .map(|&(id, copy)| (at, Decided::Kept(id), copy)),
            );
            continue;
        }
        refused.extend(
            run_function(f, &summaries, ignore)
                .into_iter()
                .map(|(value, copy, count)| (at, Decided::Now(value, count), copy)),
        );
    }
    let (lent_values, lent_rows, lent_from, mut lent_to) =
        lend_to_callees(functions, &summaries, ignore, rebuilt)?;
    let mut owners: Vec<usize> = Vec::new();
    let mut kept_ids: Vec<Option<u32>> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    for (at, decided, copy) in refused {
        match decided {
            Decided::Now(value, _) if lent_values.contains(&(at, value)) => continue,
            Decided::Now(_, count) => {
                rows.push((copy, count.map(|count| (at, count))));
                kept_ids.push(None);
            }
            Decided::Kept(id) => {
                rows.push((copy, None));
                kept_ids.push(Some(id));
            }
        }
        owners.push(at);
    }
    for (at, copy, count) in lent_rows {
        rows.push((copy, count.map(|count| (at, count))));
        kept_ids.push(None);
        owners.push(at);
    }
    let lent_callees = lent_from.1;
    let lent_from = lent_from.0.min(functions.len());
    for body in lent {
        let at = functions.len();
        if let Some(stub) = &body.stub {
            for &(id, copy) in &stub.linked.copies {
                rows.push((copy, None));
                kept_ids.push(Some(id));
                owners.push(at);
            }
        }
        functions.push(body);
    }
    count_copies(functions, &rows);
    // Each stub's copy sites named the ids of its last link, and take this one's. A stub whose
    // ids did not move keeps its shared record.
    let mut renumbered: FxHashMap<(usize, u32), u32> = FxHashMap::default();
    let mut by_function: Vec<Vec<(u32, KeptCopy)>> = vec![Vec::new(); functions.len()];
    for (index, ((copy, _), (owner, kept))) in
        rows.iter().zip(owners.iter().zip(&kept_ids)).enumerate()
    {
        let id = u32::try_from(index + 1).ok()?;
        if let Some(old) = kept {
            renumbered.insert((*owner, *old), id);
        }
        by_function.get_mut(*owner)?.push((id, *copy));
    }
    for (at, f) in functions.iter_mut().enumerate() {
        let Some(stub) = f.stub.as_ref() else {
            continue;
        };
        let mut moved = false;
        for site in &stub.copy_sites {
            moved |= *renumbered.get(&(at, *site))? != *site;
        }
        if moved && let Some(stub) = f.stub_mut() {
            for site in &mut stub.copy_sites {
                *site = *renumbered.get(&(at, *site))?;
            }
        }
    }
    #[cfg(any(test, debug_assertions))]
    for f in functions.iter().filter(|f| !f.is_stub()) {
        if let Err(refusal) = verify_borrows(f) {
            panic!("the borrow verifier refused a function: {refusal}");
        }
    }
    let solved = functions
        .iter()
        .enumerate()
        .map(|(at, f)| {
            if at >= lent_from {
                crate::effects::Summary::default()
            } else {
                summaries.get(&f.name).cloned().unwrap_or_default()
            }
        })
        .collect::<Vec<_>>();
    let linked = by_function
        .into_iter()
        .zip(solved)
        .enumerate()
        .map(|(at, (copies, summary))| crate::ir::Linked {
            copies,
            forms: Vec::new(),
            form_reads: Vec::new(),
            summary,
            lent_to: lent_to.remove(&at).unwrap_or_else(|| {
                functions[at]
                    .stub
                    .as_ref()
                    .map_or_else(Vec::new, |stub| stub.linked.lent_to.clone())
            }),
        })
        .collect();
    Some(Owned {
        copies: rows.into_iter().map(|(copy, _)| copy).collect(),
        effects: parts,
        linked,
        lent_from,
        lent_callees,
    })
}

/// What [`run`] decided, beside the instructions it changed.
pub(crate) struct Owned {
    /// Every copy it keeps, in id order.
    pub(crate) copies: Vec<KeptCopy>,
    /// The parts of each function's effect summary as it read them, by position.
    pub(crate) effects: Vec<crate::effects::Own>,
    /// What it decided for each function, by position, with no form rows.
    pub(crate) linked: Vec<crate::ir::Linked>,
    /// The position of the first lent body.
    pub(crate) lent_from: usize,
    /// The callee of each lent body that this run built, in order. A lent body kept from the
    /// last link is not in it.
    pub(crate) lent_callees: Vec<String>,
}

/// How one copy row was decided: now, on the value and with its count, or by the last link,
/// under its id there.
enum Decided {
    Now(ValueId, Option<Count>),
    Kept(u32),
}

/// One row of [`run`]'s list, with the function's index and the [`Count`]
/// where the copy can be counted.
type Row = (KeptCopy, Option<(usize, Count)>);

/// One row a lent body keeps, with the [`Count`] where it can be counted.
type BodyRow = (KeptCopy, Option<Count>);

/// Where one kept copy is counted at run time: the value the copy is made
/// from, the value the call or change gives, and the type both have.
#[derive(Clone, Copy)]
struct Count {
    before: ValueId,
    after: ValueId,
    ty: Ty,
}

impl Count {
    /// The count for a copy of `before` that `after` gives, or `None` when
    /// there is no `after` or the two are not the same `array`, `string` or
    /// `bytes` type, so their lengths cannot be compared.
    fn of(tys: &FxHashMap<ValueId, Ty>, before: ValueId, after: Option<ValueId>) -> Option<Self> {
        let after = after?;
        let ty = *tys.get(&before)?;
        let counted = matches!(ty, Ty::Array | Ty::Str | Ty::Bytes);
        (counted && tys.get(&after) == Some(&ty)).then_some(Self { before, after, ty })
    }
}

/// Puts an [`InstKind::CopyCount`] right after the instruction whose result
/// is each counted row's `after`, in that row's function, with the row's id:
/// its index in `rows` plus one. A result is defined once, and the normal
/// path of an instruction with an error edge goes on in the same block, so
/// the count runs exactly when the call or change returned, and `after` is
/// alive there. `before` may be freed: a callee that replaces the slot it was
/// read from releases the last reference. So the count compares its address
/// and never reads it.
///
/// **What it spends:** one call per counted copy site that runs, in every
/// build. With counting off the call tests one context field and returns.
fn count_copies(functions: &mut [Function], rows: &[Row]) {
    let mut by_function: FxHashMap<usize, FxHashMap<ValueId, Vec<Inst>>> = FxHashMap::default();
    for (index, (_, count)) in rows.iter().enumerate() {
        let (Some((at, count)), Ok(site)) = (count, u32::try_from(index + 1)) else {
            continue;
        };
        by_function
            .entry(*at)
            .or_default()
            .entry(count.after)
            .or_default()
            .push(Inst {
                result: None,
                ty: None,
                kind: InstKind::CopyCount {
                    site,
                    ty: count.ty,
                    before: count.before,
                    after: count.after,
                },
                on_error: None,
                raise_site: None,
            });
    }
    for (at, mut counts) in by_function {
        let Some(f) = functions.get_mut(at) else {
            continue;
        };
        if counts.is_empty() {
            continue;
        }
        let added = counts.values().map(Vec::len).sum();
        f.rewrite_insts(added, |_, old, insts| {
            for inst in old {
                let placed = inst.result.and_then(|result| counts.remove(&result));
                insts.push(inst);
                insts.extend(placed.into_iter().flatten());
            }
        });
    }
}

/// The span of the statement the instruction at `(b, c)` belongs to: the
/// nearest [`InstKind::StmtMarker`] before it in its block.
fn stmt_at(f: &Function, (b, c): At) -> Option<(usize, nvs_diagnostics::Span)> {
    let insts = &f.blocks[b].insts;
    (0..=c.min(insts.len().checked_sub(1)?))
        .rev()
        .find_map(|i| match insts[i].kind {
            InstKind::StmtMarker(id) => Some((i, *f.stmt_spans.get(id.index() as usize)?)),
            _ => None,
        })
}

/// One call that may lend a slot to its known Novis callee: the caller's
/// index, the call, the callee's index and the lent parameter's index.
pub(crate) struct Site {
    pub(crate) caller: usize,
    call: At,
    pub(crate) callee: usize,
    pub(crate) param: usize,
    /// The argument it lends.
    pub(crate) value: ValueId,
    lent: Lent,
}

impl Site {
    /// The slot it lends, which its callee's lent body copies before a read of. `None` for a
    /// local.
    pub(crate) fn slot(&self) -> Option<&OwnedSlot> {
        self.lent.chain.first()
    }
}

/// Lends a slot to each call of a known Novis callee where
/// [`Lend::of_call`] allows it and the callee has a lent body for that
/// parameter ([`lent::body`]). The call is pointed at the lent body, and the
/// body is built once per function and parameter, after every function's
/// own moves, so it copies the callee as it runs.
///
/// Returns each caller's index and argument it lent, and the copies the lent
/// bodies keep, each with its body's index once the bodies are appended, the
/// index of the first body and the callee of each body.
///
/// A stub lends nothing here: its calls were retargeted by the link that
/// lowered it. While a stub is in the program, `rebuilt` names the callees a
/// lowered function may lend to: each is lowered now, so its body is built
/// from its IR, and no stub calls it, so every caller that lends it a slot is
/// lowered now too. A call that may lend to any other callee gives `None`,
/// because the body would need a stub's instructions or a stub's slots.
fn lend_to_callees(
    functions: &mut Vec<Function>,
    summaries: &Summaries<'_>,
    ignore: bool,
    rebuilt: Option<&FxHashSet<std::sync::Arc<str>>>,
) -> Option<LentBodies> {
    let by_name: FxHashMap<&str, usize> = functions
        .iter()
        .enumerate()
        .map(|(at, f)| (&*f.name, at))
        .collect();
    let mut sites = Vec::new();
    for (caller, f) in functions.iter().enumerate() {
        if f.is_stub() {
            continue;
        }
        sites.extend(sites_of(
            caller,
            f,
            |target| {
                let callee = *by_name.get(target)?;
                Some((callee, functions[callee].params.len()))
            },
            summaries,
            ignore,
        ));
    }
    if let Some(rebuilt) = rebuilt
        && sites
            .iter()
            .any(|site| !rebuilt.contains(&functions[site.callee].name))
    {
        return None;
    }
    // The slots each body is lent, so it copies before a read of any of them.
    let mut slots: FxHashMap<(usize, usize), FxHashSet<OwnedSlot>> = FxHashMap::default();
    for site in &sites {
        slots
            .entry((site.callee, site.param))
            .or_default()
            .extend(site.lent.chain.first().cloned());
    }
    let mut bodies: FxHashMap<(usize, usize), Option<std::sync::Arc<str>>> = FxHashMap::default();
    let mut built = Vec::new();
    let mut copies = Vec::new();
    let mut callees = Vec::new();
    let mut keys: Vec<_> = slots.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let body = lent::body(&functions[key.0], key.1, &slots[&key], summaries);
        bodies.insert(key, body.as_ref().map(|(f, _)| f.name.clone()));
        if let Some((body, kept)) = body {
            // Its index once `functions.extend(built)` below has run.
            let at = functions.len() + built.len();
            built.push(body);
            callees.push(functions[key.0].name.to_string());
            copies.extend(kept.into_iter().map(|(copy, count)| (at, copy, count)));
        }
    }
    let mut lent_values = FxHashSet::default();
    let mut lent_to: FxHashMap<usize, Vec<String>> = FxHashMap::default();
    let mut per_caller: FxHashMap<usize, Vec<(At, Lent, std::sync::Arc<str>)>> =
        FxHashMap::default();
    for site in sites {
        if let Some(Some(name)) = bodies.get(&(site.callee, site.param)) {
            lent_values.insert((site.caller, site.value));
            let to = lent_to.entry(site.caller).or_default();
            let callee = &*functions[site.callee].name;
            if !to.iter().any(|known| known == callee) {
                to.push(callee.to_owned());
            }
            per_caller
                .entry(site.caller)
                .or_default()
                .push((site.call, site.lent, name.clone()));
        }
    }
    for (caller, sites) in per_caller {
        let f = &mut functions[caller];
        let mut removed = FxHashSet::default();
        let mut held = FxHashSet::default();
        let mut before = FxHashMap::default();
        let mut after = FxHashMap::default();
        for ((b, c), lent, name) in sites {
            removed.extend(lent.gone);
            if lent.polls {
                held.insert((b, c));
            }
            if let Some(poison) = lent.poison {
                place_poison(f, (b, c), &poison, &mut before, &mut after);
            }
            f.edit_inst((b, c), |inst| {
                if let InstKind::Call { target, .. } = &mut inst.kind {
                    *target = name;
                }
            });
        }
        rebuild(f, &removed, before, after, &FxHashMap::default(), &held);
    }
    let from = functions.len();
    functions.extend(built);
    Some((lent_values, copies, (from, callees), lent_to))
}

/// Each call in `f`, the function at position `caller`, that may lend a slot or a local to its
/// known Novis callee, as [`lend_to_callees`] finds them. `callee_of` gives a call target's
/// position and parameter count, or `None` when the program has no such function. Reads `f`
/// after its own moves are decided ([`run_function`]).
pub(crate) fn sites_of(
    caller: usize,
    f: &Function,
    callee_of: impl Fn(&str) -> Option<(usize, usize)>,
    summaries: &Summaries<'_>,
    ignore: bool,
) -> Vec<Site> {
    let mut sites = Vec::new();
    let tys = types(f);
    let index = crate::pool::block_index(f);
    let entry = index[&f.entry.index()];
    let defs = defs_of(f);
    let removed = FxHashSet::default();
    let scratch = RefCell::default();
    let lend = Lend {
        f,
        defs: &defs,
        tys: &tys,
        summaries,
        removed: &removed,
        ignore,
    };
    for (b, block) in f.blocks.iter().enumerate() {
        for (c, inst) in block.insts.iter().enumerate() {
            let InstKind::Call {
                target,
                receiver,
                args,
            } = &inst.kind
            else {
                continue;
            };
            let (Some((callee, params)), Some(summary)) =
                (callee_of(target), summaries.get(target))
            else {
                continue;
            };
            let Some(offset) = params.checked_sub(args.len()) else {
                continue;
            };
            for (k, &arg) in args.iter().enumerate() {
                if *receiver == Some(arg) {
                    continue;
                }
                let lent = lend
                    .of_call((b, c), arg, summary)
                    .or_else(|| lend_local(f, &index, entry, (b, c), arg, &scratch));
                if let Some(lent) = lent {
                    sites.push(Site {
                        caller,
                        call: (b, c),
                        callee,
                        param: offset + k,
                        value: arg,
                        lent,
                    });
                    break;
                }
            }
        }
    }
    sites
}

/// The copies the lent body of `callee` for its parameter `param` keeps, or `None` when the
/// body's shape is not covered and no call lends to it. `slots` are the slots its calls lend
/// it. Reads `callee` after its own moves are decided ([`run_function`]), as
/// [`lend_to_callees`] builds the body.
pub(crate) fn lent_copies(
    callee: &Function,
    param: usize,
    slots: &FxHashSet<OwnedSlot>,
    summaries: &Summaries<'_>,
) -> Option<Vec<KeptCopy>> {
    lent::body(callee, param, slots, summaries)
        .map(|(_, kept)| kept.into_iter().map(|(copy, _)| copy).collect())
}

/// What [`lend_to_callees`] returns: each caller and argument it lent, each
/// body's copies with the body's index, the index of the first body with
/// the callee of each, and each caller's callees it lent to.
type LentBodies = (
    FxHashSet<(usize, ValueId)>,
    Vec<(usize, KeptCopy, Option<Count>)>,
    (usize, Vec<String>),
    FxHashMap<usize, Vec<String>>,
);

/// A local lent to the Novis call at `call`, where the move into it was
/// refused only because the call's error edge reads the local, as a `catch`
/// does. The call then takes the local's reference with no retain, and its
/// lent body leaves the reference with the caller when it fails. So the
/// releases on the paths from the call's normal exit go, with the retain,
/// and the error edge keeps its releases, as for an owning `Core` member.
/// The lent body is lent no slot, so it copies only at a change after which
/// a failure is reachable.
fn lend_local(
    f: &Function,
    index: &FxHashMap<u32, usize>,
    entry: usize,
    (b, c): At,
    value: ValueId,
    scratch: &RefCell<Scratch>,
) -> Option<Lent> {
    f.blocks[b].insts[c].on_error?;
    let removed = FxHashSet::default();
    let retain = retain_before(&f.blocks[b].insts, c, value, b, &removed)?;
    let walk = Walk {
        f,
        index,
        removed: &removed,
        value,
        call: (b, c),
        scratch,
    };
    let found = walk.releases_after(false, 1)?;
    let reached = walk.reached_avoiding_call(entry, true, found.iter().map(|&(at, _)| at));
    let gone = (!reached).then(|| {
        let mut gone = Vec::with_capacity(found.len() + 1);
        gone.extend(found.iter().map(|&(at, _)| at));
        gone.push((b, retain));
        gone
    });
    Scratch::give_back(scratch, found);
    let gone = gone?;
    Some(Lent {
        symbol: None,
        gone,
        element: None,
        poison: None,
        // No `finally` can replace a local.
        hold: None,
        chain: Vec::new(),
        // No other task can replace a local either.
        polls: false,
    })
}

/// One instruction's place: the block's index in [`Function::blocks`] and the
/// instruction's index in it.
type At = (usize, usize);

/// Where each value of `f` is defined, in its thread's spare map.
use crate::pool::definitions as defs_of;

/// What a call's move does once the check passes.
enum Move {
    /// A Novis callee: remove this retain, and the release of it in each
    /// landing between it and the call ([`staged_retain`]).
    Novis { retain: At, landings: Vec<At> },
    /// An owning `Core` member: call this symbol instead.
    Core { owned: &'static str },
    /// A literal's first spread: take the subject's reference
    /// ([`InstKind::ArraySpread`]'s `owned`). It leaves the subject with the
    /// caller on an error, as an owning `Core` entry does.
    Spread,
}

/// [`run_function`] for a check, which counts no copy: each refused value with the copy that
/// keeps.
pub(crate) fn decide_function(
    f: &mut Function,
    summaries: &Summaries<'_>,
    ignore: bool,
) -> Vec<(ValueId, KeptCopy)> {
    run_function(f, summaries, ignore)
        .into_iter()
        .map(|(value, copy, _)| (value, copy))
        .collect()
}

/// Decides every move in one function. Removed instructions are collected and
/// dropped at the end, so every [`At`] stays valid while the pass runs.
///
/// Returns each `array`, `string` or `bytes` value whose move it refused,
/// with the copy that keeps ([`refusal`]). A later lend to a Novis callee
/// may still take it.
fn run_function(
    f: &mut Function,
    summaries: &Summaries<'_>,
    ignore: bool,
) -> Vec<(ValueId, KeptCopy, Option<Count>)> {
    let mut kept = Vec::new();
    let mut lent_calls: FxHashSet<At> = FxHashSet::default();
    let index = crate::pool::block_index(f);
    let tys = types(f);
    let entry = index[&f.entry.index()];
    let mut removed: FxHashSet<At> = FxHashSet::default();
    let scratch = RefCell::default();
    for lp in f.own_entry_loops.clone() {
        drop_loop_reference(f, &index, entry, lp, &mut removed, &scratch);
    }
    let defs = defs_of(f);
    let mut ids =
        crate::ids::IdGen::values_from(defs.keys().map(|v| v.index() + 1).max().unwrap_or(0));
    let mut after: FxHashMap<At, Vec<Inst>> = FxHashMap::default();
    let mut before: FxHashMap<At, Vec<Inst>> = FxHashMap::default();
    let mut held: FxHashSet<At> = FxHashSet::default();
    for b in 0..f.blocks.len() {
        for c in 0..f.blocks[b].insts.len() {
            let lend = Lend {
                f,
                defs: &defs,
                tys: &tys,
                summaries,
                removed: &removed,
                ignore,
            };
            if let Some(lent) = lend.of((b, c)) {
                lent_calls.insert((b, c));
                removed.extend(lent.gone);
                if lent.polls {
                    held.insert((b, c));
                }
                if let Some(poison) = lent.poison {
                    place_poison(f, (b, c), &poison, &mut before, &mut after);
                }
                if let Some(end) = lent.hold {
                    before.entry((b, c)).or_default().push(release_hold(true));
                    after.entry(end).or_default().push(release_hold(false));
                }
                if let Some(owned) = lent.symbol {
                    f.edit_inst((b, c), |inst| {
                        if let InstKind::CoreCall { symbol, .. } = &mut inst.kind {
                            *symbol = owned;
                        }
                    });
                }
                if let Some(element) = lent.element {
                    make_sole(f, &element, &mut ids, &mut before, &mut after);
                }
            }
        }
    }
    let mut released_before: FxHashMap<At, Vec<ValueId>> = FxHashMap::default();
    for b in 0..f.blocks.len() {
        for c in 0..f.blocks[b].insts.len() {
            for (value, how) in candidates(f, (b, c), &tys, &removed) {
                let error_edge_owned = matches!(how, Move::Novis { .. });
                while let Some(firsts) = (Walk {
                    f,
                    index: &index,
                    removed: &removed,
                    value,
                    call: (b, c),
                    scratch: &scratch,
                })
                .excess_releases(entry)
                {
                    removed.extend(firsts.iter().map(|&(at, _)| at));
                    Scratch::give_back(&scratch, firsts);
                    released_before.entry((b, c)).or_default().push(value);
                }
                let walk = Walk {
                    f,
                    index: &index,
                    removed: &removed,
                    value,
                    call: (b, c),
                    scratch: &scratch,
                };
                let releases = walk.releases_after(error_edge_owned, 1).and_then(|found| {
                    if walk.reached_avoiding_call(
                        entry,
                        !error_edge_owned,
                        found.iter().map(|&(at, _)| at),
                    ) {
                        Scratch::give_back(&scratch, found);
                        None
                    } else {
                        Some(found)
                    }
                });
                let Some(releases) = releases else {
                    if !lent_calls.contains(&(b, c))
                        && let Some((copy, count)) = refusal(f, (b, c), value, &tys, &defs)
                    {
                        kept.push((value, copy, count));
                    }
                    continue;
                };
                removed.extend(releases.iter().map(|&(at, _)| at));
                Scratch::give_back(&scratch, releases);
                match how {
                    Move::Novis { retain, landings } => {
                        removed.insert(retain);
                        removed.extend(landings);
                    }
                    Move::Core { owned } => {
                        f.edit_inst((b, c), |inst| {
                            if let InstKind::CoreCall { symbol, .. } = &mut inst.kind {
                                *symbol = owned;
                            }
                        });
                    }
                    Move::Spread => {
                        f.edit_inst((b, c), |inst| {
                            if let InstKind::ArraySpread { owned, .. } = &mut inst.kind {
                                *owned = true;
                            }
                        });
                    }
                }
                // One move per call: a second argument with the same value
                // was rejected by `candidates`, and a different value is a
                // different reference the next call may move.
            }
        }
    }
    rebuild(f, &removed, before, after, &released_before, &held);
    kept
}

/// The start or the end of a hold ([`InstKind::ReleaseHold`]).
fn release_hold(on: bool) -> Inst {
    Inst {
        result: None,
        ty: None,
        kind: InstKind::ReleaseHold { on },
        on_error: None,
        raise_site: None,
    }
}

/// Whether the write or `unset` `kind` may release an old element that is or
/// holds a generator. The value a write stores has the element's own type, so
/// a value whose release runs no code says the same of the old one.
fn releases_an_element(kind: &InstKind, tys: &FxHashMap<ValueId, Ty>) -> bool {
    let runs = |v: &ValueId| tys.get(v).is_none_or(|ty| ty.release_runs_code());
    match kind {
        InstKind::ArraySet { value, .. } => runs(value),
        InstKind::ArrayUnset { .. }
        | InstKind::HelperCall {
            helper: Helper::ArrayUnsetThrough,
            ..
        } => true,
        InstKind::HelperCall {
            helper: Helper::ArrayWriteThrough,
            args,
        } => args.last().is_none_or(runs),
        _ => false,
    }
}

/// The copy the call at `call` keeps of `value`, whose move it refused: a
/// value read from a property is [`Reason::SlotKept`], or
/// [`Reason::CalleeUnknown`] for a call that may run another body, and any
/// other value is [`Reason::StillUsed`]. `None` for a value that is not an
/// `array`, a `string` or `bytes`, which a change never copies, or a call
/// with no statement. With it comes the [`Count`] of `value` against the
/// call's result, where the two have the same type.
fn refusal(
    f: &Function,
    call: At,
    value: ValueId,
    tys: &FxHashMap<ValueId, Ty>,
    defs: &FxHashMap<ValueId, At>,
) -> Option<(KeptCopy, Option<Count>)> {
    if !matches!(tys.get(&value), Some(Ty::Array | Ty::Str | Ty::Bytes)) {
        return None;
    }
    let from_slot = defs
        .get(&value)
        .is_some_and(|&(db, di)| slot_of(&f.blocks[db].insts[di].kind).is_some());
    let reason = match (&f.blocks[call.0].insts[call.1].kind, from_slot) {
        (InstKind::CallVirtual { .. }, true) => Reason::CalleeUnknown,
        (_, true) => Reason::SlotKept,
        (_, false) => Reason::StillUsed,
    };
    let copy = KeptCopy {
        span: stmt_at(f, call)?.1,
        reason,
        fix: None,
    };
    let count = Count::of(tys, value, f.blocks[call.0].insts[call.1].result);
    Some((copy, count))
}

/// Puts a lent property's poison around the call at `(b, c)`
/// ([`InstKind::LendPoison`]).
fn place_poison(
    f: &Function,
    (b, c): At,
    poison: &Poison,
    before: &mut FxHashMap<At, Vec<Inst>>,
    after: &mut FxHashMap<At, Vec<Inst>>,
) {
    let kind = &f.blocks[b].insts[poison.read].kind;
    if poison.before {
        after
            .entry((b, poison.read))
            .or_default()
            .extend(poison_of(kind, poison.ty, true));
        before
            .entry((b, c))
            .or_default()
            .extend(poison_of(kind, poison.ty, false));
    }
    after
        .entry((b, c))
        .or_default()
        .extend(poison_of(kind, poison.ty, true));
}

/// Writes the pass's decisions into `f`: the instructions `before` and
/// `after` each place, a release of each value in `released_before`, an
/// [`InstKind::LendHold`] for each call in `held`, and every instruction in
/// `removed` dropped. The hold is the last of what goes before its call,
/// because the call must be the next instruction.
///
/// A function with no decision is left as it is, and so is a block with
/// none. A rebuilt block's list takes its room once: its old instructions
/// and everything placed in it.
fn rebuild(
    f: &mut Function,
    removed: &FxHashSet<At>,
    mut before: FxHashMap<At, Vec<Inst>>,
    mut after: FxHashMap<At, Vec<Inst>>,
    released_before: &FxHashMap<At, Vec<ValueId>>,
    held: &FxHashSet<At>,
) {
    if removed.is_empty()
        && before.is_empty()
        && after.is_empty()
        && released_before.is_empty()
        && held.is_empty()
    {
        return;
    }
    // The function's list takes its room once: its old instructions and
    // everything placed.
    let placed: usize = before
        .values()
        .chain(after.values())
        .map(Vec::len)
        .sum::<usize>()
        + released_before.values().map(Vec::len).sum::<usize>()
        + held.len();
    f.rewrite_insts(placed, |b, old, insts| {
        for (i, inst) in old.enumerate() {
            insts.extend(before.remove(&(b, i)).into_iter().flatten());
            for &operand in released_before.get(&(b, i)).into_iter().flatten() {
                insts.push(Inst {
                    result: None,
                    ty: None,
                    kind: InstKind::Release { operand },
                    on_error: None,
                    raise_site: None,
                });
            }
            if held.contains(&(b, i)) {
                insts.push(Inst {
                    result: None,
                    ty: None,
                    kind: InstKind::LendHold,
                    on_error: None,
                    raise_site: None,
                });
            }
            if !removed.contains(&(b, i)) {
                insts.push(inst);
            }
            insts.extend(after.remove(&(b, i)).into_iter().flatten());
        }
    });
}

/// Rewrites an element's lend: after the container's read, the array is
/// made sole and stored back into its slot, the element is read from the
/// sole array, and the write into the second read of the slot is lent. A
/// local's array is made sole just before the element's read, and the write
/// and the landings' releases take the sole array.
fn make_sole(
    f: &mut Function,
    element: &Element,
    ids: &mut crate::ids::IdGen,
    before: &mut FxHashMap<At, Vec<Inst>>,
    after: &mut FxHashMap<At, Vec<Inst>>,
) {
    let (cb, ci) = match element.container {
        Container::Slot(at) => at,
        Container::Local(container) => {
            let sole = ids.next_value();
            before.entry(element.get).or_default().push(Inst {
                result: Some(sole),
                ty: Some(Ty::Array),
                kind: InstKind::ArraySole { array: container },
                on_error: None,
                raise_site: None,
            });
            f.edit_inst(element.get, |inst| {
                if let InstKind::ArrayGet { array, .. } = &mut inst.kind {
                    *array = sole;
                }
            });
            f.edit_inst(element.set, |inst| {
                if let InstKind::ArraySet { array, lent, .. } = &mut inst.kind {
                    *array = sole;
                    *lent = true;
                }
            });
            for &landing in &element.landings {
                f.edit_inst(landing, |inst| {
                    if let InstKind::Release { operand } = &mut inst.kind {
                        *operand = sole;
                    }
                });
            }
            return;
        }
    };
    let read = &f.blocks[cb].insts[ci];
    let (Some(container), Some(store)) = (
        read.result,
        match &read.kind {
            InstKind::FieldGet {
                object,
                class,
                field,
            } => Some((Some(*object), class.clone(), field.clone())),
            InstKind::StaticGet { class, name } => Some((None, class.clone(), name.clone())),
            _ => None,
        },
    ) else {
        unreachable!("`Lend::of_element` lends only an array read from a slot");
    };
    let sole = ids.next_value();
    let (object, class, name) = store;
    let store = match object {
        Some(object) => InstKind::FieldSet {
            object,
            class,
            field: name,
            value: sole,
        },
        None => InstKind::StaticSet {
            class,
            name,
            value: sole,
        },
    };
    after.entry((cb, ci)).or_default().extend([
        Inst {
            result: Some(sole),
            ty: Some(Ty::Array),
            kind: InstKind::ArraySole { array: container },
            on_error: None,
            raise_site: None,
        },
        Inst {
            result: None,
            ty: None,
            kind: store,
            on_error: None,
            raise_site: None,
        },
    ]);
    f.edit_inst(element.get, |inst| {
        if let InstKind::ArrayGet { array, .. } = &mut inst.kind {
            *array = sole;
        }
    });
    f.edit_inst(element.set, |inst| {
        if let InstKind::ArraySet { lent, .. } = &mut inst.kind {
            *lent = true;
        }
    });
}

/// Lets a by-value `foreach` whose body writes only the entry it is on walk
/// its variable's current array, and drops the reference the loop took.
///
/// The variable's value on every back edge must come from its value at the
/// header through writes at the loop's own key and joins of such values. Then
/// nothing is added or removed, and every entry keeps its position, because a
/// copy keeps its holes (`nvs_runtime::array`). The walk reads each entry
/// before the body runs, so it reads what the original array had. The
/// variable holds the array the whole time, so the loop needs no reference of
/// its own, and the body's write is in place when nothing else shares it.
///
/// The reference goes only when the loop's retain is the last thing before
/// the header that can fail, and every path from the header releases the
/// walked array before any other read of it.
fn drop_loop_reference(
    f: &mut Function,
    index: &FxHashMap<u32, usize>,
    entry: usize,
    lp: crate::ir::OwnEntryLoop,
    removed: &mut FxHashSet<At>,
    scratch: &RefCell<Scratch>,
) {
    let header = index[&lp.header.index()];
    let Some((phi_at, incoming)) =
        f.blocks[header]
            .insts
            .iter()
            .enumerate()
            .find_map(|(i, inst)| match &inst.kind {
                InstKind::Phi { incoming } if inst.result == Some(lp.current) => {
                    Some((i, incoming.clone()))
                }
                _ => None,
            })
    else {
        return;
    };
    let Some(&(pre, _)) = incoming.iter().find(|&&(_, v)| v == lp.walked) else {
        return;
    };
    let mut chain: FxHashSet<ValueId> = FxHashSet::default();
    chain.insert(lp.current);
    loop {
        let mut grew = false;
        for inst in f.blocks.iter().flat_map(|block| &block.insts) {
            let Some(result) = inst.result else {
                continue;
            };
            let joins = match &inst.kind {
                InstKind::ArraySet { array, key, .. } => chain.contains(array) && *key == lp.key,
                InstKind::Phi { incoming } => {
                    result != lp.current && incoming.iter().all(|(_, v)| chain.contains(v))
                }
                _ => false,
            };
            if joins && chain.insert(result) {
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    if !incoming
        .iter()
        .all(|&(from, v)| from == pre || chain.contains(&v))
    {
        return;
    }
    // The walk reads the variable's current array from here on.
    let mut slot = None;
    f.edit_insts(|b, insts| {
        if b != header {
            return;
        }
        for inst in insts {
            if let InstKind::ArrayNextSlot { array, .. } = &mut inst.kind
                && *array == lp.walked
            {
                *array = lp.current;
                slot = inst.result;
            }
        }
    });
    let Some(slot) = slot else {
        return;
    };
    f.edit_insts(|_, insts| {
        for inst in insts {
            if let InstKind::ArrayKeyAt { array, slot: at }
            | InstKind::ArrayValueAt { array, slot: at } = &mut inst.kind
                && *array == lp.walked
                && *at == slot
            {
                *array = lp.current;
            }
        }
    });
    // The loop's own retain, and the first release of the walked array on
    // every path from the header.
    let pre = index[&pre.index()];
    let Some(retain) = f.blocks[pre].insts.iter().rposition(
        |inst| matches!(inst.kind, InstKind::Retain { operand } if operand == lp.walked),
    ) else {
        return;
    };
    if removed.contains(&(pre, retain))
        || f.blocks[pre].insts[retain + 1..]
            .iter()
            .any(|inst| inst.on_error.is_some() || reads(&inst.kind, lp.walked))
    {
        return;
    }
    let walk = Walk {
        f,
        index,
        removed,
        value: lp.walked,
        call: (header, phi_at),
        scratch,
    };
    let Some(firsts) = walk.first_releases() else {
        return;
    };
    if walk.reached_avoiding_call(entry, false, firsts.iter().copied()) {
        return;
    }
    removed.extend(firsts);
    removed.insert((pre, retain));
}

/// What a lend changes: the owning symbol a `Core` call switches to, the
/// instructions it removes, and for an element, the instructions it rewrites.
/// An instruction that always consumes its operand switches to nothing.
struct Lent {
    symbol: Option<&'static str>,
    gone: Vec<At>,
    element: Option<Element>,
    poison: Option<Poison>,
    /// The instruction after which the hold on released generators ends, where
    /// the lent write needs one ([`InstKind::ReleaseHold`]).
    hold: Option<At>,
    /// The slots on the lent slot's chain, the lent slot first. A lent body
    /// copies at a change after which one of them may be read.
    chain: Vec<OwnedSlot>,
    /// Whether the call may poll while a slot still names the lent value, so
    /// it needs an [`InstKind::LendHold`]: it is a Novis callee, or a `Core`
    /// member that may run a callable.
    polls: bool,
}

/// Where a lent property's poison goes ([`InstKind::LendPoison`]): after the
/// slot's read at `read` until just before the call, when `before` holds, and
/// from the call's normal exit to the store. `before` holds only where nothing
/// in that window can fail, so a `catch` never finds the slot poisoned. `ty`
/// is the slot's representation, whose tag the restore writes back.
struct Poison {
    read: usize,
    before: bool,
    ty: Ty,
}

/// Whether a debug build lends with no regard to effects, so the lend check's
/// trap can be tested on a lend the pass would refuse. Read once per program
/// from `NOVIS_LEND_IGNORE_EFFECTS`; a release build never reads it. `nvs`
/// also puts it into the environment digest, because it changes the code.
#[must_use]
pub fn ignore_effects() -> bool {
    cfg!(debug_assertions) && std::env::var_os("NOVIS_LEND_IGNORE_EFFECTS").is_some()
}

/// The [`InstKind::LendPoison`] for the property the read `kind` reads.
fn poison_of(kind: &InstKind, ty: Ty, on: bool) -> Option<Inst> {
    let (object, class, name) = match kind {
        InstKind::FieldGet {
            object,
            class,
            field,
        } => (Some(*object), class.clone(), field.clone()),
        InstKind::StaticGet { class, name } => (None, class.clone(), name.clone()),
        _ => return None,
    };
    Some(Inst {
        result: None,
        ty: None,
        kind: InstKind::LendPoison {
            object,
            class,
            name,
            ty,
            on,
        },
        on_error: None,
        raise_site: None,
    })
}

/// Where an element's lend rewrites the function. A slot's read gets an
/// [`InstKind::ArraySole`] and a store of the sole array after it. A local's
/// array is made sole just before the element's read, and the write and the
/// `landings` releases of the local's array take the sole array instead. The
/// element's read reads the sole array, and the write is lent.
struct Element {
    container: Container,
    get: At,
    set: At,
    landings: Vec<At>,
}

/// The array an element is lent from: read from a slot at an index, or a
/// value a local owns.
#[derive(Clone, Copy)]
enum Container {
    Slot(At),
    Local(ValueId),
}

/// One function's view for the lend: `slot = M(slot, …)`, where `M` is an
/// owning `Core` member and the slot a plain property, a static property, a
/// property reached through a chain of plain properties, or an element of an
/// array one of those holds ([`Lend::of_element`]).
///
/// The lowering emits the slot's read, the call on the borrowed entry, a
/// second read of the slot's old value, the store of the result and a
/// release of the old value. Where the check holds, the call takes the slot's
/// own reference through the owning entry, and the second read and its
/// release go. The slot keeps its value when the call fails, because an
/// owning entry leaves its subject with the caller on an error.
struct Lend<'a> {
    f: &'a Function,
    defs: &'a FxHashMap<ValueId, At>,
    tys: &'a FxHashMap<ValueId, Ty>,
    summaries: &'a Summaries<'a>,
    removed: &'a FxHashSet<At>,
    /// [`ignore_effects`], read once per program.
    ignore: bool,
}

impl Lend<'_> {
    /// The owning symbol and the instructions to remove, when the call at
    /// `(b, c)` can be lent its subject's slot. `None` keeps it as it is.
    ///
    /// Every condition must hold:
    ///
    /// - The subject is read from a slot in the call's own block, and is read
    ///   by nothing but the call, one retain and the releases that pair with
    ///   that retain.
    /// - The call's result is stored back into the same slot, through the
    ///   same object, later in the block.
    /// - From the slot's read to the store, no instruction other than the
    ///   call may run user code, write the slot or a container on its chain,
    ///   or read the slot. Between the call and the store nothing can fail, so
    ///   the slot is never left without a value it owns.
    /// - Each callable the call takes is an anonymous function whose effect
    ///   summary writes none of those slots. Its body runs
    ///   before anything changes, so a read of the slot sees the old value.
    fn of(&self, (b, c): At) -> Option<Lent> {
        let insts = &self.f.blocks[b].insts;
        let call = &insts[c];
        // The subject, the owning symbol to switch to, and the arguments whose
        // callables the call may run. An instruction that always consumes its
        // operand needs no switch and runs no callable.
        let (subject, symbol, args): (ValueId, Option<&'static str>, &[ValueId]) = match &call.kind
        {
            InstKind::CoreCall {
                symbol,
                args,
                subject: Some(subject),
                ..
            } => {
                let entry = nvs_stdlib::owning_entry(symbol)?;
                let at = *subject as usize;
                if entry.slot != at {
                    return None;
                }
                (*args.get(at)?, Some(entry.symbol), args)
            }
            kind => (kind.consumes()?, None, &[]),
        };
        self.of_subject((b, c), subject, symbol, args, None)
    }

    /// [`Self::of`] for a call to a known Novis callee, `summary` its effect
    /// summary, lending the argument `subject`. The callee must write no slot
    /// on the chain, and an element is not lent to one.
    fn of_call(&self, at: At, subject: ValueId, summary: &Summary) -> Option<Lent> {
        self.of_subject(at, subject, None, &[], Some(summary))
    }

    /// The lend of `subject` to the call at `(b, c)`, with the owning
    /// `symbol` it switches to and the arguments whose callables it may run.
    /// `callee` is a Novis callee's summary, which must write no slot on the
    /// chain.
    fn of_subject(
        &self,
        (b, c): At,
        subject: ValueId,
        symbol: Option<&'static str>,
        args: &[ValueId],
        callee: Option<&Summary>,
    ) -> Option<Lent> {
        let insts = &self.f.blocks[b].insts;
        let call = &insts[c];
        let result = call.result?;
        let mut mentions = 0;
        call.kind
            .for_each_operand(|v| mentions += usize::from(v == subject));
        if mentions != 1
            || !matches!(
                self.tys.get(&subject),
                Some(Ty::Array | Ty::Str | Ty::Bytes)
            )
        {
            return None;
        }
        let polls = callee.is_some()
            || (matches!(call.kind, InstKind::CoreCall { .. })
                && object_operands(&call.kind, self.tys)
                    .iter()
                    .any(|&v| v != subject));
        let (rb, read) = *self.defs.get(&subject)?;
        if rb != b || read >= c {
            return None;
        }
        if matches!(insts[read].kind, InstKind::ArrayGet { .. }) {
            if callee.is_some() {
                return None;
            }
            let (gone, element, end) = self.of_element((b, c), subject, result, read, args)?;
            // An element has no tag of its own to poison yet. No other task
            // can reach an array that a local owns.
            return Some(Lent {
                symbol,
                gone,
                polls: polls && matches!(element.container, Container::Slot(_)),
                element: Some(element),
                poison: None,
                hold: end.filter(|_| releases_an_element(&call.kind, self.tys)),
                chain: Vec::new(),
            });
        }
        let (slot, object) = slot_of(&insts[read].kind)?;
        // The containers on the chain, and where the first of them is read. An
        // object the frame holds until after the store needs no container: what
        // replaces the slot it was read from changes neither the object nor the
        // slot written. A write past a `PropertyGuard` holds its receiver so.
        // A Novis callee is judged with the whole chain.
        let held = object
            .filter(|_| callee.is_none())
            .and_then(|o| self.held_until(b, o, read));
        let (chain, mut start) = match held {
            Some(_) => (vec![slot], read),
            None => self.chain(b, slot, object, read)?,
        };
        let alive = self.root_object(object);
        // The store, and the second read of the old value between.
        let mut gone = Vec::new();
        let mut old = None;
        let mut store = None;
        for (j, inst) in insts.iter().enumerate().skip(c + 1) {
            if self.removed.contains(&(b, j)) {
                continue;
            }
            if let Some((stored, into, value)) = store_of(&inst.kind)
                && value == result
                && stored == slot
                && let Some(from) = self.same_object(into, object, b, &chain)
            {
                start = start.min(from);
                store = Some(j);
                break;
            }
            if inst.on_error.is_some() || reads(&inst.kind, result) {
                return None;
            }
            if let Some((read_slot, from)) = slot_of(&inst.kind)
                && read_slot == slot
                && old.is_none()
                && let Some(earliest) = self.same_object(from, object, b, &chain)
            {
                start = start.min(earliest);
                old = Some((j, inst.result?));
                continue;
            }
            if matches!(inst.kind, InstKind::Release { operand } if operand == subject) {
                continue;
            }
            if reads(&inst.kind, subject) || !self.quiet(&inst.kind, &chain, true, alive) {
                return None;
            }
        }
        let store = store?;
        if held.is_some_and(|end| end <= store) {
            return None;
        }
        let (old_at, old) = old?;
        gone.push((b, old_at));
        let released = self.old_release(b, old_at, old, store)?;
        gone.push(released);
        self.window_is_quiet((b, c), start, &[read], subject, &chain, alive)?;
        gone.extend(self.subject_counts((b, c), subject)?);
        self.callbacks_are_quiet((b, c), args, subject, &chain, None)?;
        if let Some(callee) = callee
            && !self.ignore
            && chain.iter().any(|&s| callee.writes().reaches(s))
        {
            return None;
        }
        let before = self.ignore
            || (read + 1..c).all(|i| self.removed.contains(&(b, i)) || insts[i].on_error.is_none());
        Some(Lent {
            symbol,
            gone,
            hold: releases_an_element(&call.kind, self.tys).then_some(released),
            element: None,
            chain: chain.iter().map(|&s| own(s)).collect(),
            polls,
            poison: Some(Poison {
                read,
                before,
                ty: *self.tys.get(&subject)?,
            }),
        })
    }

    /// The release of `old`, the slot's old value read at `old_at`, when it is
    /// released once, after the store at `store`, and read by nothing else.
    fn old_release(&self, b: usize, old_at: usize, old: ValueId, store: usize) -> Option<At> {
        let mut found = None;
        for (ib, block) in self.f.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if (ib, i) == (b, old_at) || !reads(&inst.kind, old) {
                    continue;
                }
                if ib != b
                    || i <= store
                    || found.is_some()
                    || !matches!(inst.kind, InstKind::Release { operand } if operand == old)
                {
                    return None;
                }
                found = Some((ib, i));
            }
        }
        found
    }

    /// The lend of an array element, `slot[k] = M(slot[k], …)`, where the
    /// subject is the [`InstKind::ArrayGet`] at `get`. The slot holding the
    /// array is plain, and `k` is the same `string` or `int` key in the read
    /// and in the write.
    ///
    /// The array must be the entry's only holder, so the pass makes it sole
    /// right after its read ([`InstKind::ArraySole`]) and stores it back. The
    /// write then puts the result over the entry without releasing it,
    /// because the call took that reference ([`InstKind::ArraySet`]'s
    /// `lent`). Between the sole array's read and the write nothing may read
    /// or write the slot, run user code or fail after the call, exactly as
    /// for a plain slot, so nothing can share the array again.
    ///
    /// An array a local owns, `$a[k] = M($a[k], …)`, is made sole just before
    /// the element's read, and the write consumes the sole array in the
    /// local's place. Nothing from that read to the write may read the
    /// local's array, and each landing between them must be reached from its
    /// one instruction and release the array, so it releases the sole array
    /// instead ([`Self::landing_releases`]).
    ///
    /// The last part of the answer is where a slot's array is stored for good:
    /// the release of its old value, or the store itself. It is `None` for a
    /// local, which no `finally` can replace.
    fn of_element(
        &self,
        (b, c): At,
        subject: ValueId,
        result: ValueId,
        get: usize,
        args: &[ValueId],
    ) -> Option<(Vec<At>, Element, Option<At>)> {
        let insts = &self.f.blocks[b].insts;
        let InstKind::ArrayGet {
            array: container,
            key,
            absent: crate::ir::AbsentKey::Throws,
        } = insts[get].kind
        else {
            return None;
        };
        if !matches!(self.tys.get(&key), Some(Ty::Str | Ty::Int)) {
            return None;
        }
        // The slot the array is read from, or `None` for an array a local
        // owns, which the write itself consumes.
        let from_slot = match self.defs.get(&container) {
            Some(&(cb, ci)) => slot_of(&self.f.blocks[cb].insts[ci].kind)
                .map(|(slot, object)| (cb, ci, slot, object)),
            None => None,
        };
        let (from_slot, chain, mut start) = match from_slot {
            Some((cb, ci, slot, object)) => {
                if cb != b || ci >= get || self.uses(container) != 1 {
                    return None;
                }
                let (chain, start) = self.chain(b, slot, object, ci)?;
                (Some((ci, slot, object)), chain, start)
            }
            None => {
                if !matches!(self.tys.get(&container), Some(Ty::Array))
                    || (get + 1..=c).any(|i| {
                        !self.removed.contains(&(b, i)) && reads(&insts[i].kind, container)
                    })
                {
                    return None;
                }
                (None, Vec::new(), get)
            }
        };
        let alive = from_slot.and_then(|(_, _, object)| self.root_object(object));
        // For a slot: the second read of the array, the write into it, and
        // the store. The lowering retains the second read for the write and
        // reads the slot's old value again around the store
        // (`write_back_array`); the write is lent the slot's reference
        // instead, so those three go. For a local: the write into the local's
        // own array, which ends the scan.
        let mut reread = if from_slot.is_none() {
            Some((get, container))
        } else {
            None
        };
        let mut retain = None;
        let mut set = None;
        let mut old = None;
        let mut store = None;
        for (j, inst) in insts.iter().enumerate().skip(c + 1) {
            if self.removed.contains(&(b, j)) {
                continue;
            }
            if let Some((_, slot, object)) = from_slot
                && let Some((_, written)) = set
                && let Some((stored, into, value)) = store_of(&inst.kind)
                && value == written
                && stored == slot
                && let Some(from) = self.same_object(into, object, b, &chain)
            {
                start = start.min(from);
                store = Some(j);
                break;
            }
            if from_slot.is_some()
                && let Some((_, again)) = reread
                && set.is_none()
                && retain.is_none()
                && matches!(inst.kind, InstKind::Retain { operand } if operand == again)
            {
                retain = Some(j);
                continue;
            }
            if let Some((_, slot, object)) = from_slot
                && set.is_some()
                && old.is_none()
                && let Some((read_slot, from)) = slot_of(&inst.kind)
                && read_slot == slot
                && let Some(earliest) = self.same_object(from, object, b, &chain)
            {
                start = start.min(earliest);
                old = Some((j, inst.result?));
                continue;
            }
            if let Some((_, again)) = reread
                && set.is_none()
                && let InstKind::ArraySet {
                    array,
                    key: written_key,
                    value,
                    lent: false,
                } = inst.kind
                && array == again
                && value == result
            {
                if !self.same_key(key, written_key) || inst.on_error.is_some() {
                    return None;
                }
                let written = inst.result?;
                if from_slot.is_none() {
                    set = Some((j, written));
                    break;
                }
                if self.uses(again) != 1 + usize::from(retain.is_some()) || self.uses(written) != 1
                {
                    return None;
                }
                set = Some((j, written));
                continue;
            }
            if inst.on_error.is_some() || reads(&inst.kind, result) {
                return None;
            }
            if let Some((_, slot, object)) = from_slot
                && reread.is_none()
                && let Some((read_slot, from)) = slot_of(&inst.kind)
                && read_slot == slot
                && let Some(earliest) = self.same_object(from, object, b, &chain)
            {
                start = start.min(earliest);
                reread = Some((j, inst.result?));
                continue;
            }
            if matches!(inst.kind, InstKind::Release { operand } if operand == subject) {
                continue;
            }
            if reads(&inst.kind, subject)
                || (from_slot.is_none() && reads(&inst.kind, container))
                || !self.quiet(&inst.kind, &chain, true, alive)
            {
                return None;
            }
        }
        let (set, _) = set?;
        let end = from_slot.and(store.map(|store| (b, store)));
        let (mut gone, container, landings) = match from_slot {
            Some((ci, ..)) => {
                let store = store?;
                let gone = match (retain, old) {
                    (None, None) => Vec::new(),
                    (Some(retain), Some((old_at, old))) => {
                        vec![
                            (b, retain),
                            (b, old_at),
                            self.old_release(b, old_at, old, store)?,
                        ]
                    }
                    _ => return None,
                };
                (gone, Container::Slot((b, ci)), Vec::new())
            }
            None => (
                Vec::new(),
                Container::Local(container),
                self.landing_releases(b, get, c, container)?,
            ),
        };
        let skip = match container {
            Container::Slot((_, ci)) => vec![ci, get],
            Container::Local(_) => vec![get],
        };
        self.window_is_quiet((b, c), start, &skip, subject, &chain, alive)?;
        gone.extend(self.subject_counts((b, c), subject)?);
        let sole = chain.first().copied();
        self.callbacks_are_quiet((b, c), args, subject, &chain, sole)?;
        let end = match (end, old) {
            (Some((_, store)), Some((old_at, old))) => {
                Some(self.old_release(b, old_at, old, store)?)
            }
            (end, _) => end,
        };
        Some((
            gone,
            Element {
                container,
                get: (b, get),
                set: (b, set),
                landings,
            },
            end,
        ))
    }

    /// The release of the local array `container` in the landing of each
    /// instruction from the element's read at `get` to the call at `c` that
    /// can fail. `None` unless each such landing is reached from that
    /// instruction alone and releases `container` once, with no other read,
    /// so the release can free the sole array in its place.
    fn landing_releases(
        &self,
        b: usize,
        get: usize,
        c: usize,
        container: ValueId,
    ) -> Option<Vec<At>> {
        let mut found = Vec::new();
        for i in get..=c {
            if self.removed.contains(&(b, i)) {
                continue;
            }
            let Some(landing) = self.f.blocks[b].insts[i].on_error else {
                continue;
            };
            let edges: usize = self
                .f
                .blocks
                .iter()
                .map(|block| {
                    block
                        .insts
                        .iter()
                        .filter(|inst| inst.on_error == Some(landing))
                        .count()
                        + terminator_targets(&block.term)
                            .filter(|&t| t == landing)
                            .count()
                })
                .sum();
            let lb = self.f.blocks.iter().position(|block| block.id == landing)?;
            let block = &self.f.blocks[lb];
            let mut read_by_term = false;
            block
                .term
                .for_each_operand(|v| read_by_term |= v == container);
            let mut release = None;
            for (li, inst) in block.insts.iter().enumerate() {
                if self.removed.contains(&(lb, li)) || !reads(&inst.kind, container) {
                    continue;
                }
                if release.is_some()
                    || !matches!(inst.kind, InstKind::Release { operand } if operand == container)
                {
                    return None;
                }
                release = Some((lb, li));
            }
            if edges != 1 || read_by_term {
                return None;
            }
            found.push(release?);
        }
        Some(found)
    }

    /// The slots on the chain from `slot` out, and the index of the first
    /// container's read, starting at `read`. Every container is read in
    /// block `b`.
    fn chain<'s>(
        &'s self,
        b: usize,
        slot: Slot<'s>,
        object: Option<ValueId>,
        read: usize,
    ) -> Option<(Vec<Slot<'s>>, usize)> {
        let mut chain = vec![slot];
        let mut start = read;
        let mut on = object;
        while let Some(o) = on {
            let Some(&(ob, oi)) = self.defs.get(&o) else {
                break;
            };
            let Some((container, outer)) = slot_of(&self.f.blocks[ob].insts[oi].kind) else {
                break;
            };
            if ob != b {
                return None;
            }
            chain.push(container);
            start = start.min(oi);
            on = outer;
        }
        Some((chain, start))
    }

    /// Where in block `b` the frame releases a reference to `object` that it
    /// already has at `read`. A release frees a reference the frame owns, and no
    /// retain between the two gives it one, so it owns that one all the way.
    fn held_until(&self, b: usize, object: ValueId, read: usize) -> Option<usize> {
        self.f.blocks[b]
            .insts
            .iter()
            .enumerate()
            .skip(read + 1)
            .filter(|&(i, _)| !self.removed.contains(&(b, i)))
            .find_map(|(i, inst)| match inst.kind {
                InstKind::Release { operand } if operand == object => Some(Some(i)),
                InstKind::Retain { operand } if operand == object => Some(None),
                _ => None,
            })?
    }

    /// Whether nothing from `start` to the call at `c` touches the slots on
    /// `chain`, other than the reads at `skip`, and the subject is read only
    /// by its retain, its releases and element reads whose rows are read only
    /// before the call, such as a nested `unset`'s descent.
    fn window_is_quiet(
        &self,
        (b, c): At,
        start: usize,
        skip: &[usize],
        subject: ValueId,
        chain: &[Slot<'_>],
        alive: Option<ValueId>,
    ) -> Option<()> {
        let insts = &self.f.blocks[b].insts;
        let read = *skip.last()?;
        for (i, inst) in insts.iter().enumerate().take(c).skip(start) {
            if skip.contains(&i) || self.removed.contains(&(b, i)) {
                continue;
            }
            if i > read && reads(&inst.kind, subject) {
                if !self.borrows_a_row(inst, subject, (b, c))
                    && !matches!(
                        inst.kind,
                        InstKind::Retain { .. } | InstKind::Release { .. }
                    )
                {
                    return None;
                }
                continue;
            }
            if !self.quiet(&inst.kind, chain, true, alive) {
                return None;
            }
        }
        Some(())
    }

    /// Every retain and release of the subject in the function, outside the
    /// call at `call`, when they pair up, so removing all of them keeps the
    /// counts. `None` when another instruction reads the subject.
    fn subject_counts(&self, call: At, subject: ValueId) -> Option<Vec<At>> {
        let mut found = Vec::new();
        let mut retains = 0;
        for (ib, block) in self.f.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if (ib, i) == call || self.removed.contains(&(ib, i)) {
                    continue;
                }
                match inst.kind {
                    InstKind::Retain { operand } if operand == subject => {
                        retains += 1;
                        found.push((ib, i));
                    }
                    InstKind::Release { operand } if operand == subject => found.push((ib, i)),
                    _ if self.borrows_a_row(inst, subject, call) => {}
                    ref kind if reads(kind, subject) => return None,
                    _ => {}
                }
            }
            let mut read_by_term = false;
            block
                .term
                .for_each_operand(|v| read_by_term |= v == subject);
            if read_by_term {
                return None;
            }
        }
        let releases = found.len() - retains;
        if retains > 1 || (retains == 0 && releases > 0) {
            return None;
        }
        Some(found)
    }

    /// Whether every callable among `args` is an anonymous function whose
    /// effect summary, its callees' included, writes no slot on `chain`. An
    /// array argument that may hold an object fails, the lent subject
    /// included: the member may run an element's hook, and the hook may
    /// write the slot. A callable fails for the same reason where the member
    /// may run code of its result ([`runs_a_result`]), and where that result
    /// may be a generator whose `finally` reaches the chain.
    ///
    /// `sole` is the slot whose array an element is lent from. A callable that
    /// reads it could keep that array, and the write into the element needs it
    /// sole, so such a callable fails too. A slot lent whole needs no such
    /// check: a callable that keeps its value makes the member copy.
    fn callbacks_are_quiet(
        &self,
        (b, c): At,
        args: &[ValueId],
        subject: ValueId,
        chain: &[Slot<'_>],
        sole: Option<Slot<'_>>,
    ) -> Option<()> {
        if self.ignore {
            return Some(());
        }
        let call = &self.f.blocks[b].insts[c].kind;
        if may_park(call) {
            return None;
        }
        let objects = object_operands(call, self.tys);
        for &arg in args {
            let lent_object = arg == subject && !matches!(self.tys.get(&arg), Some(Ty::Array));
            if lent_object || !objects.contains(&arg) {
                continue;
            }
            let &(ab, ai) = self.defs.get(&arg)?;
            let body = callback(&self.f.blocks[ab].insts[ai].kind)?;
            if runs_a_result(call, arg)
                || (gives_an_object(call, arg) && self.summaries.a_finally_reaches(chain))
            {
                return None;
            }
            let summary = self.summaries.get(&body)?;
            if chain.iter().any(|&s| summary.writes().reaches(s))
                || sole.is_some_and(|s| summary.reads().reaches(s))
            {
                return None;
            }
        }
        Some(())
    }

    /// How many instructions and terminators read `value`.
    /// Whether `inst` is an element read of `subject` whose row is read only
    /// before the call at `call`, such as a nested `unset`'s descent. It
    /// borrows the subject, and the call changes the subject only after the
    /// row's last read.
    fn borrows_a_row(&self, inst: &Inst, subject: ValueId, call: At) -> bool {
        matches!(inst.kind, InstKind::ArrayGet { array, .. } if array == subject)
            && inst
                .result
                .is_some_and(|row| self.used_only_before(row, call))
    }

    /// Whether every read of `value` is in the call's block before the call
    /// at `(b, c)`. A row read from the lent subject is then never read after
    /// the call changes the subject in place.
    fn used_only_before(&self, value: ValueId, (b, c): At) -> bool {
        for (ib, block) in self.f.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if !self.removed.contains(&(ib, i))
                    && reads(&inst.kind, value)
                    && (ib != b || i >= c)
                {
                    return false;
                }
            }
            let mut read_by_term = false;
            block.term.for_each_operand(|v| read_by_term |= v == value);
            if read_by_term {
                return false;
            }
        }
        true
    }

    fn uses(&self, value: ValueId) -> usize {
        let mut count = 0;
        for (ib, block) in self.f.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if !self.removed.contains(&(ib, i)) && reads(&inst.kind, value) {
                    count += 1;
                }
            }
            block
                .term
                .for_each_operand(|v| count += usize::from(v == value));
        }
        count
    }

    /// Whether `x` and `y` are the same key: one value, or two constants of
    /// the same text or number.
    fn same_key(&self, x: ValueId, y: ValueId) -> bool {
        if x == y {
            return true;
        }
        let (Some(&(xb, xi)), Some(&(yb, yi))) = (self.defs.get(&x), self.defs.get(&y)) else {
            return false;
        };
        match (
            &self.f.blocks[xb].insts[xi].kind,
            &self.f.blocks[yb].insts[yi].kind,
        ) {
            (InstKind::ConstStr(a), InstKind::ConstStr(b)) => a == b,
            (InstKind::ConstInt(a), InstKind::ConstInt(b)) => a == b,
            _ => false,
        }
    }

    /// The object the outermost slot of a chain is on, where `object` is the
    /// one the lent slot is on. `None` for a chain that starts at a static
    /// property.
    fn root_object(&self, mut object: Option<ValueId>) -> Option<ValueId> {
        while let Some(o) = object {
            let outer = self
                .defs
                .get(&o)
                .and_then(|&(b, i)| slot_of(&self.f.blocks[b].insts[i].kind));
            match outer {
                Some((_, on)) => object = on,
                None => return Some(o),
            }
        }
        None
    }

    /// Whether `v` is or holds no generator: its type cannot, it is a constant
    /// array, or it is an array literal or a tagged value made of such values
    /// alone. A write into a literal gives a new value, so the literal's own
    /// release frees the entries it was made with. The object `alive` counts
    /// too, for the reason [`Self::release_is_quiet`] gives.
    fn holds_no_generator(&self, v: ValueId, alive: Option<ValueId>) -> bool {
        if alive == Some(v) || self.tys.get(&v).is_some_and(|ty| !ty.release_runs_code()) {
            return true;
        }
        let Some(&(b, i)) = self.defs.get(&v) else {
            return false;
        };
        match &self.f.blocks[b].insts[i].kind {
            InstKind::ConstArray { .. } => true,
            InstKind::Tag { operand } => self.holds_no_generator(*operand, alive),
            InstKind::ArrayNew { entries } => entries
                .iter()
                .all(|&(_, value)| self.holds_no_generator(value, alive)),
            _ => false,
        }
    }

    /// Whether the release of `operand` runs no program code: it holds no
    /// generator, or it is an anonymous function that captured none. The object
    /// `alive` may be captured as well, because the store after the release
    /// writes through it, so the release never drops its last reference.
    fn release_is_quiet(&self, operand: ValueId, alive: Option<ValueId>) -> bool {
        let quiet = |v: ValueId| self.holds_no_generator(v, alive);
        if quiet(operand) {
            return true;
        }
        let closure = self
            .defs
            .get(&operand)
            .is_some_and(|&(b, i)| callback(&self.f.blocks[b].insts[i].kind).is_some());
        closure
            && self.f.blocks.iter().flat_map(|b| &b.insts).all(|inst| {
                !matches!(inst.kind, InstKind::FieldSet { object, value, .. }
                    if object == operand && !quiet(value))
            })
    }

    /// Whether `kind` may drop the last reference to a generator inside the
    /// runtime, with no [`InstKind::Release`] beside it: a write over an
    /// element, or a helper or `Core` member given a value that may hold one.
    fn may_free_an_element(&self, kind: &InstKind) -> bool {
        match kind {
            InstKind::ArraySet { .. } | InstKind::ArrayUnset { .. } => {
                releases_an_element(kind, self.tys)
            }
            InstKind::ArraySpread { .. } => true,
            InstKind::HelperCall { args, .. } | InstKind::CoreCall { args, .. } => args
                .iter()
                .any(|v| self.tys.get(v).is_none_or(|ty| ty.release_runs_code())),
            _ => false,
        }
    }

    /// Whether `kind` runs no user code, a `finally` its release runs included,
    /// writes no slot on `chain`, and, with `reading`, does not read the lent
    /// slot. `alive` is the object the chain starts at ([`Self::root_object`]).
    ///
    /// A write that may free an element ([`Self::may_free_an_element`]) is
    /// quiet only where no `finally` of the program reaches the chain. The
    /// value it stores says nothing of the one it frees: `$t["k"] = 1` on an
    /// `array<mixed>` may free a generator, and no release is in the window.
    ///
    /// A poll and the log record of a deprecated use are not quiet. Either may
    /// let another task of the request run, and that task may write any slot.
    fn quiet(
        &self,
        kind: &InstKind,
        chain: &[Slot<'_>],
        reading: bool,
        alive: Option<ValueId>,
    ) -> bool {
        if self.ignore {
            return true;
        }
        match kind {
            InstKind::Release { operand } if !self.release_is_quiet(*operand, alive) => {
                return false;
            }
            InstKind::ReleaseHold { .. }
            | InstKind::Safepoint
            | InstKind::DeprecationCheck { .. } => return false,
            kind if self.may_free_an_element(kind) && self.summaries.a_finally_reaches(chain) => {
                return false;
            }
            _ => {}
        }
        let effects = kind.effects();
        let user_code = match effects.user_code {
            UserCode::No => false,
            UserCode::ItsCallables => may_park(kind) || takes_an_object(kind, self.tys),
            UserCode::Yes => true,
        };
        !user_code
            && !chain.iter().any(|&s| effects.writes.reaches(s))
            && !(reading && chain.first().is_some_and(|&s| effects.reads.reaches(s)))
    }

    /// Whether `x` and `y` are the same object: the same value, or two reads
    /// of one container slot of the same object, both in block `b`. Gives
    /// the index of the earliest read it followed, and `usize::MAX` for the
    /// same value. Every container is on `chain`, so the window check from
    /// that index on finds any write between the two reads.
    fn same_object(
        &self,
        x: Option<ValueId>,
        y: Option<ValueId>,
        b: usize,
        chain: &[Slot<'_>],
    ) -> Option<usize> {
        match (x, y) {
            (None, None) => Some(usize::MAX),
            (Some(x), Some(y)) if x == y => Some(usize::MAX),
            (Some(x), Some(y)) => {
                let (&(xb, xi), &(yb, yi)) = (self.defs.get(&x)?, self.defs.get(&y)?);
                if xb != b || yb != b {
                    return None;
                }
                let insts = &self.f.blocks[b].insts;
                let (xs, xo) = slot_of(&insts[xi].kind)?;
                let (ys, yo) = slot_of(&insts[yi].kind)?;
                if xs != ys || !chain.contains(&xs) {
                    return None;
                }
                Some(self.same_object(xo, yo, b, chain)?.min(xi).min(yi))
            }
            _ => None,
        }
    }
}

/// The slot a plain read reads, and the object it reads it from.
fn slot_of(kind: &InstKind) -> Option<(Slot<'_>, Option<ValueId>)> {
    match kind {
        InstKind::FieldGet {
            object,
            class,
            field,
        } => Some((Slot::Field { class, field }, Some(*object))),
        InstKind::StaticGet { class, name } => Some((Slot::Static { class, name }, None)),
        _ => None,
    }
}

/// The slot a plain store writes, the object it writes it on, and the value.
fn store_of(kind: &InstKind) -> Option<(Slot<'_>, Option<ValueId>, ValueId)> {
    match kind {
        InstKind::FieldSet {
            object,
            class,
            field,
            value,
        } => Some((Slot::Field { class, field }, Some(*object), *value)),
        InstKind::StaticSet { class, name, value } => {
            Some((Slot::Static { class, name }, None, *value))
        }
        _ => None,
    }
}

/// The values the call at `call` could take the reference of, each with what
/// its move does.
fn candidates(
    f: &Function,
    (b, c): At,
    tys: &FxHashMap<ValueId, Ty>,
    removed: &FxHashSet<At>,
) -> Vec<(ValueId, Move)> {
    let insts = &f.blocks[b].insts;
    match &insts[c].kind {
        InstKind::CoreCall {
            symbol,
            args,
            subject: Some(subject),
            ..
        } => {
            let Some(entry) = nvs_stdlib::owning_entry(symbol) else {
                return Vec::new();
            };
            let slot = *subject as usize;
            let Some(&value) = args.get(slot) else {
                return Vec::new();
            };
            if entry.slot != slot
                || args.iter().filter(|&&a| a == value).count() != 1
                || !matches!(tys.get(&value), Some(Ty::Array | Ty::Str | Ty::Bytes))
            {
                return Vec::new();
            }
            vec![(
                value,
                Move::Core {
                    owned: entry.symbol,
                },
            )]
        }
        InstKind::Call { receiver, args, .. } | InstKind::CallVirtual { receiver, args, .. } => {
            args.iter()
                .filter(|&&value| {
                    receiver != &Some(value) && args.iter().filter(|&&a| a == value).count() == 1
                })
                .filter_map(|&value| {
                    let (retain, landings) = staged_retain(f, b, c, value, removed)?;
                    Some((
                        value,
                        Move::Novis {
                            retain: (b, retain),
                            landings,
                        },
                    ))
                })
                .collect()
        }
        // A literal that opens with a spread, `$a = [...$a, …]`, may take the
        // subject's reference. The spread writes into the literal's empty
        // array, so a sole list subject can be the literal itself.
        InstKind::ArraySpread {
            array,
            subject,
            owned: false,
        } if array != subject
            && matches!(tys.get(subject), Some(Ty::Array))
            && is_empty_literal(f, *array) =>
        {
            vec![(*subject, Move::Spread)]
        }
        // A concatenation of strings takes its first piece's reference and
        // cannot fail, so a local it opens with moves in as into a Novis
        // callee: `$s = $s . $x` and `$s = "{$s}x"` write into `$s`'s buffer.
        kind @ InstKind::Concat { .. } => {
            let Some(value) = kind.consumes() else {
                return Vec::new();
            };
            let mut mentions = 0;
            kind.for_each_operand(|v| mentions += usize::from(v == value));
            if mentions != 1 {
                return Vec::new();
            }
            staged_retain(f, b, c, value, removed)
                .map(|(retain, landings)| {
                    vec![(
                        value,
                        Move::Novis {
                            retain: (b, retain),
                            landings,
                        },
                    )]
                })
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// Whether `array` is made by an [`InstKind::ArrayNew`] with no entries.
fn is_empty_literal(f: &Function, array: ValueId) -> bool {
    f.blocks.iter().flat_map(|block| &block.insts).any(|inst| {
        inst.result == Some(array)
            && matches!(&inst.kind, InstKind::ArrayNew { entries } if entries.is_empty())
    })
}

/// The index of the [`InstKind::Retain`] of `value` the lowering put before
/// the call at `c`, where nothing between the two can fail or reads `value`.
/// A failure between them would release the retained reference in its own
/// landing block, which the move would leave unbalanced.
fn retain_before(
    insts: &[crate::ir::Inst],
    c: usize,
    value: ValueId,
    b: usize,
    removed: &FxHashSet<At>,
) -> Option<usize> {
    for i in (0..c).rev() {
        if removed.contains(&(b, i)) {
            continue;
        }
        let inst = &insts[i];
        if let InstKind::Retain { operand } = inst.kind
            && operand == value
        {
            return Some(i);
        }
        if inst.on_error.is_some() || reads(&inst.kind, value) {
            return None;
        }
    }
    None
}

/// The retain of `value` the lowering staged before the call at `(b, c)`,
/// and the release of it in the landing of each instruction between the two
/// that can fail. A later argument that can fail, as in `f($s, $n - 1)`,
/// sits there. Its landing must be reached by that instruction alone and
/// release `value` twice, once for the retain and once for the variable, so
/// removing the retain and one of those releases leaves the variable's.
/// `None` when something between reads `value`, or a landing is not that.
fn staged_retain(
    f: &Function,
    b: usize,
    c: usize,
    value: ValueId,
    removed: &FxHashSet<At>,
) -> Option<(usize, Vec<At>)> {
    let insts = &f.blocks[b].insts;
    let mut landings = Vec::new();
    for i in (0..c).rev() {
        if removed.contains(&(b, i)) {
            continue;
        }
        let inst = &insts[i];
        if let InstKind::Retain { operand } = inst.kind
            && operand == value
        {
            return Some((i, landings));
        }
        if reads(&inst.kind, value) {
            return None;
        }
        if let Some(landing) = inst.on_error {
            landings.push(staged_release(f, landing, value, removed)?);
        }
    }
    None
}

/// The first release of `value` in `landing`, when one error edge alone
/// reaches it and it releases `value` at least twice.
fn staged_release(
    f: &Function,
    landing: crate::ids::BlockId,
    value: ValueId,
    removed: &FxHashSet<At>,
) -> Option<At> {
    let edges: usize = f
        .blocks
        .iter()
        .map(|block| {
            block
                .insts
                .iter()
                .filter(|inst| inst.on_error == Some(landing))
                .count()
                + terminator_targets(&block.term)
                    .filter(|&target| target == landing)
                    .count()
        })
        .sum();
    if edges != 1 {
        return None;
    }
    let lb = f.blocks.iter().position(|block| block.id == landing)?;
    let releases: Vec<usize> = f.blocks[lb]
        .insts
        .iter()
        .enumerate()
        .filter(|&(i, inst)| {
            !removed.contains(&(lb, i))
                && matches!(inst.kind, InstKind::Release { operand } if operand == value)
        })
        .map(|(i, _)| i)
        .collect();
    (releases.len() >= 2).then(|| (lb, releases[0]))
}

/// Whether `kind` reads `value`.
fn reads(kind: &InstKind, value: ValueId) -> bool {
    let mut found = false;
    kind.for_each_operand(|v| found |= v == value);
    found
}

/// One candidate's walk over the function.
struct Walk<'a> {
    f: &'a Function,
    index: &'a FxHashMap<u32, usize>,
    removed: &'a FxHashSet<At>,
    value: ValueId,
    call: At,
    /// The lists a walk fills, shared by every candidate of the function.
    scratch: &'a RefCell<Scratch>,
}

/// The paths a [`Walk`] has left and the states it has seen. One function's candidates reuse
/// them, so a walk allocates only when it reaches more states than any walk before it.
///
/// **What it spends:** per function, the widest walk's lists, while the pass runs.
#[derive(Default)]
struct Scratch {
    /// Each block reached, with the releases its path had.
    seen: FxHashSet<(usize, u8)>,
    /// Each path left: its block, its first instruction and its releases so far.
    work: Vec<Path>,
    /// Whether each block, by its index, is reached by [`Walk::reached_avoiding_call`].
    reached: Vec<bool>,
    /// The blocks [`Walk::reached_avoiding_call`] has still to leave.
    blocks: Vec<usize>,
    /// The list [`Walk::releases_after`] returns, kept here when its caller gives it back.
    found: Vec<(At, u8)>,
}

/// A path a [`Walk`] has left: its block, its first instruction and its releases so far.
type Path = (usize, usize, u8);

impl Scratch {
    /// The two lists emptied, with `first` the one path left.
    fn start(&mut self, first: Path) -> (&mut FxHashSet<(usize, u8)>, &mut Vec<Path>) {
        self.seen.clear();
        self.work.clear();
        self.work.push(first);
        (&mut self.seen, &mut self.work)
    }

    /// Keeps `found`, a list [`Walk::releases_after`] returned, for the next walk to fill.
    fn give_back(scratch: &RefCell<Self>, mut found: Vec<(At, u8)>) {
        found.clear();
        let mut scratch = scratch.borrow_mut();
        if found.capacity() > scratch.found.capacity() {
            scratch.found = found;
        }
    }
}

impl Walk<'_> {
    /// Every release of the value on the paths from the call, or `None` when a
    /// path reads it another way, releases it twice or ends without releasing
    /// it. A path that comes back to the value's own definition, as a loop's
    /// back edge to its header phi does, ends there. `error_edge` says whether the call's own error edge is one of
    /// those paths: it is for a Novis callee, which owns its arguments on
    /// every path.
    ///
    /// `need` is how many releases each path must have. With `1`, a second
    /// release fails the walk. With more, a path may have more, and each
    /// release found is paired with how many came before it on its path,
    /// capped at `need - 1`.
    ///
    /// The list is the function's [`Scratch`] list, taken out, so a caller gives it back with
    /// [`Scratch::give_back`] once it has read it. A walk that fails keeps it there itself.
    fn releases_after(&self, error_edge: bool, need: u8) -> Option<Vec<(At, u8)>> {
        let mut releases = std::mem::take(&mut self.scratch.borrow_mut().found);
        releases.clear();
        if self
            .fill_releases(error_edge, need, &mut releases)
            .is_none()
        {
            Scratch::give_back(self.scratch, releases);
            return None;
        }
        releases.sort_unstable();
        releases.dedup();
        Some(releases)
    }

    /// [`Walk::releases_after`]'s walk, which pushes each release it finds onto `releases`.
    fn fill_releases(
        &self,
        error_edge: bool,
        need: u8,
        releases: &mut Vec<(At, u8)>,
    ) -> Option<()> {
        let (cb, ci) = self.call;
        let mut scratch = self.scratch.borrow_mut();
        let (seen, work) = scratch.start((cb, ci + 1, 0));
        if error_edge && let Some(landing) = self.f.blocks[cb].insts[ci].on_error {
            self.edge(cb, landing, 0, seen, work)?;
        }
        'paths: while let Some((b, start, mut released)) = work.pop() {
            let block = &self.f.blocks[b];
            for (i, inst) in block.insts.iter().enumerate().skip(start) {
                if inst.result == Some(self.value) {
                    // A loop's back edge reached the value's definition: every
                    // read from here on is of the next value, so the path ends,
                    // and it must have released this one as a return must.
                    if released < need {
                        return None;
                    }
                    continue 'paths;
                }
                if self.removed.contains(&(b, i)) || matches!(inst.kind, InstKind::Phi { .. }) {
                    continue;
                }
                match inst.kind {
                    InstKind::Release { operand } if operand == self.value => {
                        if released == need {
                            if need == 1 {
                                return None;
                            }
                        } else {
                            released += 1;
                        }
                        releases.push(((b, i), released - 1));
                    }
                    ref kind if reads(kind, self.value) => return None,
                    _ => {}
                }
                if let Some(landing) = inst.on_error {
                    self.edge(b, landing, released, seen, work)?;
                }
            }
            let mut read = false;
            block.term.for_each_operand(|v| read |= v == self.value);
            if read {
                return None;
            }
            if matches!(
                block.term,
                Terminator::Return(_) | Terminator::Propagate { .. }
            ) && released < need
            {
                return None;
            }
            for target in terminator_targets(&block.term) {
                self.edge(b, target, released, seen, work)?;
            }
        }
        Some(())
    }

    /// A reference the program holds past the call but never needs, as the
    /// first of the releases when every path from the call has two or more
    /// and reads the value no other way. Each path's first release is then
    /// moved to just before the call, which is right after the last use that
    /// needs the reference: the other holder's reference still covers the
    /// call. So `$b = $a; $a = M($a);` leaves `M` the only reference when `$b`
    /// is not read again. The call's error edge is one of the paths, because
    /// the release comes before the call fails. `None` when one release is
    /// first on one path and later on another, or when a path from the entry
    /// that avoids the call reaches one.
    ///
    /// Each release in the list has `0` beside it. The list is [`Walk::releases_after`]'s, so a
    /// caller gives it back with [`Scratch::give_back`].
    fn excess_releases(&self, entry: usize) -> Option<Vec<(At, u8)>> {
        let mut found = self.releases_after(true, 2)?;
        // `found` is sorted and has no repeat, so a release found both first and later on
        // two paths is two neighbours with the same place.
        let ok = !found
            .windows(2)
            .any(|pair| pair[0].0 == pair[1].0 && pair[0].1 == 0)
            && {
                found.retain(|&(_, before)| before == 0);
                !self.reached_avoiding_call(entry, false, found.iter().map(|&(at, _)| at))
            };
        if ok {
            Some(found)
        } else {
            Scratch::give_back(self.scratch, found);
            None
        }
    }

    /// The first release of the value on every path from `call`, or `None`
    /// when a path reads it another way first or ends without releasing it.
    /// What a path does after its first release is not walked.
    fn first_releases(&self) -> Option<Vec<At>> {
        let (cb, ci) = self.call;
        let mut releases = Vec::new();
        let mut scratch = self.scratch.borrow_mut();
        let (seen, work) = scratch.start((cb, ci + 1, 0));
        'paths: while let Some((b, start, _)) = work.pop() {
            let block = &self.f.blocks[b];
            for (i, inst) in block.insts.iter().enumerate().skip(start) {
                if inst.result == Some(self.value) {
                    // The value's definition, reached again with no release
                    // on the way: the path ends without releasing it.
                    return None;
                }
                if self.removed.contains(&(b, i)) || matches!(inst.kind, InstKind::Phi { .. }) {
                    continue;
                }
                match inst.kind {
                    InstKind::Release { operand } if operand == self.value => {
                        releases.push((b, i));
                        continue 'paths;
                    }
                    ref kind if reads(kind, self.value) => return None,
                    _ => {}
                }
                if let Some(landing) = inst.on_error {
                    self.edge(b, landing, 0, seen, work)?;
                }
            }
            let mut read = false;
            block.term.for_each_operand(|v| read |= v == self.value);
            if read
                || matches!(
                    block.term,
                    Terminator::Return(_) | Terminator::Propagate { .. }
                )
            {
                return None;
            }
            for target in terminator_targets(&block.term) {
                self.edge(b, target, 0, seen, work)?;
            }
        }
        releases.sort_unstable();
        releases.dedup();
        Some(releases)
    }

    /// Follows the edge from block `from` into `to`, or `None` when a phi of
    /// `to` reads the value on that edge.
    fn edge(
        &self,
        from: usize,
        to: crate::ids::BlockId,
        released: u8,
        seen: &mut FxHashSet<(usize, u8)>,
        work: &mut Vec<(usize, usize, u8)>,
    ) -> Option<()> {
        let to = self.index[&to.index()];
        let from_id = self.f.blocks[from].id;
        for inst in &self.f.blocks[to].insts {
            if let InstKind::Phi { incoming } = &inst.kind
                && incoming
                    .iter()
                    .any(|&(pred, v)| pred == from_id && v == self.value)
            {
                return None;
            }
        }
        if seen.insert((to, released)) {
            work.push((to, 0, released));
        }
        Some(())
    }

    /// Whether a path from `entry` that does not pass the call reaches one of `releases`.
    /// A release after the call in the call's own block is never on such a path. With
    /// `through_error_edge`, the call's own error edge is one such path, as it is for an
    /// owning `Core` member, which leaves the value with the caller when it fails. The walk
    /// reuses the function's [`Scratch`] lists, so it allocates only when it reaches more
    /// blocks than any walk before it.
    fn reached_avoiding_call(
        &self,
        entry: usize,
        through_error_edge: bool,
        releases: impl Iterator<Item = At>,
    ) -> bool {
        let (cb, ci) = self.call;
        let mut releases = releases
            .filter(|&(rb, ri)| !(rb == cb && ri > ci))
            .peekable();
        if releases.peek().is_none() {
            return false;
        }
        let mut scratch = self.scratch.borrow_mut();
        let Scratch {
            reached, blocks, ..
        } = &mut *scratch;
        reached.clear();
        reached.resize(self.f.blocks.len(), false);
        blocks.clear();
        blocks.push(entry);
        reached[entry] = true;
        while let Some(b) = blocks.pop() {
            let block = &self.f.blocks[b];
            // The call's block leaves only through the error edges before the call.
            let (insts, term) = if b == cb {
                let last = if through_error_edge { ci + 1 } else { ci };
                (&block.insts[..last], None)
            } else {
                (&block.insts[..], Some(&block.term))
            };
            let next = insts
                .iter()
                .filter_map(|inst| inst.on_error)
                .chain(term.into_iter().flat_map(terminator_targets));
            for target in next {
                let at = self.index[&target.index()];
                if !reached[at] {
                    reached[at] = true;
                    blocks.push(at);
                }
            }
        }
        releases.any(|(rb, _)| reached[rb])
    }
}

/// The blocks a terminator can jump to. It allocates nothing.
fn terminator_targets(term: &Terminator) -> impl Iterator<Item = crate::ids::BlockId> + '_ {
    term.targets()
}
