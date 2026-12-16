//! `nvs check`'s copy and form warnings of a whole program with no store, lowered one file at a
//! time (`rule:types/a-replaced-value-is-changed-in-place`,
//! `rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`). With a store,
//! the check links its stored parts instead (`nvs-cli`'s `back_end`).
//!
//! The warnings read across files in three places. The forms pass judges a callback by its
//! callees' bodies and by effect summaries solved over the whole program. The ownership pass
//! reads every callee's summary, solved after the forms pass. A lent body is a copy of its
//! callee, built with the slots every caller lends it. A summary is only known from lowered IR,
//! so [`warnings_by_file`] lowers in passes, and frees each file's IR before it lowers the next:
//!
//! 1. *The survey.* Each file is lowered, and each function keeps its name, its parameter
//!    count, its effect parts ([`crate::effects::Own`]) and what a judgement reads of its body
//!    ([`crate::forms::Body`]). The functions no file has, the exception constructors and the
//!    delegation forwards, are lowered once and kept. A function with no form candidate and no
//!    call to a Novis function whose moves read no summary is decided here, and a file whose
//!    functions are all decided is not lowered in pass 4.
//! 2. The summaries before the forms pass are solved. Each file with a form candidate is
//!    lowered again, its forms are decided from those summaries and the bodies, and its
//!    functions' effect parts are taken again. The forms pass changes only a function with a
//!    candidate, so every other function's parts are the survey's.
//! 3. The summaries after the forms pass are solved.
//! 4. Each file is lowered, its forms decided, and each function's moves decided with those
//!    summaries. Its copy rows, its form rows and the calls that may lend to a callee are kept.
//! 5. Each file that has a lent callee is lowered again, and each lent body is judged with the
//!    slots all of its callers lend it.
//! 6. The rows are put in the order of the whole-program lowering ([`super::lower_program_reusing`]):
//!    every file's methods, then every file's scripts, then the functions no file has, then the
//!    lent bodies by callee and parameter.
//!
//! The warnings are the ones the whole-program lowering gives, and a test compares the two
//! (`crates/nvs-cli/tests/start_cost.rs`). `nvs run` and `nvs build` keep the whole-program
//! lowering, because code generation needs every function.
//!
//! **What it spends:** one more lowering of each file pass 4 lowers, and one
//! more for each file with a form candidate or a lent callee. In exchange the peak holds one
//! file's IR, never the whole program's: about 44 bytes per source byte less. While checking, it
//! holds per function its name, its effect parts and the names of the bodies it calls.

use rustc_hash::{FxHashMap, FxHashSet};

use nvs_types::EnumTable;
use nvs_types::expr_table::ExprTypeTable;
use nvs_types::layout::ClassLayoutTable;
use nvs_types::ty::TypeInterner;

use super::{
    FilePart, Tests, cheaper_forms_on, forward_of, give_back_part, in_place_on, lower_part,
};
use crate::copies::KeptCopy;
use crate::effects::{Own, OwnedSlot, Summaries};
use crate::forms::{Body, Decided, Outcome, Recorded};
use crate::ids::ValueId;
use crate::ir::Function;

/// A program's copy, form, reread and hand-cut rows: what `nvs check` warns from.
#[derive(Debug)]
pub struct Warned {
    /// Every copy the ownership pass keeps, in id order.
    pub copies: Vec<KeptCopy>,
    /// Every form row, in function order.
    pub forms: Vec<Recorded>,
    /// The same value read twice.
    pub rereads: Vec<crate::rereads::Reread>,
    /// The cuts written by hand.
    pub hand_cuts: Vec<crate::hand_cuts::HandCut>,
}

impl Warned {
    /// The rows of a program lowered whole.
    #[must_use]
    pub fn of_program(program: &crate::ir::Program) -> Self {
        Self {
            copies: program.copies.clone(),
            forms: program.forms.clone(),
            rereads: program.rereads.clone(),
            hand_cuts: program.hand_cuts.clone(),
        }
    }
}

