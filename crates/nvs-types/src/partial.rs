//! What one file's walk produced, kept so a later check can fold it in
//! place of walking the file again.
//!
//! [`crate::check::check_program_partial`] walks the bodies of the files its
//! caller names, and takes every other file's [`FileOutput`] from a
//! [`CheckCache`]. The signatures are a fold of each file's part, which the
//! cache keeps too (see below). The route and command tables' passes are kept
//! with the rows they ran over, each file's links with what they read (see
//! below), and the other whole-program tables are built for every file each
//! time. Every pass after the walk runs
//! over the folded result, so a route collision or a link between a checked
//! file and a cached one is still found.
//!
//! A file's walk writes nothing another file's walk reads: each read it makes
//! of the expression table is of a record its own file made, or of a record
//! every file computes the same way from the signatures. So a file walked
//! alone into an empty table records what it records in one walk over the
//! whole program, and the fold, in file order, gives the same table.
//!
//! # When a cached output is valid
//!
//! This module decides nothing about validity. The caller does, with these
//! inputs in its key:
//!
//! - the file's own text,
//! - what every other file declares, since a body reads other files'
//!   signatures,
//! - the extension set and the configuration the check was given,
//! - the [`crate::ty::TypeInterner`]: a cached output names its types by id,
//!   so it is valid only against the interner it was checked with,
//! - the [`nvs_diagnostics::SourceId`] of every file, which a cached span
//!   names; `nvs_diagnostics::SourceMap::pinned` keeps them across maps.
//!
//! The last two hold for an output in memory. [`FileOutput::encode`] writes
//! one with neither, and [`FileOutput::decode`] reads it into another
//! process's interner and ids (`crate::record`).
//!
//! The load order is not an input. A file's anonymous functions are numbered
//! within the file (`crate::expr::calls`), so its output is the same whichever
//! files load before it.
//!
//! # Decision: the signatures are a fold of each file's part
//!
//! Collecting one file's signatures writes only the classes it declares, and
//! reads nothing another file's collection wrote. So each file's part is
//! collected alone into an empty table and kept, with the diagnostics its
//! collection reported. A part is collected again when the caller marks it
//! stale ([`CheckCache::retain_parts`]), from the reads the part recorded:
//! its file's text and the rows of each name its types looked up. A part's
//! spans are absolute, so a body edit collects its own file's part again,
//! and no other.
//!
//! The fold copies every part into the table of native and extension
//! declarations and then runs the passes over the whole program: which
//! methods are overridden, which constants are declared again, and which
//! calls have one body. The fold is kept. A part collected again with the
//! same classes, methods, bodies and constants is put in its old part's
//! place, and each class keeps its marks, because the passes read nothing
//! else of it. A body edit and a changed parameter list therefore fold
//! nothing. A new method, a new class, a file added or removed, a moved class
//! graph or another extension set folds every part again.
//!
//! **Declined:** moving each span of a kept part by the length a body edit
//! added. Every span a part holds would need it, the diagnostics and constant
//! values among them, and a span missed is a wrong position with no test to
//! catch it. Collecting one file's signatures is a small part of checking it.
//!
//! A part that declares a class another part or the native table also
//! declares, which does not compile, cannot be folded. Then the signatures
//! are built in one pass over every file, and that table is not kept.
//!
//! # Decision: the route and command tables' passes run when their rows move
//!
//! The route table's collision, responder and helper-read passes, and the
//! command table's duplicate-name pass, read their table and nothing else,
//! and report diagnostics and nothing else. So each table keeps what its
//! passes reported, with one stamp per file of the rows they ran over
//! ([`Tables`]). A walked file's rows keep their stamp when they are the rows
//! its stored output has, compared in full, spans included. The passes run
//! again only when a stamp moved or the files did. A body edit in a file
//! without routes therefore runs no route pass. A body edit above a route in
//! the same file moves the route's span, and runs the route passes once,
//! because their diagnostics hold spans. [`CheckCache::table_folds`] counts
//! the runs.
//!
//! # Decision: a file's links are kept with a hash of what they read
//!
//! The link pass writes records over a file's link calls and reports
//! diagnostics, and both are a function of what the file's sites read: the
//! sites themselves, the call recorded at each, the route row or foreign
//! target each names, whether the handler's class is left out, the
//! handler's signature, and the class graph. [`KeptLinks`] keeps each file's
//! records and diagnostics under a 128-bit hash of those reads, and a file
//! whose hash held replays them. A file is resolved again when a read moved,
//! so a body edit that moves no link and no route resolves no file, and a
//! route edit resolves the files that link to that route.
//! [`CheckCache::table_folds`] counts the files resolved.
//!
//! A value whose type is not a scalar, a string or an enum is held to its
//! parameter through signatures the hash does not cover, so a file with one
//! is resolved on every check. A link's values are almost always scalars.
//! **Declined:** comparing a part's parameter types in the signatures'
//! shape, because the shape decides whether the parts fold, and a link reads
//! only the handler's.
//!
//! # Decision: the codec passes run when a declaration or a site moved
//!
//! The five passes over the codec call sites report diagnostics and write
//! nothing. They read the sites, the signatures, and the codecs each
//! deriving class's walk recorded. The last two follow from declarations
//! alone. So the passes are kept ([`Tables::codecs`]) under the hash of
//! every surface row of the program, which the caller gives
//! ([`CheckCache::set_surface`]), and a hash of the five site lists and the
//! files left out. A body edit that moves no codec call runs no pass. Any
//! moved declaration runs them once, a route's attribute among them: this
//! is the fallback the change graph's rule names for a table that is not a
//! fold of per-file parts. A per-file fold was not taken because a pass
//! reads every file's field sites for each call it checks.
//!
//! # What it costs
//!
//! A [`CheckCache`] holds one [`FileOutput`] per file it was given: the
//! file's part of the expression table, its walk's diagnostics and its rows.
//! That is about the size of the table a whole check builds, held for as long
//! as the cache lives. A partial check copies every cached output it folds,
//! because the fold moves records into the program's table and the cache
//! keeps its own.
//!
//! The signatures cost two copies of the program's own declarations per
//! cache: each file's part, and the fold. Per file that is its classes'
//! signatures, what each member's types looked up, and the diagnostics its
//! collection reported. A check that folds nothing copies no part. The fold
//! also keeps the class graph it was folded over, one entry per class, so a
//! check can compare it.
//!
//! The kept tables cost, per file, two 8-byte stamps in its output and two
//! 16-byte entries in the tables' keys, and the diagnostics the passes
//! reported. A walked file's rows are written out as text twice per table to
//! compare them, which is a small part of its walk.
//!
//! The kept links cost, per file with a link, a 16-byte key and a copy of
//! the records and diagnostics the pass wrote for it: one record per link.
//! Each check hashes the debug text of every link site, of the call and the
//! route row it reads, and of the handler's signature, and once the class
//! graph's. That is one formatting pass over each site, in place of
//! resolving it. The kept codec passes cost one 48-byte key and their
//! diagnostics per cache, and one formatting pass over every codec site per
//! check.
//!
//! A whole check, `nvs check` and every compile, walks each file into its
//! own part too, and stores nothing. It pays one more insert per record,
//! when the part is moved into the program's table. A compile runs once per
//! changed program, never per request.

