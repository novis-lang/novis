//! A reload that lowers only the files whose lowering may have moved: every other file's
//! functions are stubs ([`crate::ir::Stub`]) taken from the last linked program.
//!
//! [`crate::ir::Program::reusable`] takes, after a compile, each file's stubs under a key its
//! caller gives, and the stubs of the lent bodies. [`lower_program_reusing`] lowers each file
//! whose key is not among them, puts the stubs of every other file in its place, and links. The
//! caller's key is what decides a file's lowering: its text, its id and every declaration of the
//! program, so a file under the same key lowers to the same IR.
//!
//! **What the link reads of a stub** is its record: its copy rows and its form rows in function
//! order, its effect summary parts, and the lent bodies the last link appended. A kept part also
//! gives its file's rereads and hand-written cuts, so a caller that decodes only the lowered
//! files' facts still has every file's warnings (`rule:types/a-replaced-value-is-changed-in-place`). Each pass skips a
//! stub's instructions, and a pass that would need them gives up. The link then gives `None`,
//! and the caller lowers the whole program:
//!
//! - a form of a lowered function whose judgement reads a stub's instructions;
//! - a lowered function that may lend a call a value, where the callee is a stub or a stub calls
//!   it, since its lent body needs a stub's instructions or a stub's slots;
//! - a stub that calls a function of a lowered file whose summary moved, or whose forms read the
//!   instructions of a function a lowered file has;
//! - a lent body the last link kept whose callee is in a lowered file and a stub calls it, or a
//!   function of a lowered file that lent, in the last link, to such a callee or to a stub;
//! - unchanged files in another order.
//!
//! Each of these is rare on a body edit. Giving up costs one more lowering of the program and
//! never wrong code.
//!
//! **A lend whose callers and callee are all lowered now is linked.** A closure that lends to a
//! method of its own file is the usual case. The callee is lowered now and no stub calls it
//! ([`rebuilt`]), so every slot its lent body copies before is lent by a function lowered now,
//! and the link builds the body as a link of every file does. A lent body the last link kept for
//! such a callee is dropped first.
//!
//! **What it spends:** per function of a kept file, its stub; per kept file, the classes its
//! lowering synthesized. Held with the program's kept code until the next compile replaces it.
//!
//! # A new process takes the parts from the store
//!
//! [`Reusable::encode_file`] writes one file's part, and [`Reusable::encode_program`] writes
//! what belongs to the whole program: each file's key in order and the lent bodies. A new
//! process reads them back with [`Reusable::from_program`] and [`Reusable::add_file`], and lowers
//! the program from them as a reload does. Neither holds a process's ids: a span names its
//! file by its index in a list the caller gives (`crate::stored`), and a name made from a file,
//! a required file's script frame, is made from its path ([`super::file_script_label`]). A
//! test lowers one program at two sets of ids and checks every part encodes to the same bytes.
//! A part that does not encode is not written, and that file is lowered in the next process.
//!
//! **A start checks what each stored part assumed.** A file's key does not cover the summaries
//! of the functions it calls, so a store can hold a part lowered against a callee's old summary
//! beside the callee's new part. Each part's record carries one digest of what its functions
//! assumed: the summary of each callee and the IR digest of each function a form read. A start
//! computes that digest again from the parts it loaded, and a part whose digest differs lowers
//! the whole program, as a failed reuse does. A reload skips the check, because its parts are
//! one link's. **Cost:** 32 bytes per part on disk, and one pass over the stubs on a start.
//!
//! A stub keeps its code only where the code generator has its record. A new process reads the
//! records the last compile stored beside its code. Where a record is missing, the emit needs
//! the stub's instructions, the compile gives an error, and the caller lowers the whole program.

use std::ops::Range;

use nvs_diagnostics::SourceId;
use nvs_types::EnumTable;
use nvs_types::expr_table::ExprTypeTable;
use nvs_types::layout::ClassLayoutTable;
use nvs_types::record::{Codec, codec_struct};
use nvs_types::ty::TypeInterner;
use rustc_hash::{FxHashMap, FxHashSet};