/// Where one file's functions sit in the program's order.
#[derive(Clone, Copy)]
struct Place {
    /// The position of the file's first method.
    methods: usize,
    /// The position of the file's first script function.
    script: usize,
    /// Whether a function of the file recorded a form candidate.
    candidates: bool,
    /// Whether a function of the file is left for pass 4 to decide.
    open: bool,
}

impl Place {
    /// Calls `each` on every function of `part`, the file's lowering, with its position.
    fn each(self, part: &mut FilePart, mut each: impl FnMut(usize, &mut Function)) {
        for (k, f) in part.methods.iter_mut().enumerate() {
            each(self.methods + k, f);
        }
        for (k, f) in part.script.iter_mut().enumerate() {
            each(self.script + k, f);
        }
    }
}

/// What the survey keeps of one function.
struct Surveyed {
    name: std::sync::Arc<str>,
    params: usize,
    own: Own,
    body: Body,
    /// What pass 4 would decide for the function, where the survey could decide it already.
    settled: Option<Settled>,
}

/// A function's rows, decided in the survey because they read no summary.
struct Settled {
    rows: Vec<Recorded>,
    refused: Vec<(ValueId, KeptCopy)>,
}

impl Surveyed {
    /// `f`'s survey. A function with no form candidate and no call to a Novis function is
    /// settled here when its moves read no effect summary: the forms pass leaves it as it is,
    /// it lends to no callee, and its moves are the same with any summaries. Running the
    /// ownership pass with no summary at all ([`Summaries::none`]) tells exactly whether one was
    /// read. `f` is changed by that run, after its parts and its body are taken.
    fn of(f: &mut Function, forms_on: bool, in_place: bool, ignore: bool) -> Self {
        let mut one = Self::kept(f);
        let calls = f
            .blocks
            .iter()
            .flat_map(|block| &block.insts)
            .any(|inst| matches!(inst.kind, crate::ir::InstKind::Call { .. }));
        if !f.form_candidates.is_empty() || calls {
            return one;
        }
        let none = Summaries::none();
        let refused = if in_place {
            crate::ownership::decide_function(f, &none, ignore)
        } else {
            Vec::new()
        };
        if !none.was_read() {
            one.settled = Some(Settled {
                rows: if forms_on {
                    f.form_infos.clone()
                } else {
                    Vec::new()
                },
                refused,
            });
        }
        one
    }

    /// `f`'s survey, left for pass 4 to decide.
    fn kept(f: &Function) -> Self {
        Self {
            name: f.name.clone(),
            params: f.params.len(),
            own: Own::of(f),
            body: Body::of(f),
            settled: None,
        }
    }
}