use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, SourceId};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::expr_table::ExprTypeTable;
use crate::signatures::SignatureTable;

// The record's codec of a file's output (`crate::record`). A changed field
// moves `crate::record::FORMAT`.
crate::record::codec_struct!(FileOutput {
    exprs,
    diags,
    routes,
    commands,
    links,
    codec_sites,
    row_sites,
    json_sites,
    decode_sites,
    encode_sites,
    cap_sites,
    operator_sites,
    uses,
    stamps,
});
crate::record::codec_struct!(TableStamps { routes, commands });

/// What the walk of one file's bodies wrote: its part of the expression
/// table, its diagnostics, and its rows of the tables the passes after the
/// walk read.
///
/// It is stored before any pass after the walk runs, so it never carries a
/// record one of those passes makes.
#[derive(Clone, Debug)]
pub struct FileOutput {
    pub(crate) exprs: ExprTypeTable,
    pub(crate) diags: Vec<Diagnostic>,
    pub(crate) routes: crate::routes::RouteTable,
    pub(crate) commands: crate::commands::CommandTable,
    pub(crate) links: Vec<crate::links::LinkSite>,
    pub(crate) codec_sites: Vec<crate::derive::CodecFieldSite>,
    pub(crate) row_sites: Vec<crate::derive::RowSite>,
    pub(crate) json_sites: Vec<crate::derive::JsonSite>,
    pub(crate) decode_sites: Vec<crate::derive::DecodeSite>,
    pub(crate) encode_sites: Vec<crate::derive::EncodeSite>,
    /// Each place whose verdict depends on the namespace grants, which the
    /// grant pass decides on every check ([`crate::capability::judge`]). So
    /// the output names no grant.
    pub(crate) cap_sites: Vec<crate::capability::CapSite>,
    /// Each literal whose verdict reads the operator's configuration, which
    /// the operator pass decides on every check
    /// ([`crate::intrinsics::judge_operator`]).
    pub(crate) operator_sites: Vec<crate::intrinsics::OperatorSite>,
    /// What the file's declarations and bodies looked up, and what they
    /// failed to find. It records only in a partial check; see
    /// [`nvs_hir::uses`].
    pub(crate) uses: nvs_hir::Uses,
    /// The stamp of the file's rows of each kept table, which moves only
    /// when the rows did (see [`Tables`]). Zero outside a partial check.
    pub(crate) stamps: TableStamps,
}

/// The stamp of one file's rows of each whole-program table that is kept as
/// a fold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TableStamps {
    pub(crate) routes: u64,
    pub(crate) commands: u64,
}

impl FileOutput {
    /// Folds the expression facts `facts` into this output's table, for an output decoded
    /// with its program rows alone ([`FileOutput::decode_output`]).
    pub fn fold_facts(&mut self, facts: ExprTypeTable) {
        self.exprs.fold_facts(facts);
    }