use super::{FilePart, Tests, in_place_on, link, lower_part, lower_program_as};
use crate::effects::{Summary, finallys_of, runs_a_finally};
use crate::ir::{Function, Linked, Program};

/// Where each source file's functions and synthesized classes are in a linked program, and its
/// lent bodies.
#[derive(Debug, Default)]
pub(crate) struct Shape {
    /// One entry per source file, in file order.
    pub(crate) files: Vec<PartShape>,
    /// The position of the first lent body.
    pub(crate) lent_from: usize,
    /// The callee of each lent body, in order.
    pub(crate) lent_callees: Vec<String>,
}

/// Where one file's functions are, and the classes its lowering synthesized.
#[derive(Debug)]
pub(crate) struct PartShape {
    pub(crate) methods: Range<usize>,
    pub(crate) script: Range<usize>,
    pub(crate) method_classes: Vec<crate::ir::Class>,
    pub(crate) script_classes: Vec<crate::ir::Class>,
    /// Where the file's rows are in [`Program::rereads`].
    pub(crate) rereads: Range<usize>,
    /// Where the file's rows are in [`Program::hand_cuts`].
    pub(crate) hand_cuts: Range<usize>,
}

/// What a later reload of a program can take in place of lowering a file: each file's stubs
/// under its key, and the stubs of the lent bodies.
#[derive(Debug, Default)]
pub struct Reusable {
    /// Each file's key, in file order.
    order: Vec<[u8; 32]>,
    /// Each file's stubs, by its key. A file with a function the code generator kept no record
    /// of is missing.
    files: FxHashMap<[u8; 32], FilePart>,
    /// The lent bodies' stubs with their callees, or `None` when one has no record.
    lent: Option<(Vec<Function>, Vec<String>)>,
    /// What each file's functions assumed of the functions they reach when they were lowered
    /// ([`assumed`]), by the file's key.
    assumed: FxHashMap<[u8; 32], [u8; 32]>,
    /// Whether this was read from a store, whose parts a start checks against each other.
    stored: bool,
}

/// What a set of stubs says of the functions they are for.
struct Known<'a> {
    /// Each stub's effect summary and IR digest, by its function's name.
    by_name: FxHashMap<&'a str, (&'a Summary, [u8; 32])>,
    /// What a release may do ([`finallys_of`]).
    finallys: Summary,
}

/// The summary and the IR digest of each of `stubs`. A later stub of one name replaces an
/// earlier one.
fn known<'a>(stubs: impl IntoIterator<Item = &'a Function>) -> Known<'a> {
    let by_name: FxHashMap<&'a str, (&'a Summary, [u8; 32])> = stubs
        .into_iter()
        .filter_map(|f| {
            let stub = f.stub.as_ref()?;
            Some((&*f.name, (&stub.linked.summary, stub.ir)))
        })
        .collect();
    let finallys = finallys_of(
        by_name
            .iter()
            .filter(|(name, _)| runs_a_finally(name))
            .map(|(_, (summary, _))| *summary),
    );
    Known { by_name, finallys }
}