/// The rows [`super::lower_program_reusing`] gives `nvs check`, from a lowering of one file at a time.
/// See the module doc.
///
/// # Panics
///
/// The same way [`super::lower_program_reusing`] does.
#[must_use]
pub fn warnings_by_file(
    script: &str,
    files: &[nvs_types::ProgramFile<'_>],
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
) -> Warned {
    assert!(
        !files.is_empty(),
        "a program is its entry file plus whatever that reached"
    );
    let tests = Tests::Omit;
    let lower = |at: usize| {
        lower_part(
            script,
            at,
            &files[at],
            exprs,
            checked_types,
            enums,
            layouts,
            tests,
        )
    };
    let forms_on = cheaper_forms_on();
    let in_place = in_place_on();

    // 1. The survey.
    let mut methods = Vec::new();
    let mut scripts = Vec::new();
    let mut counts = Vec::with_capacity(files.len());
    let ignore = crate::ownership::ignore_effects();
    let mut survey = |f: &mut Function| Surveyed::of(f, forms_on, in_place, ignore);
    for at in 0..files.len() {
        let mut part = lower(at);
        let candidates = part
            .methods
            .iter()
            .chain(&part.script)
            .any(|f| !f.form_candidates.is_empty());
        let before = (methods.len(), scripts.len());
        methods.extend(part.methods.iter_mut().map(&mut survey));
        scripts.extend(part.script.iter_mut().map(&mut survey));
        let open = methods[before.0..]
            .iter()
            .chain(&scripts[before.1..])
            .any(|one| one.settled.is_none());
        counts.push((part.methods.len(), part.script.len(), candidates, open));
        give_back_part(part);
    }
    let mut places = Vec::with_capacity(files.len());
    let (mut method_at, mut script_at) = (0, methods.len());
    for (method_count, script_count, candidates, open) in counts {
        places.push(Place {
            methods: method_at,
            script: script_at,
            candidates,
            open,
        });
        method_at += method_count;
        script_at += script_count;
    }
    // The functions no file has are kept, and decided with the files' functions in pass 4.
    let mut tail = super::synthesized_exception_constructors();
    tail.extend(forwards(exprs, checked_types, layouts, tests));
    let tail_from = methods.len() + scripts.len();
    let mut surveyed = methods;
    surveyed.append(&mut scripts);
    surveyed.extend(tail.iter().map(Surveyed::kept));
    let mut names = Vec::with_capacity(surveyed.len());
    let mut params = Vec::with_capacity(surveyed.len());
    let mut parts = Vec::with_capacity(surveyed.len());
    let mut bodies = Vec::with_capacity(surveyed.len());
    let mut settled = Vec::with_capacity(surveyed.len());
    let mut form_rows: Vec<(usize, Vec<Recorded>)> = Vec::new();
    let mut refused: Vec<(usize, ValueId, KeptCopy)> = Vec::new();
    for (pos, one) in surveyed.into_iter().enumerate() {
        names.push(one.name);
        params.push(one.params);
        parts.push(one.own);
        bodies.push(one.body);
        settled.push(one.settled.is_some());
        if let Some(decided) = one.settled {
            if !decided.rows.is_empty() {
                form_rows.push((pos, decided.rows));
            }
            refused.extend(
                decided
                    .refused
                    .into_iter()
                    .map(|(value, copy)| (pos, value, copy)),
            );
        }
    }
    // A name given twice is the later function's, as in the whole program's lowering.
    let by_name: FxHashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(pos, name)| (&**name, pos))
        .collect();

    // 2. The summaries before the forms pass, and the effect parts after it.
    let before = {
        let named: Vec<(&str, &Own)> = names.iter().map(|n| &**n).zip(&parts).collect();
        Summaries::of_named(&named)
    };
    let mut judged: FxHashMap<String, Outcome> = FxHashMap::default();
    let mut judge = |callback: &str| {
        Some(*judged.entry(callback.to_owned()).or_insert_with(|| {
            crate::forms::judge_from(callback, &before, |name| {
                by_name.get(name).map(|&pos| &bodies[pos])
            })
        }))
    };
    let mut decide = |f: &mut Function| -> Vec<Recorded> {
        if !forms_on {
            return Vec::new();
        }
        Decided::of(f, &mut judge).map_or_else(Vec::new, |decided| decided.apply(f))
    };
    if forms_on && in_place {
        for (at, place) in places.iter().enumerate() {
            if !place.candidates {
                continue;
            }
            let mut part = lower(at);
            place.each(&mut part, |pos, f| {
                decide(f);
                parts[pos] = Own::of(f);
            });
            give_back_part(part);
        }
    }

    // 3. The summaries after the forms pass.
    let after = {
        let named: Vec<(&str, &Own)> = names.iter().map(|n| &**n).zip(&parts).collect();
        Summaries::of_named(&named)
    };
    drop(parts);

    // 4. Each file's forms, moves and lend sites, for each function the survey did not settle.
    let mut sites = Vec::new();
    let mut own_decisions = |pos: usize, f: &mut Function| {
        if settled[pos] {
            return;
        }
        let rows = decide(f);
        if !rows.is_empty() {
            form_rows.push((pos, rows));
        }
        if !in_place {
            return;
        }
        refused.extend(
            crate::ownership::decide_function(f, &after, ignore)
                .into_iter()
                .map(|(value, copy)| (pos, value, copy)),
        );
        sites.extend(crate::ownership::sites_of(
            pos,
            f,
            |target| by_name.get(target).map(|&pos| (pos, params[pos])),
            &after,
            ignore,
        ));
    };
    for (at, place) in places.iter().enumerate() {
        if !place.open {
            continue;
        }
        let mut part = lower(at);
        place.each(&mut part, &mut own_decisions);
        give_back_part(part);
    }
    for (k, f) in tail.iter_mut().enumerate() {
        own_decisions(tail_from + k, f);
    }

    // 5. The lent bodies.
    let mut slots: FxHashMap<(usize, usize), FxHashSet<OwnedSlot>> = FxHashMap::default();
    for site in &sites {
        slots
            .entry((site.callee, site.param))
            .or_default()
            .extend(site.slot().cloned());
    }
    let mut keys: Vec<(usize, usize)> = slots.keys().copied().collect();
    keys.sort_unstable();
    let mut lent: FxHashMap<(usize, usize), Option<Vec<KeptCopy>>> = FxHashMap::default();
    for &key in keys.iter().filter(|key| key.0 >= tail_from) {
        let callee = &tail[key.0 - tail_from];
        lent.insert(
            key,
            crate::ownership::lent_copies(callee, key.1, &slots[&key], &after),
        );
    }
    let first_script = places.first().map_or(tail_from, |place| place.script);
    for (at, place) in places.iter().enumerate() {
        let next = places.get(at + 1);
        let owns = |pos: usize| {
            (pos >= place.methods && pos < next.map_or(first_script, |next| next.methods))
                || (pos >= place.script && pos < next.map_or(tail_from, |next| next.script))
        };
        let wanted: Vec<(usize, usize)> = keys.iter().copied().filter(|key| owns(key.0)).collect();
        if wanted.is_empty() {
            continue;
        }
        let callees: FxHashSet<usize> = wanted.iter().map(|key| key.0).collect();
        let mut part = lower(at);
        place.each(&mut part, |pos, f| {
            if !callees.contains(&pos) {
                return;
            }
            decide(f);
            crate::ownership::decide_function(f, &after, ignore);
            for &key in wanted.iter().filter(|key| key.0 == pos) {
                lent.insert(
                    key,
                    crate::ownership::lent_copies(f, key.1, &slots[&key], &after),
                );
            }
        });
        give_back_part(part);
    }

    // 6. The rows in the whole-program lowering's order.
    let lent_values: FxHashSet<(usize, ValueId)> = sites
        .iter()
        .filter(|site| matches!(lent.get(&(site.callee, site.param)), Some(Some(_))))
        .map(|site| (site.caller, site.value))
        .collect();
    refused.sort_by_key(|(pos, ..)| *pos);
    let mut copies: Vec<KeptCopy> = refused
        .into_iter()
        .filter(|(pos, value, _)| !lent_values.contains(&(*pos, *value)))
        .map(|(_, _, copy)| copy)
        .collect();
    for key in &keys {
        if let Some(Some(kept)) = lent.remove(key) {
            copies.extend(kept);
        }
    }
    form_rows.sort_by_key(|(pos, _)| *pos);
    Warned {
        copies,
        forms: form_rows.into_iter().flat_map(|(_, rows)| rows).collect(),
        rereads: crate::rereads::find(files, exprs, checked_types),
        hand_cuts: crate::hand_cuts::find(files, exprs),
    }
}

/// The delegation forwards [`super::link`] appends, in its order: one per delegation whose
/// class has a row and does not already answer the method.
fn forwards(
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    layouts: &ClassLayoutTable,
    tests: Tests,
) -> Vec<Function> {
    let mut made: FxHashSet<(&str, &str)> = FxHashSet::default();
    let mut out = Vec::new();
    for delegation in exprs.delegations() {
        if !tests.keeps_type(exprs, &delegation.class) {
            continue;
        }
        let Some(layout) = layouts.get(&delegation.class) else {
            continue;
        };
        let answered = layout.methods.iter().any(|(name, owner, ..)| {
            **name == *delegation.method && tests.lowers_member(exprs, owner, name)
        });
        if answered || made.contains(&(delegation.class.as_str(), delegation.method.as_str())) {
            continue;
        }
        let Some(function) = forward_of(delegation, exprs, checked_types) else {
            continue;
        };
        made.insert((delegation.class.as_str(), delegation.method.as_str()));
        out.push(function);
    }
    out
}