    /// A copy of this output for the program's check to fold, without its reads. The check
    /// folds every other field and never reads `uses`, so a kept file's lookups are not copied
    /// each round.
    fn for_program(&self) -> Self {
        Self {
            exprs: self.exprs.clone(),
            diags: self.diags.clone(),
            routes: self.routes.clone(),
            commands: self.commands.clone(),
            links: self.links.clone(),
            codec_sites: self.codec_sites.clone(),
            row_sites: self.row_sites.clone(),
            json_sites: self.json_sites.clone(),
            decode_sites: self.decode_sites.clone(),
            encode_sites: self.encode_sites.clone(),
            cap_sites: self.cap_sites.clone(),
            operator_sites: self.operator_sites.clone(),
            uses: nvs_hir::Uses::off(),
            stamps: self.stamps,
        }
    }

    /// An empty output for a walked file, writing into `exprs`.
    pub(crate) fn empty(exprs: ExprTypeTable) -> Self {
        Self {
            exprs,
            diags: Vec::new(),
            routes: crate::routes::RouteTable::default(),
            commands: crate::commands::CommandTable::default(),
            links: Vec::new(),
            codec_sites: Vec::new(),
            row_sites: Vec::new(),
            json_sites: Vec::new(),
            decode_sites: Vec::new(),
            encode_sites: Vec::new(),
            cap_sites: Vec::new(),
            operator_sites: Vec::new(),
            uses: nvs_hir::Uses::off(),
            stamps: TableStamps::default(),
        }
    }

    /// The diagnostics the walk of this file's bodies reported.
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diags
    }

    /// What the file's declarations and bodies looked up and failed to find.
    #[must_use]
    pub const fn uses(&self) -> &nvs_hir::Uses {
        &self.uses
    }
}

/// One [`FileOutput`] per file, by the file's id.
///
/// [`crate::check::check_program_partial`] fills it with each file it walks
/// and reads it for each file it does not. The caller removes the output of
/// a file that left the program.
///
/// An output is the file's part of the expression table, its diagnostics and
/// its rows. The language server keeps one per file of its tree, measured at
/// under 9.5 KB a file for files of about 220 bytes of text
/// (`nvs_lsp`'s `session` module gives the figure and how it was taken).
#[derive(Clone, Debug, Default)]
pub struct CheckCache {
    /// Each file's output, boxed. A `FileOutput` is about 0.8 KB inline, and a map of them
    /// would keep that much per bucket, full or empty, for as long as an index worker lives.
    /// A box costs one allocation per kept output, and an empty bucket 16 bytes.
    pub(crate) outputs: FxHashMap<SourceId, Box<FileOutput>>,
    /// Each file's part of the signatures, by the file's id, shared with every
    /// cache that adopted it ([`adopt`](Self::adopt)).
    parts: FxHashMap<SourceId, Arc<SignaturePart>>,
    /// The signatures the last check folded from the parts, with what they
    /// were folded over. A check takes it out while it runs.
    pub(crate) folded: Option<Folded>,
    /// How many files' parts were collected since the cache was made.
    collected: usize,
    /// How many times the parts were folded whole since the cache was made.
    folds: usize,
    /// How many files' bodies were walked into this cache since it was made,
    /// so a caller can count a check's work.
    pub(crate) walked: usize,
    /// How many files the last check left out of the fold.
    pub(crate) left_out: usize,
    /// The route and command tables' passes, kept with the stamps of the
    /// rows they ran over.
    pub(crate) tables: Tables,
    /// Each file's links, kept with a hash of what they read.
    pub(crate) links: KeptLinks,
    /// Whether a check encodes each file it walks into its record at once
    /// ([`set_keep_records`](Self::set_keep_records)).
    keep_records: bool,
    /// Whether a check keeps no copy of an output it walks
    /// ([`set_drop_walked`](Self::set_drop_walked)).
    drop_walked: bool,
    /// The record of each output a check walked with `keep_records` set. That output has no
    /// expression facts until the next check that reads it decodes them from here
    /// ([`Self::current`]).
    records: FxHashMap<SourceId, KeptRecord>,
}

/// The record of a walked file's output, encoded when its walk ended, with this process's id
/// of each file it names, in the record's order. `parts` is `None` once the caller took them
/// to write the record ([`CheckCache::take_kept_record`]), or the check gave them to its sink
/// ([`RecordSink`]): the output then has no facts and no record to take them from.
#[derive(Clone, Debug)]
struct KeptRecord {
    parts: Option<crate::record::Parts>,
    named: Vec<SourceId>,
}

/// Where a check that keeps records ([`CheckCache::set_keep_records`]) gives each record as its
/// file's walk ends: the file's id, what its check looked up, the record's three parts, and
/// the id of each file the record names, in order. A caller that writes each record to its
/// store here frees it before the next file is walked, so no two files' records are live at
/// once.
pub type RecordSink<'a> = &'a mut RecordFn<'a>;

/// The function behind a [`RecordSink`], for a borrow of it shorter than what it captures.
pub type RecordFn<'f> = dyn FnMut(SourceId, &nvs_hir::Uses, crate::record::Parts, &[SourceId]) + 'f;