/// The digest of what `part`'s functions assumed of the functions they reach: the summary of
/// each callee and the IR digest of each function a form read, by name, as `known` gives them,
/// and what a release may do, where one of them releases. A name `known` lacks is hashed as
/// missing.
fn assumed(part: &FilePart, known: &Known<'_>) -> [u8; 32] {
    let mut callees = std::collections::BTreeSet::new();
    let mut read = std::collections::BTreeSet::new();
    let mut releases = false;
    for stub in part
        .methods
        .iter()
        .chain(&part.script)
        .filter_map(|f| f.stub.as_ref())
    {
        callees.extend(stub.effects.callees.iter());
        releases |= stub.effects.releases;
        read.extend(stub.linked.form_reads.iter().map(String::as_str));
    }
    let mut hasher = blake3::Hasher::new();
    let name = |hasher: &mut blake3::Hasher, text: &str| {
        hasher.update(&text.len().to_le_bytes());
        hasher.update(text.as_bytes());
    };
    for callee in callees {
        name(&mut hasher, callee);
        match known.by_name.get(callee) {
            Some((summary, _)) => {
                hasher.update(&[1]);
                effects(&mut hasher, summary);
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    hasher.update(&[2]);
    for body in read {
        name(&mut hasher, body);
        match known.by_name.get(body) {
            Some((_, ir)) => hasher.update(&[1]).update(ir),
            None => hasher.update(&[0]),
        };
    }
    if releases {
        hasher.update(&[3]);
        effects(&mut hasher, &known.finallys);
    }
    *hasher.finalize().as_bytes()
}

/// Feeds `summary` to `hasher`.
fn effects(hasher: &mut blake3::Hasher, summary: &Summary) {
    touches(hasher, &summary.quiet_reads);
    touches(hasher, &summary.quiet_writes);
    hasher.update(&[u8::from(summary.reports)]);
}

/// Feeds `touches` to `hasher`, with its slots in sorted order.
fn touches(hasher: &mut blake3::Hasher, touches: &crate::effects::Touches) {
    match touches {
        crate::effects::Touches::Anything => {
            hasher.update(&[0]);
        }
        crate::effects::Touches::Slots(slots) => {
            let mut sorted: Vec<_> = slots.iter().collect();
            sorted.sort();
            hasher.update(&[1]).update(&sorted.len().to_le_bytes());
            for slot in sorted {
                hasher.update(&[u8::from(slot.is_static)]);
                for text in [&slot.class, &slot.name] {
                    hasher.update(&text.len().to_le_bytes());
                    hasher.update(text.as_bytes());
                }
            }
        }
    }
}

/// What [`link`] takes from a [`Reusable`].
pub(crate) struct Reused {
    /// How many files are lowered now.
    pub(crate) lowered: usize,
    /// The lent bodies' stubs.
    pub(crate) lent: Vec<Function>,
    /// Their callees.
    pub(crate) lent_callees: Vec<String>,
    /// The summary each function of a file lowered now had in the last link, by name.
    pub(crate) old: FxHashMap<String, Summary>,
    /// Each callee a function of a file lowered now lent to in the last link, each once.
    pub(crate) old_lent_to: Vec<String>,
}

impl Reused {
    /// Nothing reused, with `files` files lowered.
    pub(crate) fn none(files: usize) -> Self {
        Self {
            lowered: files,
            lent: Vec::new(),
            lent_callees: Vec::new(),
            old: FxHashMap::default(),
            old_lent_to: Vec::new(),
        }
    }
}

impl Program {
    /// What a later reload can reuse of this program: each source file's stubs under `keys`,
    /// one key per file in file order, and the stubs of the lent bodies. `ir` gives the digest
    /// the code generator recorded for a function's IR (`nvs_codegen::pieces::Record`), and a
    /// file with a function it has none for is not kept.
    #[must_use]
    pub fn reusable(&self, keys: &[[u8; 32]], ir: impl Fn(&str) -> Option<[u8; 32]>) -> Reusable {
        if keys.len() != self.shape.files.len() || self.linked.len() != self.functions.len() {
            return Reusable::default();
        }
        let stubs = |range: &Range<usize>| -> Option<Vec<Function>> {
            range
                .clone()
                .map(|at| self.stub(at, ir(&self.functions.get(at)?.name)?))
                .collect()
        };
        let mut files = FxHashMap::default();
        for (key, part) in keys.iter().zip(&self.shape.files) {
            let (Some(methods), Some(script)) = (stubs(&part.methods), stubs(&part.script)) else {
                continue;
            };
            files.insert(
                *key,
                FilePart {
                    methods,
                    method_classes: part.method_classes.clone(),
                    script,
                    script_classes: part.script_classes.clone(),
                    rereads: self
                        .rereads
                        .get(part.rereads.clone())
                        .map_or_else(Vec::new, <[_]>::to_vec),
                    hand_cuts: self
                        .hand_cuts
                        .get(part.hand_cuts.clone())
                        .map_or_else(Vec::new, <[_]>::to_vec),
                },
            );
        }
        let lent = stubs(&(self.shape.lent_from..self.functions.len()))
            .map(|bodies| (bodies, self.shape.lent_callees.clone()));
        let known = known(
            files
                .values()
                .flat_map(|part: &FilePart| part.methods.iter().chain(&part.script))
                .chain(lent.iter().flat_map(|(bodies, _)| bodies)),
        );
        let assumed = files
            .iter()
            .map(|(key, part)| (*key, assumed(part, &known)))
            .collect();
        Reusable {
            order: keys.to_vec(),
            files,
            lent,
            assumed,
            stored: false,
        }
    }
}

/// The version of a lowered part's format. It moves with every change to a type a stub holds,
/// and with every change to what a part's record holds beside its stubs.
const PART_FORMAT: u32 = 9;

codec_struct!(FilePart {
    methods,
    method_classes,
    script,
    script_classes,
    rereads,
    hand_cuts,
});

impl Reusable {
    /// The record of the part this keeps under `key`, with each span's file named by its
    /// index in `files`, and what the part's functions assumed of the functions they reach.
    /// `None` where this keeps no part under `key`, or the part does not encode
    /// (`crate::stored`).
    #[must_use]
    pub fn encode_file(&self, key: &[u8; 32], files: &[SourceId]) -> Option<Vec<u8>> {
        let part = self.files.get(key)?;
        let assumed = self.assumed.get(key)?;
        nvs_types::record::encode_with(&TypeInterner::default(), files, |w| {
            PART_FORMAT.put(w);
            part.put(w);
            assumed.put(w);
        })
    }

    /// The record of what this keeps for the whole program: each file's key in order, and the
    /// lent bodies with their callees. `None` where the lent bodies have no stubs, or one does
    /// not encode.
    #[must_use]
    pub fn encode_program(&self, files: &[SourceId]) -> Option<Vec<u8>> {
        let (lent, callees) = self.lent.as_ref()?;
        nvs_types::record::encode_with(&TypeInterner::default(), files, |w| {
            PART_FORMAT.put(w);
            self.order.put(w);
            lent.put(w);
            callees.put(w);
        })
    }

    /// What a record of [`Self::encode_program`] keeps, with no file's part yet, and each span's
    /// file given the id in `files`. `None` where the record does not decode whole.
    #[must_use]
    pub fn from_program(bytes: &[u8], files: &[SourceId]) -> Option<Self> {
        nvs_types::record::decode_with(bytes, &mut TypeInterner::default(), files, |r| {
            (u32::take(r)? == PART_FORMAT).then_some(())?;
            let order = Codec::take(r)?;
            let lent = Codec::take(r)?;
            let callees = Codec::take(r)?;
            Some(Self {
                order,
                files: FxHashMap::default(),
                lent: Some((lent, callees)),
                assumed: FxHashMap::default(),
                stored: true,
            })
        })
    }

    /// Adds the part a record of [`Self::encode_file`] holds, under `key`, with each span's file
    /// given the id in `files`. False where the record does not decode whole, and then nothing
    /// is added.
    pub fn add_file(&mut self, key: [u8; 32], bytes: &[u8], files: &[SourceId]) -> bool {
        let part =
            nvs_types::record::decode_with(bytes, &mut TypeInterner::default(), files, |r| {
                (u32::take(r)? == PART_FORMAT).then_some(())?;
                Some((FilePart::take(r)?, <[u8; 32]>::take(r)?))
            });
        let Some((part, assumed)) = part else {
            return false;
        };
        self.files.insert(key, part);
        self.assumed.insert(key, assumed);
        true
    }

    /// Whether each part under `keys` assumed what the parts read with it say of the functions it
    /// reaches. The functions are those of the files lowered now, as the program's part names
    /// them, and of every part under `keys`. A part lowered against another summary of a callee,
    /// or another body a form read, fails: a store can hold such a part beside the parts of a
    /// later lowering, where a compile stopped between its writes or a replace failed.
    ///
    /// **Cost:** one pass over the stubs, and one digest per part. Made on a start alone, never
    /// on a reload, whose parts are one link's.
    fn parts_agree(&self, keys: &[[u8; 32]], new: &FxHashSet<&[u8; 32]>) -> bool {
        let before = self.order.iter().filter(|key| !new.contains(key));
        let known = known(
            before
                .chain(keys)
                .filter_map(|key| self.files.get(key))
                .flat_map(|part| part.methods.iter().chain(&part.script))
                .chain(self.lent.iter().flat_map(|(bodies, _)| bodies)),
        );
        keys.iter()
            .filter_map(|key| Some((key, self.files.get(key)?)))
            .all(|(key, part)| self.assumed.get(key) == Some(&assumed(part, &known)))
    }

    /// Each file's key, in the order of the program this was taken from. A caller that reads
    /// the parts from a store reads each of these too: a file lowered now needs the part it had.
    #[must_use]
    pub fn order(&self) -> &[[u8; 32]] {
        &self.order
    }

    /// Whether this keeps the part of the file under `key`.
    #[must_use]
    pub fn holds(&self, key: &[u8; 32]) -> bool {
        self.files.contains_key(key)
    }

    /// How many files this keeps the stubs of.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether this keeps no file's stubs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The parts of a program over files under `keys` this can give, one per file, and what the
    /// link checks them against. `None` when nothing can be reused: the lent bodies have no
    /// stubs, the files kept are in another order, or a file lowered now has no stubs kept.
    fn reuse(&self, keys: &[[u8; 32]]) -> Option<(Vec<Option<FilePart>>, Reused)> {
        let (lent, lent_callees) = self.lent.clone()?;
        let new: FxHashSet<&[u8; 32]> = keys.iter().collect();
        let kept_order = self.order.iter().filter(|key| new.contains(key));
        let old: FxHashSet<&[u8; 32]> = self.order.iter().collect();
        if !kept_order.eq(keys.iter().filter(|key| old.contains(key))) {
            return None;
        }
        if self.stored && !self.parts_agree(keys, &new) {
            return None;
        }
        // A file lowered now, as the last link had it.
        let mut summaries = FxHashMap::default();
        let mut old_lent_to: Vec<String> = Vec::new();
        for key in self.order.iter().filter(|key| !new.contains(key)) {
            let Some(part) = self.files.get(key) else {
                // A file with no stubs kept: what it lent and its summaries are not known.
                return None;
            };
            for f in part.methods.iter().chain(&part.script) {
                let record = f.stub.as_ref()?;
                for callee in &record.linked.lent_to {
                    if !old_lent_to.contains(callee) {
                        old_lent_to.push(callee.clone());
                    }
                }
                summaries.insert(f.name.to_string(), record.linked.summary.clone());
            }
        }
        // A kept part's functions share their stub records, so this copies a pointer per
        // function and no record.
        let parts: Vec<Option<FilePart>> = keys
            .iter()
            .map(|key| self.files.get(key).cloned())
            .collect();
        let lowered = parts.iter().filter(|part| part.is_none()).count();
        Some((
            parts,
            Reused {
                lowered,
                lent,
                lent_callees,
                old: summaries,
                old_lent_to,
            },
        ))
    }
}

/// The functions of `functions` lowered now that no stub calls, by name: the callees a link
/// that reuses stubs builds lent bodies for. Every caller of one is lowered now, so the slots
/// its body is built with are the ones a link of every file gives. A lent body the last link
/// kept for one of them is dropped and built again where a call still lends to it.
///
/// **What it spends:** one shared name per function lowered now, while the link runs.
pub(crate) fn rebuilt(functions: &[Function]) -> FxHashSet<std::sync::Arc<str>> {
    let called: FxHashSet<&str> = functions
        .iter()
        .filter_map(|f| f.stub.as_ref())
        .flat_map(|stub| stub.effects.callees.iter())
        .collect();
    functions
        .iter()
        .filter(|f| !f.is_stub() && !called.contains(&*f.name))
        .map(|f| f.name.clone())
        .collect()
}

/// Lowers the program over `files`: the one entry every command lowers through. `tests` says
/// whether test code is lowered (`rule:testing/tests-never-reach-a-build`).
///
/// With `reuse`, one key per file of `files` in the same order and what is reusable, it takes
/// each file the reusable parts keep under the same key as stubs, and lowers every other file.
/// It gives `None` there when the program must be lowered whole ([`self`]), and the caller
/// calls it again with no `reuse`. With no `reuse`, it lowers every file and always gives the
/// program. The count is how many files it lowered.
///
/// # Panics
///
/// With no `reuse`, if `files` is empty: a program is its entry file plus whatever that
/// reached.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the checker's tables, the test switch and what is reused"
)]
pub fn lower_program_reusing(
    script: &str,
    files: &[nvs_types::ProgramFile<'_>],
    exprs: &ExprTypeTable,
    checked_types: &TypeInterner,
    enums: &EnumTable,
    layouts: &ClassLayoutTable,
    tests: Tests,
    reuse: Option<(&[[u8; 32]], &Reusable)>,
) -> Option<(Program, usize)> {
    let Some((keys, reusable)) = reuse else {
        let program = lower_program_as(script, files, exprs, checked_types, enums, layouts, tests);
        return Some((program, files.len()));
    };
    if !in_place_on() || keys.len() != files.len() || files.is_empty() {
        return None;
    }
    let (kept, reused) = reusable.reuse(keys)?;
    let lowered = reused.lowered;
    let parts = files
        .iter()
        .enumerate()
        .zip(kept)
        .map(|((at, file), kept)| {
            kept.unwrap_or_else(|| {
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
        })
        .collect();
    let program = link(
        parts,
        files,
        exprs,
        checked_types,
        enums,
        layouts,
        tests,
        reused,
    )?;
    Some((program, lowered))
}

/// Whether every stub's record still holds against the functions lowered now: each function of
/// a lowered file a stub calls has the summary it had in the last link, a release may do what it
/// could do there where a stub releases, no stub's forms read a function of a lowered file, and
/// the callee of no lent body the last link kept, `kept_lent`, is in one.
pub(crate) fn still_holds(
    functions: &[Function],
    linked: &[Linked],
    shape: &Shape,
    stubbed: &[bool],
    old: &FxHashMap<String, Summary>,
    kept_lent: &[String],
) -> bool {
    let mut fresh: FxHashMap<&str, usize> = FxHashMap::default();
    for (part, stubbed) in shape.files.iter().zip(stubbed) {
        if *stubbed {
            continue;
        }
        for at in part.methods.clone().chain(part.script.clone()) {
            if let Some(f) = functions.get(at) {
                fresh.insert(&*f.name, at);
            }
        }
    }
    let summary_holds = |name: &str| {
        fresh.get(name).is_none_or(|&at| {
            old.get(name)
                .is_some_and(|summary| linked.get(at).is_some_and(|now| now.summary == *summary))
        })
    };
    // A stub's record holds the summary of the last link, and `linked` the one of this link.
    let finallys_now = finallys_of(
        functions
            .iter()
            .zip(linked)
            .filter(|(f, _)| runs_a_finally(&f.name))
            .map(|(_, now)| &now.summary),
    );
    let finallys_then = finallys_of(
        functions
            .iter()
            .filter(|f| runs_a_finally(&f.name))
            .filter_map(|f| Some(&f.stub.as_ref()?.linked.summary))
            .chain(
                old.iter()
                    .filter(|(name, _)| runs_a_finally(name))
                    .map(|(_, summary)| summary),
            ),
    );
    let finallys_hold = finallys_now == finallys_then;
    let stubs_hold = functions
        .iter()
        .filter_map(|f| f.stub.as_ref())
        .all(|stub| {
            (finallys_hold || !stub.effects.releases)
                && stub.effects.callees.iter().all(summary_holds)
                && stub
                    .linked
                    .form_reads
                    .iter()
                    .all(|read| !fresh.contains_key(read.as_str()))
        });
    stubs_hold
        && kept_lent
            .iter()
            .all(|callee| !fresh.contains_key(callee.as_str()))
}