impl CheckCache {
    /// Makes each check encode every file it walks into its record as the walk ends, and keep
    /// the output without its expression facts, which the program's table takes whole. A
    /// one-shot check that writes each record afterwards sets it, so no file's facts are live
    /// twice during the walk: once in this cache and once in the program's table.
    ///
    /// **Cost:** the record's bytes per walked file, held until the caller writes it, against
    /// the copy of the file's facts the cache kept before. A later check that reads such an
    /// output decodes its facts once ([`Self::current`]), so a long-lived cache leaves it off.
    pub fn set_keep_records(&mut self, keep: bool) {
        self.keep_records = keep;
    }

    /// Makes each check keep no copy of an output it walks and writes no record of. The
    /// program's table takes the output whole. The cache keeps only its counts, stamps and
    /// reads, as it does for an output whose record went to a sink, and the next check that
    /// reads the file walks it again. An index worker's part sets it: a cold index records
    /// each file once, so no later part reads those outputs.
    ///
    /// **Cost:** none in memory. It frees one copy of each walked file's facts while the part
    /// runs, about half of what a part holds. A later check of the same file on the same
    /// thread, such as an edit's turn, walks it again.
    pub fn set_drop_walked(&mut self, drop: bool) {
        self.drop_walked = drop;
    }

    /// The record the check encoded for the file `id` as its walk ended, with this process's
    /// id of each file it names, in the record's order. `None` where the file's output was not
    /// walked with [`set_keep_records`](Self::set_keep_records) on, or was read since.
    #[must_use]
    pub fn kept_record(&self, id: SourceId) -> Option<(&crate::record::Parts, &[SourceId])> {
        let kept = self.records.get(&id)?;
        Some((kept.parts.as_ref()?, kept.named.as_slice()))
    }

    /// Whether the output of the file `id` was kept without its facts, with its record or
    /// after the caller took it. Such an output writes no record of its own.
    #[must_use]
    pub fn kept_without_facts(&self, id: SourceId) -> bool {
        self.records.contains_key(&id)
    }

    /// Takes the record the check encoded for the file `id` as its walk ended, as
    /// [`kept_record`](Self::kept_record) gives it, so the caller frees it once it is written.
    /// The output stays until [`forget_kept_records`](Self::forget_kept_records), and a check
    /// that reads it before then walks the file again.
    pub fn take_kept_record(
        &mut self,
        id: SourceId,
    ) -> Option<(crate::record::Parts, &[SourceId])> {
        let kept = self.records.get_mut(&id)?;
        Some((kept.parts.take()?, kept.named.as_slice()))
    }

    /// Deletes every kept record and the output it belongs to, once the caller has written
    /// the records, and returns each such file's id. The next check that reads one of those
    /// files walks it again or takes its output from the store.
    pub fn forget_kept_records(&mut self) -> Vec<SourceId> {
        let ids: Vec<SourceId> = self.records.drain().map(|(id, _)| id).collect();
        for id in &ids {
            self.outputs.remove(id);
        }
        ids
    }

    /// Keeps the walked `output` of the file `id`, which `ids` names with every other file of
    /// the program. With [`set_keep_records`](Self::set_keep_records) on, the output is encoded
    /// into its record first, and its expression facts are returned for the program's table
    /// alone. The record goes to `sink` where there is one, and is kept here otherwise. With a
    /// sink, the cache keeps only the output's counts, stamps and reads, and the program takes
    /// the output itself. With no record, the cache keeps the whole output, and the program's
    /// table takes a copy.
    pub(crate) fn keep_walked(
        &mut self,
        id: SourceId,
        mut output: FileOutput,
        ids: &[SourceId],
        interner: &crate::TypeInterner,
        sink: Option<&mut RecordFn<'_>>,
    ) -> (FileOutput, Option<ExprTypeTable>) {
        self.records.remove(&id);
        // Most outputs name their own file alone, so their record names one path and stays
        // valid when another file leaves the program.
        let record = self.keep_records.then(|| {
            output
                .encode_parts(interner, &[id])
                .map(|parts| (parts, vec![id]))
                .or_else(|| {
                    output
                        .encode_parts(interner, ids)
                        .map(|parts| (parts, ids.to_vec()))
                })
        });
        let Some(Some((parts, named))) = record else {
            if self.drop_walked {
                self.keep_stub(id, &mut output, Vec::new());
                return (output, None);
            }
            output.exprs.share_facts(id);
            let program = output.for_program();
            self.outputs.insert(id, Box::new(output));
            return (program, None);
        };
        let facts = output.exprs.take_facts_out();
        if let Some(sink) = sink {
            sink(id, output.uses(), parts, &named);
            self.keep_stub(id, &mut output, named);
            return (output, Some(facts));
        }
        let parts = Some(parts);
        let program = output.for_program();
        self.outputs.insert(id, Box::new(output));
        self.records.insert(id, KeptRecord { parts, named });
        (program, Some(facts))
    }

    /// Keeps only what a reader of this run needs of the walked `output` of the file `id`:
    /// its stamps, its reads, which it takes
    /// from `output`, and a copy of each error its walk reported. [`current`](Self::current)
    /// never serves it, because its record has no parts.
    ///
    /// **Cost:** one copy of each error diagnostic of the file, and nothing for a file with
    /// none.
    fn keep_stub(&mut self, id: SourceId, output: &mut FileOutput, named: Vec<SourceId>) {
        let mut kept = FileOutput::empty(ExprTypeTable::default());
        kept.stamps = output.stamps;
        kept.uses = std::mem::replace(&mut output.uses, nvs_hir::Uses::off());
        // Whether the file's own bodies erred is read from its output after the check
        // (`nvs_lsp`'s `erring`), and the program's list takes the diagnostics themselves.
        kept.diags = output
            .diags
            .iter()
            .filter(|diag| diag.is_error())
            .cloned()
            .collect();
        self.outputs.insert(id, Box::new(kept));
        self.records.insert(id, KeptRecord { parts: None, named });
    }

    /// A copy of the kept output of the file `id` for the program's check, without its reads
    /// ([`FileOutput::for_program`]). An output kept without its facts takes them from its
    /// record first, so the copy has every fact. `None` where there is no such output, or its
    /// facts do not decode or were taken with its record, and then the output is deleted and the
    /// file is walked again.
    pub(crate) fn current(
        &mut self,
        id: SourceId,
        interner: &mut crate::TypeInterner,
    ) -> Option<FileOutput> {
        self.outputs.get(&id)?;
        if let Some(kept) = self.records.remove(&id) {
            let facts = kept
                .parts
                .as_ref()
                .and_then(|parts| ExprTypeTable::decode_facts(&parts.facts, interner, &kept.named));
            match facts {
                Some(facts) => self.outputs.get_mut(&id)?.fold_facts(facts),
                None => {
                    self.outputs.remove(&id);
                    return None;
                }
            }
        }
        // The kept output's facts move into a shared part once, so this copy and every later
        // one copy a pointer for them.
        let output = self.outputs.get_mut(&id)?;
        output.exprs.share_facts(id);
        Some(output.for_program())
    }
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many files' bodies were walked into this cache since it was made.
    /// [`clear`](Self::clear) does not reset it.
    #[must_use]
    pub const fn walked(&self) -> usize {
        self.walked
    }

    /// How many files the last [`crate::check::check_program_partial`] left
    /// out of the fold, because they were absent and had no current output.
    /// Their expressions are missing from its table, so a caller that lowers
    /// the program lowers only where this is zero.
    #[must_use]
    pub const fn left_out(&self) -> usize {
        self.left_out
    }

    /// How many files have an output.
    #[must_use]
    pub fn len(&self) -> usize {
        self.outputs.len()
    }

    /// Whether no file has an output.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.outputs.is_empty()
    }

    /// The output of the file `id`, if it has one.
    #[must_use]
    pub fn get(&self, id: SourceId) -> Option<&FileOutput> {
        self.outputs.get(&id).map(|output| &**output)
    }

    /// The output of the file `id` to change in place, if it has one. Its table stamps stay,
    /// so a caller changes only what no table pass reads, such as the expression facts.
    pub fn get_mut(&mut self, id: SourceId) -> Option<&mut FileOutput> {
        self.outputs.get_mut(&id).map(|output| &mut **output)
    }

    /// Keeps `output` as the output of the file `id`, in place of any it had.
    /// A caller gives an output it decoded from a record
    /// ([`FileOutput::decode`]), whose types are in the interner the next
    /// check runs with. Its table stamps were another cache's, so it takes
    /// new ones, and the tables' passes run over its rows.
    pub fn insert(&mut self, id: SourceId, mut output: FileOutput) {
        for stamp in [&mut output.stamps.routes, &mut output.stamps.commands] {
            self.tables.next += 1;
            *stamp = self.tables.next;
        }
        self.records.remove(&id);
        self.outputs.insert(id, Box::new(output));
    }

    /// Deletes the output of the file `id`, and returns it. Its part of the
    /// signatures stays, because its validity is decided apart
    /// ([`retain_parts`](Self::retain_parts)).
    pub fn remove(&mut self, id: SourceId) -> Option<FileOutput> {
        self.records.remove(&id);
        self.outputs.remove(&id).map(|output| *output)
    }

    /// Deletes the output and the signature part of the file `id`, which has
    /// left the program.
    pub fn forget(&mut self, id: SourceId) {
        self.outputs.remove(&id);
        self.records.remove(&id);
        self.parts.remove(&id);
        self.links.files.remove(&id);
    }

    /// Keeps only the outputs, signature parts and links of the files `keep`
    /// returns `true` for.
    pub fn retain(&mut self, mut keep: impl FnMut(SourceId) -> bool) {
        self.outputs.retain(|id, _| keep(*id));
        self.records.retain(|id, _| keep(*id));
        self.parts.retain(|id, _| keep(*id));
        self.links.files.retain(|id, _| keep(*id));
    }

    /// Deletes every output, every signature part and every file's links.
    pub fn clear(&mut self) {
        self.outputs.clear();
        self.records.clear();
        self.parts.clear();
        self.folded = None;
        self.tables.routes.forget();
        self.tables.commands.forget();
        self.tables.codecs.forget();
        self.links.files.clear();
    }

    /// Marks for collection again the signature part of each file that
    /// `keep` returns `false` for. `keep` gets the file's id and what its
    /// declarations looked up, which the caller compares with its record of
    /// their reads. The next check collects each marked part, and compares it
    /// with the one it replaces.
    pub fn retain_parts(&mut self, mut keep: impl FnMut(SourceId, &nvs_hir::Uses) -> bool) {
        let off = nvs_hir::Uses::off();
        for (id, part) in &mut self.parts {
            if !part.stale && !keep(*id, part.table.uses_of(*id).unwrap_or(&off)) {
                Arc::make_mut(part).stale = true;
            }
        }
    }

    /// The signature parts and the last fold, shared, for a cache on another
    /// thread to start from ([`adopt`](Self::adopt)). Their types are in the
    /// interner this cache's checks ran with.
    ///
    /// **Cost:** one map of the files' ids, each with a reference count. No
    /// table and no class graph is copied.
    #[must_use]
    pub fn signatures(&self) -> Signatures {
        Signatures {
            parts: self.parts.clone(),
            folded: self.folded.clone(),
        }
    }

    /// Deletes everything this cache keeps, as [`clear`](Self::clear) does,
    /// and starts from `signatures`, which another cache gave. The caller
    /// checks against the interner that cache's checks ran with, because the
    /// parts name their types in it. So the next check over the same files
    /// collects and folds no signature.
    pub fn adopt(&mut self, signatures: &Signatures) {
        self.clear();
        self.parts.clone_from(&signatures.parts);
        self.folded.clone_from(&signatures.folded);
    }

    /// What the declarations of the file `id` looked up, when its signature
    /// part is current.
    #[must_use]
    pub fn signature_uses(&self, id: SourceId) -> Option<&nvs_hir::Uses> {
        self.parts
            .get(&id)
            .filter(|part| !part.stale)
            .and_then(|part| part.table.uses_of(id))
    }

    /// How many files' signature parts were collected since the cache was
    /// made.
    #[must_use]
    pub const fn signature_parts(&self) -> usize {
        self.collected
    }

    /// How many times the signature parts were folded whole since the cache
    /// was made. A part whose shape held is put in place of the old one, and
    /// that is no fold.
    #[must_use]
    pub const fn signature_folds(&self) -> usize {
        self.folds
    }

    /// How many times each kept whole-program table ran its passes since
    /// the cache was made.
    #[must_use]
    pub const fn table_folds(&self) -> TableFolds {
        TableFolds {
            routes: self.tables.routes.folds,
            commands: self.tables.commands.folds,
            links: self.links.resolved,
            codecs: self.tables.codecs.folds,
        }
    }

    /// Gives the next check the hash of every surface row of its program,
    /// with what every file shares. The codec call sites' passes read only
    /// declarations and the sites, so they run again only when this or the
    /// sites moved. A check without it runs them.
    pub fn set_surface(&mut self, digest: [u8; 32]) {
        self.tables.surface = Some(digest);
    }

    /// Stamps the rows of `output`, the walk of the file `id` that is about
    /// to replace its stored output. A table's rows keep the stamp they had
    /// when they are the rows the stored output has, and take a new one when
    /// they moved or the file had no output.
    pub(crate) fn stamp(&mut self, id: SourceId, output: &mut FileOutput) {
        let old = self.outputs.get(&id);
        let mut next = || {
            self.tables.next += 1;
            self.tables.next
        };
        output.stamps.routes = match old {
            Some(old) if same_rows(&old.routes, &output.routes) => old.stamps.routes,
            _ => next(),
        };
        output.stamps.commands = match old {
            Some(old) if same_rows(&old.commands, &output.commands) => old.stamps.commands,
            _ => next(),
        };
    }
}

/// Whether two files' rows of one table are the same, spans included. The
/// rows are compared by their debug text, which every field of the rows
/// writes in full.
fn same_rows<T: std::fmt::Debug>(old: &T, new: &T) -> bool {
    format!("{old:?}") == format!("{new:?}")
}

/// How many times each kept whole-program table ran its passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableFolds {
    /// The route table's collision, responder and helper-read passes.
    pub routes: usize,
    /// The command table's duplicate-name pass.
    pub commands: usize,
    /// The files whose links were resolved, each counted once per check
    /// that resolved it.
    pub links: usize,
    /// The codec call sites' passes.
    pub codecs: usize,
}

/// Two hashers fed the same debug text, for a 128-bit key. A key that
/// matched by chance would replay a wrong result, so 64 bits are not enough.
pub(crate) struct KeyHasher([std::collections::hash_map::DefaultHasher; 2]);

impl KeyHasher {
    pub(crate) fn new() -> Self {
        use std::hash::Hasher as _;
        let mut second = std::collections::hash_map::DefaultHasher::new();
        second.write_u8(1);
        Self([std::collections::hash_map::DefaultHasher::new(), second])
    }

    /// Hashes `text`, and a separator after it.
    pub(crate) fn write(&mut self, text: std::fmt::Arguments<'_>) {
        use std::fmt::Write as _;
        let _ = std::fmt::write(self, text);
        let _ = self.write_char('\u{0}');
    }

    pub(crate) fn finish(&self) -> [u64; 2] {
        use std::hash::Hasher as _;
        [self.0[0].finish(), self.0[1].finish()]
    }
}

impl std::fmt::Write for KeyHasher {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        use std::hash::Hasher as _;
        for hasher in &mut self.0 {
            hasher.write(text.as_bytes());
        }
        Ok(())
    }
}

/// Each file's result of the link pass ([`crate::links::resolve_files`]),
/// kept with a hash of what the file's link sites read.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptLinks {
    files: FxHashMap<SourceId, LinkPart>,
    resolved: usize,
}

/// What the link pass wrote for one file: the records over its calls and the
/// diagnostics it reported.
#[derive(Clone, Debug)]
pub(crate) struct LinkPart {
    key: Option<[u64; 2]>,
    pub(crate) records: Vec<(nvs_diagnostics::Span, crate::expr_table::ExprInfo)>,
    pub(crate) diags: Vec<Diagnostic>,
}

impl KeptLinks {
    /// The kept result of the file `id`'s links when it was resolved under
    /// `key`, and otherwise the result `resolve` writes, which is kept. A
    /// `None` key matches nothing, so that file is resolved every time.
    pub(crate) fn part(
        &mut self,
        id: SourceId,
        key: Option<[u64; 2]>,
        resolve: impl FnOnce(
            &mut Vec<(nvs_diagnostics::Span, crate::expr_table::ExprInfo)>,
            &mut nvs_diagnostics::Diagnostics,
        ),
    ) -> &LinkPart {
        let held = key.is_some() && self.files.get(&id).is_some_and(|part| part.key == key);
        if !held {
            let mut records = Vec::new();
            let mut scratch = nvs_diagnostics::Diagnostics::new();
            resolve(&mut records, &mut scratch);
            self.resolved += 1;
            self.files.insert(
                id,
                LinkPart {
                    key,
                    records,
                    diags: scratch.take(),
                },
            );
        }
        &self.files[&id]
    }
}

/// The whole-program tables kept as folds, and the counter their stamps
/// are taken from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tables {
    pub(crate) routes: KeptTable,
    pub(crate) commands: KeptTable,
    /// The codec call sites' passes, kept with the program's surface and a
    /// hash of the sites.
    pub(crate) codecs: KeptTable<([u8; 32], [u64; 2])>,
    /// The hash of every surface row of the program the next check runs
    /// over, which its caller gives ([`CheckCache::set_surface`]). A check
    /// takes it, so a check whose caller gave none runs the codec passes.
    pub(crate) surface: Option<[u8; 32]>,
    /// The last stamp given out. It never goes back, so a stamp is never
    /// given to two different sets of rows.
    next: u64,
}

/// The diagnostics a table's passes reported, kept with the key of what
/// they ran over. For the route and command tables the key is the stamps
/// of the rows: one per file, in file order.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptTable<K = Vec<(SourceId, u64)>> {
    key: Option<K>,
    diags: Vec<Diagnostic>,
    folds: usize,
}

impl<K: PartialEq> KeptTable<K> {
    /// Runs `passes` over the table whose key is `key`, unless the passes
    /// already ran under the same key, and reports what they reported.
    pub(crate) fn fold(
        &mut self,
        key: K,
        diags: &mut nvs_diagnostics::Diagnostics,
        passes: impl FnOnce(&mut nvs_diagnostics::Diagnostics),
    ) {
        if self.key.as_ref() != Some(&key) {
            let mut scratch = nvs_diagnostics::Diagnostics::new();
            passes(&mut scratch);
            self.diags = scratch.take();
            self.key = Some(key);
            self.folds += 1;
        }
        diags.extend(self.diags.iter().cloned());
    }

    /// Forgets the kept result, so the next check runs the passes.
    fn forget(&mut self) {
        self.key = None;
        self.diags.clear();
    }
}

/// One file's part of the signatures: what collecting the file alone wrote,
/// and the diagnostics the collection reported.
#[derive(Clone, Debug)]
struct SignaturePart {
    table: SignatureTable,
    diags: Vec<Diagnostic>,
    /// Whether the caller found a read of the part moved.
    stale: bool,
}

/// The signatures a check folded from the parts, and what the fold read
/// besides them: the files in order, the class graph and the extension set.
#[derive(Clone, Debug)]
pub(crate) struct Folded {
    /// What the fold read, shared by every cache that adopts it, so a copy of a
    /// fold copies no class graph.
    inputs: Arc<FoldInputs>,
    pub(crate) table: Arc<SignatureTable>,
}

/// What a fold read besides the parts.
#[derive(Debug)]
struct FoldInputs {
    files: Vec<SourceId>,
    graph: nvs_hir::ClassGraph,
    extensions: Vec<Arc<nvs_ext::manifest::Manifest>>,
}

/// A cache's signature parts and its last fold, shared
/// ([`CheckCache::signatures`]). The language server's index sends them from
/// the job that resolved a graph to each job that checks a part of it, so
/// the workers keep one copy of the graph's signatures and not one each.
#[derive(Clone, Debug, Default)]
pub struct Signatures {
    parts: FxHashMap<SourceId, Arc<SignaturePart>>,
    folded: Option<Folded>,
}

/// Every worker of the language server reads one set of signatures.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<Signatures>();
};

impl Folded {
    /// Whether this fold was made over `files`, `graph` and `extensions`.
    fn over(
        &self,
        files: &[crate::ProgramFile<'_>],
        graph: &nvs_hir::ClassGraph,
        extensions: &[Arc<nvs_ext::manifest::Manifest>],
    ) -> bool {
        let inputs = &*self.inputs;
        inputs.files.len() == files.len()
            && inputs
                .files
                .iter()
                .zip(files)
                .all(|(id, file)| *id == file.src.id())
            && inputs.extensions.len() == extensions.len()
            && inputs
                .extensions
                .iter()
                .zip(extensions)
                .all(|(a, b)| Arc::ptr_eq(a, b))
            && inputs.graph == *graph
    }
}

/// The signatures of a partial check, folded from each file's part.
///
/// A file whose part is current is not collected. A file collected again
/// whose part has the shape it had (`SignatureTable::same_shape`) is put in
/// place of its old part in the last fold, and nothing else runs. Any other
/// change folds every part again: the parts are copied into a seeded table
/// and the passes over the whole program run. The parts' diagnostics are
/// reported in file order, as one pass over the files reports them.
///
/// Two parts that declare one class, or a part that declares a class the
/// native and extension declarations have, cannot be folded, because one
/// pass would have written both into one entry. Then the signatures are
/// built in one pass over every file, as a whole check builds them.
#[expect(
    clippy::too_many_arguments,
    reason = "build_signatures's inputs, and the cache that keeps the parts"
)]
pub(crate) fn fold_signatures(
    files: &[crate::ProgramFile<'_>],
    module: &nvs_hir::Module,
    enums: &crate::enums::EnumTable,
    consts: &crate::consts::ConstTable,
    extensions: &[Arc<nvs_ext::manifest::Manifest>],
    cache: &mut CheckCache,
    interner: &mut crate::ty::TypeInterner,
    diags: &mut nvs_diagnostics::Diagnostics,
) -> (Arc<SignatureTable>, bool) {
    // The seed layers a fresh interner over the native one, which every
    // part's types are interned after.
    let seed = crate::signatures::seeded(extensions, interner);
    let mut folded = cache
        .folded
        .take()
        .filter(|folded| folded.over(files, &module.graph, extensions));
    let mut replaced = Vec::new();
    for file in files {
        let id = file.src.id();
        if cache.parts.get(&id).is_some_and(|part| !part.stale) {
            continue;
        }
        let mut table = SignatureTable::default();
        let mut scratch = nvs_diagnostics::Diagnostics::new();
        if let Some(uses) = crate::signatures::collect_file(
            file,
            files,
            module,
            enums,
            consts,
            true,
            &mut table,
            interner,
            &mut scratch,
        ) {
            table.uses.insert(id, std::sync::Arc::new(uses));
        }
        cache.collected += 1;
        let part = Arc::new(SignaturePart {
            table,
            diags: scratch.take(),
            stale: false,
        });
        match cache.parts.insert(id, part) {
            Some(old) if old.table.same_shape(&cache.parts[&id].table) => replaced.push(id),
            _ => folded = None,
        }
    }
    for file in files {
        diags.extend(cache.parts[&file.src.id()].diags.iter().cloned());
    }
    if let Some(mut folded) = folded {
        // A fold another cache shares is copied before a part replaces one
        // of its own.
        for id in replaced {
            Arc::make_mut(&mut folded.table).replace(id, &cache.parts[&id].table);
        }
        // The cache keeps the fold with the inputs it was made over, so
        // `keep_fold` copies none of them again.
        let table = Arc::clone(&folded.table);
        cache.folded = Some(folded);
        return (table, true);
    }
    let mut table = seed;
    let mut declared: FxHashSet<&nvs_hir::QName> = FxHashSet::default();
    let foldable = files.iter().all(|file| {
        cache.parts[&file.src.id()]
            .table
            .own_classes()
            .all(|qname| table.get(qname).is_none() && declared.insert(qname))
    });
    cache.folds += 1;
    if !foldable {
        // One pass writes every file into one table. Its diagnostics are the
        // parts' again, so they go to a scratch list.
        let mut scratch = nvs_diagnostics::Diagnostics::new();
        let table = crate::signatures::build_signatures(
            files,
            module,
            enums,
            consts,
            extensions,
            true,
            interner,
            &mut scratch,
        );
        return (Arc::new(table), false);
    }
    for file in files {
        table.absorb(&cache.parts[&file.src.id()].table);
    }
    crate::signatures::mark_program(&mut table, &module.graph);
    (Arc::new(table), true)
}

/// Keeps `table`, the signatures `fold_signatures` folded for a check over
/// `files`, for the next check to start from. A table built in one pass is
/// never kept, because a part put in place of another cannot be taken out of
/// an entry two files wrote.
pub(crate) fn keep_fold(
    cache: &mut CheckCache,
    files: &[crate::ProgramFile<'_>],
    module: &nvs_hir::Module,
    extensions: &[Arc<nvs_ext::manifest::Manifest>],
    table: Arc<SignatureTable>,
) {
    // A fold made from the cache's last one is already kept, with its inputs.
    if cache
        .folded
        .as_ref()
        .is_some_and(|folded| Arc::ptr_eq(&folded.table, &table))
    {
        return;
    }
    cache.folded = Some(Folded {
        inputs: Arc::new(FoldInputs {
            files: files.iter().map(|file| file.src.id()).collect(),
            graph: module.graph.clone(),
            extensions: extensions.to_vec(),
        }),
        table,
    });
}
