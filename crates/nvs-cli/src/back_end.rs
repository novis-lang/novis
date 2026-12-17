//! The back end every command compiles through: every step from a checked program to a placed
//! unit (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
//!
//! [`lower`] lowers the program, reusing each file's lowered part where one is kept in memory,
//! found by the check or stored. [`Lowering::emit`] emits and places its code, and lowers the
//! whole program and compiles again once where a reused stub fails. It gives the unit, the
//! lowered program, the work it did and the store writes it owes, or makes them now. [`compile`]
//! is the two steps with the compile's stop test between them. The front end and the manifest
//! hit stay with each command, because each starts a program differently.
//!
//! **Why two steps.** `nvs run --dump-ir` prints the lowering and emits nothing, and `nvs run`
//! reports a configuration that does not resolve after its program's own diagnostics and before
//! any code is emitted. A command that does neither calls [`compile`].
//!
//! Each difference between two commands is a field of [`Settings`], and each command passes
//! what it did before it compiled through here. The server, `nvs run`, `nvs test` and
//! `nvs test --watch` compile through it, a manifest is read through it ([`place_stored`]), and
//! `nvs build --compile` writes its manifest through it ([`write_manifest`]). No other module
//! lowers, emits or places a program, which `only_the_back_end_lowers_emits_and_places_a_program`
//! checks. `nvs check`'s warnings lower and link from its own parts ([`lower_for_check`]), a
//! mutation run's hashes lower whole programs they never emit ([`lower_files`]), and a mutation
//! run's schema compiles through [`compile_lowered`].
//!
//! **Cost:** nothing past the work it moved. A server's compile keeps the same state, and
//! writes the same records, parts, code and manifest after the swap. `nvs run` writes the same
//! code and parts, and its manifest, before its program runs. `nvs test` lowers only the files
//! whose test part the store lacks, where it lowered every file before. **On disk** it writes
//! one test part per file it lowers, beside the file's run part.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_config::cache::{Digest, EnvHash};
use nvs_diagnostics::SourceId;

use crate::cache::record::{Found, PartFile, Records};
use crate::cache::{Cache, Kept, Pending, Source, Work};
use crate::whole::Unwritten;

/// What one command's compile does differently from another's. Each command builds its own
/// with one constructor, and gives its `[regex] backtracking` and why it lowers the whole
/// program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Settings {
    /// The kind the program's manifest is written under.
    pub(crate) kind: Kind,
    /// The configuration's `[regex] backtracking`, which the manifest's key folds: a manifest
    /// hit skips the check, and the policy decides a pattern literal's verdict there
    /// (`crate::whole::prepare`).
    pub(crate) backtracking: nvs_types::Backtracking,
    /// Whether the program's test code is lowered. A test lowering's parts are keyed apart from
    /// a run lowering's, so neither is linked from the other's parts.
    pub(crate) tests: bool,
    /// How the unit's code is placed.
    pub(crate) placement: Placement,
    /// Whether each function's code and each file's lowering are kept for the next compile.
    pub(crate) keep: bool,
    /// When the store writes the compile owes are made.
    pub(crate) writes: Writes,
    /// Why every file is lowered, with no part reused. `None` where parts are reused.
    pub(crate) whole: Option<Whole>,
}

/// The kind a program's manifest is written under, one per way of starting it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// `nvs run`'s compile.
    Run,
    /// A server's compile.
    Serve,
    /// `nvs test`'s compile.
    Test,
    /// `nvs build --compile`'s bundle, which compiles no unit.
    Build,
}

impl Kind {
    /// The kind's name in the manifest's key.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Serve => "serve",
            Self::Test => "test",
            Self::Build => "build",
        }
    }
}

/// How a unit's code is placed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Placement {
    /// As one mapping with direct calls, or per source file with a call table where
    /// `NOVIS_PLACE_PER_FILE` is set (`cache::place_every_unit_per_file`). A unit placed per
    /// file this way is listed under no key a manifest names.
    OneMapping,
    /// Per source file with a call table where [`Settings::keep`] is set, so one file's code
    /// is replaced alone, and as one mapping with direct calls otherwise.
    PerFileWhenKept,
}

/// When the store writes a compile owes are made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Writes {
    /// By the back end, before the compile returns, so the program that runs next starts from
    /// them. [`Work::written`] counts the code it wrote.
    Now,
    /// By the caller, once the unit serves, so a swap waits on no disk write.
    AfterSwap,
}

/// Why a compile lowers every file of the program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Whole {
    /// A production server keeps nothing between compiles, and lowers every file.
    Production,
    /// `--dump-ir` or `--dump-asm` prints the whole lowering.
    Dump,
    /// A debugger is attached, and the lowering gives every variable a debug slot.
    Debugger,
    /// A fault is injected at a call site.
    Fault,
    /// Statement counts are collected for coverage.
    Coverage,
    /// Each mutant of `nvs test --mutate` is compiled from the whole lowering.
    Mutation,
    /// The process checks every value's type against its declared type.
    TypeChecks,
}

impl Settings {
    /// `nvs run`'s: one mapping, nothing kept, and every write made before the program runs.
    pub(crate) const fn run(backtracking: nvs_types::Backtracking, whole: Option<Whole>) -> Self {
        Self {
            kind: Kind::Run,
            backtracking,
            tests: false,
            placement: Placement::OneMapping,
            keep: false,
            writes: Writes::Now,
            whole,
        }
    }

    /// A server's: no test code, and writes after the swap. Under `incremental`, each
    /// function's code and each file's lowering are kept and placed per file. Without it, the
    /// compile is a production one and lowers the whole program.
    pub(crate) const fn serve(
        backtracking: nvs_types::Backtracking,
        incremental: bool,
        whole: Option<Whole>,
    ) -> Self {
        Self {
            kind: Kind::Serve,
            backtracking,
            tests: false,
            placement: Placement::PerFileWhenKept,
            keep: incremental,
            writes: Writes::AfterSwap,
            whole: match whole {
                None if !incremental => Some(Whole::Production),
                whole => whole,
            },
        }
    }

    /// `nvs test`'s: test code lowered, one mapping, nothing kept, and every write made once the
    /// suite's unit is built.
    pub(crate) const fn test(backtracking: nvs_types::Backtracking, whole: Option<Whole>) -> Self {
        Self {
            kind: Kind::Test,
            backtracking,
            tests: true,
            placement: Placement::OneMapping,
            keep: false,
            writes: Writes::Now,
            whole,
        }
    }

    /// These settings under `nvs test --watch`: each function's code and each file's lowering
    /// kept for the next pass, and the code placed per file with a call table, so one file's
    /// code is replaced alone. **Memory:** the kept code and lowering of the one watched
    /// program, about what a development server keeps for it, freed when the watch ends.
    pub(crate) const fn watched(self) -> Self {
        Self {
            keep: true,
            placement: Placement::PerFileWhenKept,
            ..self
        }
    }

    /// Whether the unit's code is placed per source file with a call table.
    fn per_file(self) -> bool {
        match self.placement {
            Placement::OneMapping => crate::cache::places_per_file(),
            Placement::PerFileWhenKept => self.keep,
        }
    }

    /// Whether the lowering includes test code.
    pub(crate) const fn lowers_tests(self) -> nvs_ir::lower::Tests {
        if self.tests {
            nvs_ir::lower::Tests::Lower
        } else {
            nvs_ir::lower::Tests::Omit
        }
    }

    /// The lowering a part of this compile is keyed under: with test code or without, and
    /// placed per file or in one mapping.
    pub(crate) fn lowers(self) -> crate::cache::record::Lowers {
        crate::cache::record::Lowers::emitting(self.lowers_tests(), self.per_file())
    }

    /// Whether a file's lowered part may be reused.
    pub(crate) const fn reuses_parts(self) -> bool {
        self.whole.is_none()
    }

    /// The key the unit's code list is stored under, which its manifest names, or why there
    /// is none.
    fn unit_key(
        self,
        lowered: &nvs_ir::Program,
        source: Source,
        cache: &Cache,
    ) -> Result<Digest, Unwritten> {
        let key = match self.placement {
            Placement::OneMapping => crate::cache::listed_key(lowered, source, cache),
            Placement::PerFileWhenKept => {
                crate::cache::kept_key(lowered, source, cache, self.per_file())
            }
        };
        key.ok_or_else(|| {
            Unwritten::NotStored(crate::cache::unlisted(lowered).unwrap_or("unlisted"))
        })
    }
}

/// What a compile needs past the checked program, and past the state a command keeps.
pub(crate) struct Input<'a> {
    /// The program's source, which its unit is keyed on.
    pub(crate) source: Source,
    /// The hash of every row of the program, where the check gave one.
    pub(crate) rows: Option<[u8; 32]>,
    /// The lowered parts the check found in the store.
    pub(crate) found: Option<Found>,
    /// The check records the front end owes the store.
    pub(crate) records: Option<Records>,
    /// The store, where one is open.
    pub(crate) cache: Option<&'a Cache>,
    /// The code and lowering kept from the last compile of this program.
    pub(crate) kept: Option<&'a Kept>,
    /// The store's environment, which each file's lowering key is computed under. `None` where
    /// no part can be found, with no store and nothing kept, and then every file is lowered.
    pub(crate) env: Option<EnvHash>,
}

/// What [`Lowering::emit`] needs past the lowering.
pub(crate) struct Emit<'a> {
    /// Decodes every file's facts that the check left encoded. Called before a lowering reads
    /// a file whose part is not reused.
    pub(crate) complete: &'a mut dyn FnMut(&mut crate::Checked) -> Result<(), String>,
    /// The environment the program id `Core\Program::id()` gives is computed under.
    pub(crate) id_env: EnvHash,
    /// What the program's manifest is written from, or `None` where none is written.
    pub(crate) manifest: Option<Manifest<'a>>,
}

/// What a compile writes the program's manifest from, past the checked and lowered program.
pub(crate) struct Manifest<'a> {
    pub(crate) entry: &'a Path,
    pub(crate) looked: &'a crate::Looked,
    pub(crate) config: &'a crate::whole::ConfigFiles,
    /// What a server's compile table keeps, or `None` where no manifest can be written. `None`
    /// itself for every start but a server's.
    pub(crate) served: Option<&'a dyn Fn() -> Option<crate::whole::Served>>,
}

/// A lowered program, before its code is emitted.
pub(crate) struct Lowering<'a> {
    settings: Settings,
    /// The lowered program. Its reused files are stubs.
    pub(crate) program: nvs_ir::Program,
    /// How many files were lowered now.
    pub(crate) count: usize,
    /// Whether any file's part was reused.
    stubs: bool,
    file_count: usize,
    texts: Vec<Digest>,
    /// Each file's lowering key, where parts are reused.
    keys: Option<Vec<[u8; 32]>>,
    canonical: Vec<Option<PathBuf>>,
    ids: Vec<SourceId>,
    /// The parts the check found or the store gave.
    stored: Option<nvs_ir::lower::Reusable>,
    source: Source,
    cache: Option<&'a Cache>,
    kept: Option<&'a Kept>,
    records: Option<Records>,
}

/// What a compile built.
pub(crate) struct Output {
    pub(crate) unit: nvs_codegen::Unit,
    pub(crate) lowered: nvs_ir::Program,
    /// How many files were lowered now.
    pub(crate) count: usize,
    /// The program id `Core\Program::id()` gives.
    pub(crate) id: Arc<str>,
    pub(crate) work: Work,
    /// The code and lowering to keep for the next compile, under [`Settings::keep`].
    pub(crate) kept: Option<Kept>,
    pub(crate) owed: Owed,
    /// Why no manifest was written or is owed, where the compile was given a [`Manifest`].
    pub(crate) unwritten: Option<Unwritten>,
    /// This thread's file-system counts when the compile's own work ended, before its manifest
    /// was prepared. A `--count` line prints them, so it counts the compile and not the
    /// manifest's hashing and write.
    pub(crate) files: nvs_diagnostics::work::FileWork,
}

/// The store writes a compile owes, made at the time [`Settings::writes`] names. Empty under
/// [`Writes::Now`], whose writes are made.
#[derive(Default)]
pub(crate) struct Owed {
    /// Each function's code, its list and its hint.
    pub(crate) pending: Option<Pending>,
    /// The check records and the lowered parts.
    pub(crate) records: Option<Records>,
    /// The program's manifest, its reads taken and its encode owed. The caller keeps the
    /// checked and lowered program until it is finished ([`crate::whole::Later::finish`]).
    pub(crate) manifest: Option<crate::whole::Later>,
}

/// Why a compile built nothing.
pub(crate) enum Error {
    /// The message the program's requests are answered with. Empty where the compile stopped.
    Message(String),
    /// The code generator failed.
    Codegen(nvs_codegen::CodegenError),
}

/// Compiles `checked` under `settings`: [`lower`], then [`Lowering::emit`]. `stop` is read
/// between the two.
///
/// # Errors
///
/// [`Error::Message`] where a file's facts do not decode or the compile stopped after the
/// lowering, and [`Error::Codegen`] where the code generator failed.
pub(crate) fn compile(
    checked: &mut crate::Checked,
    settings: Settings,
    input: Input<'_>,
    stop: &dyn Fn() -> bool,
    emit: Emit<'_>,
) -> Result<Output, Error> {
    let lowering = lower(checked, settings, input, emit.complete)?;
    // A stop point after the lowering. The caller reads the stop again, so this error is never
    // reported.
    if stop() {
        return Err(Error::Message(String::new()));
    }
    lowering.emit(checked, emit)
}

/// What a lowering reads past the files: the check's tables.
pub(crate) struct Tables<'a> {
    pub(crate) exprs: &'a nvs_types::expr_table::ExprTypeTable,
    pub(crate) interner: &'a nvs_types::ty::TypeInterner,
    pub(crate) enums: &'a nvs_types::EnumTable,
    pub(crate) layouts: &'a nvs_types::layout::ClassLayoutTable,
}

/// Every file of `files` lowered, with test code under `tests`, and under none of the process's
/// switches. `nvs check`'s comparison with its per-file warnings and a mutation run's hash of
/// the unchanged program read it. Neither emits the lowering.
pub(crate) fn lower_files(
    files: &[nvs_types::ProgramFile<'_>],
    tables: &Tables<'_>,
    tests: nvs_ir::lower::Tests,
) -> nvs_ir::Program {
    nvs_ir::lower::lower_program_reusing(
        nvs_ir::lower::ENTRY_SCRIPT_LABEL,
        files,
        tables.exprs,
        tables.interner,
        tables.enums,
        tables.layouts,
        tests,
        None,
    )
    .expect("with nothing reusable, every file is lowered")
    .0
}

/// Where `nvs check` finds and keeps the lowered parts of its program: the store, each file's
/// check lowering key ([`crate::cache::record::Lowers::Check`]), each file's id and part path,
/// and the parts the check found under those keys.
pub(crate) struct CheckParts<'a> {
    pub(crate) cache: &'a Cache,
    pub(crate) keys: Vec<[u8; 32]>,
    pub(crate) files: Vec<(SourceId, PathBuf)>,
    pub(crate) found: Option<Found>,
}

/// `nvs check`'s copy, form, reread and hand-cut rows, and the number of files it lowered for
/// them. It lowers each file whose check part `parts` lacks and links the kept parts. Where no
/// part is found or the link gives up, it calls `complete`, which gives the tables the facts of
/// every file, and lowers every file. It writes the part of each file it lowered and the
/// program's part. Each stub of a part carries [`nvs_ir::Function::check_digest`].
///
/// **What it spends:** a cold check holds the whole program's IR once, about 44 bytes per
/// source byte more at its peak than [`nvs_ir::lower::warnings_by_file`], which lowers some
/// files up to three times. A check after an edit lowers only the files it reached.
///
/// # Errors
///
/// The message `complete` gives where a stored record's facts do not decode.
pub(crate) fn lower_for_check(
    files: &[nvs_types::ProgramFile<'_>],
    exprs: &mut nvs_types::expr_table::ExprTypeTable,
    interner: &mut Arc<nvs_types::ty::TypeInterner>,
    enums: &nvs_types::EnumTable,
    layouts: &nvs_types::layout::ClassLayoutTable,
    parts: CheckParts<'_>,
    complete: impl FnOnce(
        &mut nvs_types::expr_table::ExprTypeTable,
        &mut Arc<nvs_types::ty::TypeInterner>,
    ) -> Result<(), String>,
) -> Result<(nvs_ir::lower::Warned, usize), String> {
    let CheckParts {
        cache,
        keys,
        files: part_files,
        found,
    } = parts;
    let before = found.and_then(|found| found.reusable_under(&keys));
    let reused = before.as_ref().and_then(|before| {
        nvs_ir::lower::lower_program_reusing(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            files,
            exprs,
            interner,
            enums,
            layouts,
            nvs_ir::lower::Tests::Omit,
            Some((&keys, before)),
        )
    });
    let whole = reused.is_none();
    let (program, count) = match reused {
        Some(reused) => reused,
        None => {
            complete(exprs, interner)?;
            let tables = Tables {
                exprs,
                interner,
                enums,
                layouts,
            };
            (
                lower_files(files, &tables, nvs_ir::lower::Tests::Omit),
                files.len(),
            )
        }
    };
    if count > 0 {
        let digests: rustc_hash::FxHashMap<&str, [u8; 32]> = program
            .functions
            .iter()
            .map(|function| (&*function.name, function.check_digest()))
            .collect();
        let now = program.reusable(&keys, |name| digests.get(name).copied());
        drop(digests);
        let mut records = Records::new(cache);
        let borrowed: Vec<PartFile<'_>> = part_files
            .iter()
            .map(|(id, path)| (*id, path.as_path()))
            .collect();
        crate::cache::record::prepare_parts(
            &mut records,
            &now,
            &keys,
            &borrowed,
            crate::cache::record::Lowers::Check,
            |key| whole || !before.as_ref().is_some_and(|before| before.holds(key)),
        );
        records.write();
    }
    Ok((nvs_ir::lower::Warned::of_program(&program), count))
}

/// The unit of `program`, lowered whole elsewhere, with no store and nothing kept. A mutation
/// run's schema is the one caller. Its unit has the mutant switch, which only a whole-program
/// compile builds (`cache::unit_for_kept`).
///
/// # Errors
///
/// The code generator's.
pub(crate) fn compile_lowered(
    program: &nvs_ir::Program,
    source: Source,
) -> Result<nvs_codegen::Unit, nvs_codegen::CodegenError> {
    crate::cache::unit_for_kept(program, source, None, None, false).map(|built| built.unit)
}

/// The unit a manifest names under `key`, placed for `view` as `settings` place it, with what
/// the load did and the code to keep. A server under `[opcache] incremental` places it per
/// source file and keeps it. Every other start loads it as one mapping, or per file where
/// `nvs test --watch` wrote it that way, and keeps nothing. `None` where any part is missing or
/// fails its check.
///
/// Cost: a unit placed per file that a one-mapping start loads is read twice, once as one
/// mapping, which fails, and once per file.
pub(crate) fn place_stored(
    view: &nvs_ir::Program,
    cache: &Cache,
    key: Digest,
    settings: Settings,
) -> Option<(nvs_codegen::Unit, Work, Option<Kept>)> {
    match settings.placement {
        Placement::PerFileWhenKept => crate::cache::kept_unit(view, cache, key, settings.keep),
        Placement::OneMapping => crate::cache::listed_unit(view, cache, key)
            .or_else(|| {
                crate::cache::kept_unit(view, cache, key, true).map(|(unit, work, _)| (unit, work))
            })
            .map(|(unit, work)| (unit, work, None)),
    }
}

/// Writes the manifest of a clean `start` as `kind` into `cache` now. Why none was written
/// comes back, for `whole::report_unwritten`.
///
/// Cost: [`crate::whole::prepare`]'s, and one store write by rename.
pub(crate) fn write_manifest(
    cache: &Cache,
    kind: Kind,
    backtracking: nvs_types::Backtracking,
    start: crate::whole::Start<'_>,
) -> Result<(), Unwritten> {
    let (key, manifest) = crate::whole::prepare(cache, kind.name(), backtracking, start)?;
    crate::cache::manifest::write(cache, key, &manifest)
}

/// Every file of `checked` lowered, with debug slots under [`Whole::Debugger`].
fn lower_whole(checked: &crate::Checked, settings: Settings) -> nvs_ir::Program {
    let files = checked.program_files();
    let tables = Tables {
        exprs: &checked.exprs,
        interner: &checked.interner,
        enums: &checked.enums,
        layouts: &checked.layouts,
    };
    let lower = || lower_files(&files, &tables, settings.lowers_tests());
    if settings.whole == Some(Whole::Debugger) {
        nvs_ir::lower::with_debug_slots(|| crate::in_place::lower(lower))
    } else {
        crate::in_place::lower(lower)
    }
}

/// Lowers `checked` under `settings`, reusing every part it can.
///
/// # Errors
///
/// [`Error::Message`] where a file's facts do not decode.
pub(crate) fn lower<'a>(
    checked: &mut crate::Checked,
    settings: Settings,
    input: Input<'a>,
    complete: &mut dyn FnMut(&mut crate::Checked) -> Result<(), String>,
) -> Result<Lowering<'a>, Error> {
    let Input {
        source,
        rows,
        found,
        records,
        cache,
        kept,
        env,
    } = input;
    let files = checked.program_files();
    let file_count = files.len();
    let texts = crate::cache::unit_digests(&files);
    // Each file is lowered under a key over its text and every row of the program, and a file
    // whose key the last compile kept or stored is linked from its stubs. A program with no
    // rows hash, or with nowhere to find a part, lowers every file.
    let canonical: Vec<Option<PathBuf>> = files
        .iter()
        .map(|file| crate::cache::record::part_path(file.src, &checked.extensions))
        .collect();
    let keys = rows
        .zip(env)
        .filter(|_| settings.reuses_parts())
        .map(|(rows, env)| {
            crate::cache::record::lowering_keys(
                rows,
                env,
                &checked.grants,
                &files,
                &texts,
                &canonical,
                settings.lowers(),
            )
        });
    let ids: Vec<SourceId> = files.iter().map(|file| file.src.id()).collect();
    drop(files);
    let part_files = part_files(&ids, &canonical);
    // With no lowering kept in memory, as in a new process or after a start from the manifest,
    // each file's lowered part comes from the store. Where the check found the parts, it decoded
    // the facts only of the files they lack, so the lowering reads exactly those parts, or every
    // file's facts are decoded first.
    let holds_lowering = kept.is_some_and(Kept::holds_lowering);
    let found = found
        .zip(keys.as_deref())
        .filter(|_| !holds_lowering)
        .and_then(|(found, keys)| found.reusable_under(keys));
    if found.is_none() {
        complete(checked).map_err(Error::Message)?;
    }
    let stored = found.or_else(|| {
        keys.as_deref()
            .zip(cache)
            .zip(part_files.as_deref())
            .filter(|_| !holds_lowering)
            .and_then(|((keys, cache), part_files)| {
                crate::cache::record::reusable(cache, keys, part_files, settings.lowers())
            })
    });
    drop(part_files);
    let reusable = kept
        .filter(|_| holds_lowering)
        .map(Kept::reusable)
        .or(stored.as_ref());
    let files = checked.program_files();
    let reused = keys.as_deref().zip(reusable).and_then(|(keys, reusable)| {
        crate::in_place::lower(|| {
            nvs_ir::lower::lower_program_reusing(
                nvs_ir::lower::ENTRY_SCRIPT_LABEL,
                &files,
                &checked.exprs,
                &checked.interner,
                &checked.enums,
                &checked.layouts,
                settings.lowers_tests(),
                Some((keys, reusable)),
            )
        })
    });
    drop(files);
    let (program, count, stubs) = match reused {
        Some((program, count)) => (program, count, true),
        None => {
            complete(checked).map_err(Error::Message)?;
            (lower_whole(checked, settings), file_count, false)
        }
    };
    Ok(Lowering {
        settings,
        program,
        count,
        stubs,
        file_count,
        texts,
        keys,
        canonical,
        ids,
        stored,
        source,
        cache,
        kept,
        records,
    })
}

/// Each file's id and canonical path, or `None` where a file has no path a part is stored under.
fn part_files<'p>(ids: &[SourceId], canonical: &'p [Option<PathBuf>]) -> Option<Vec<PartFile<'p>>> {
    ids.iter()
        .zip(canonical)
        .map(|(id, path)| Some((*id, path.as_deref()?)))
        .collect()
}

/// A manifest a compile prepared: finished under [`Writes::Now`], and with its encode owed
/// under [`Writes::AfterSwap`].
enum Prepared {
    Now((Digest, crate::cache::manifest::Manifest)),
    Later(crate::whole::Later),
}

impl Lowering<'_> {
    /// Emits and places the lowered program's code. A program whose reused stubs the code
    /// generator cannot take is lowered whole and compiled once more.
    ///
    /// # Errors
    ///
    /// [`Error::Message`] where a file's facts do not decode, and [`Error::Codegen`] where the
    /// code generator failed.
    pub(crate) fn emit(
        self,
        checked: &mut crate::Checked,
        emit: Emit<'_>,
    ) -> Result<Output, Error> {
        let Self {
            settings,
            program: lowered,
            count,
            stubs,
            file_count,
            texts,
            keys,
            canonical,
            ids,
            stored,
            source,
            cache,
            kept,
            records,
        } = self;
        let Emit {
            complete,
            id_env,
            manifest,
        } = emit;
        let reusable = kept
            .filter(|kept| kept.holds_lowering())
            .map(Kept::reusable)
            .or(stored.as_ref());
        let id: Arc<str> = nvs_config::cache::program_id(&texts, id_env)
            .to_string()
            .into();
        let unit_for = |lowered: &nvs_ir::Program| {
            crate::cache::unit_for_kept(lowered, source, cache, kept, settings.per_file())
        };
        // A stub the code generator must emit, or any other failure of a program with stubs,
        // lowers the whole program and compiles again.
        let (lowered, count, built) = match unit_for(&lowered) {
            Err(_) if stubs && lowered.functions.iter().any(nvs_ir::Function::is_stub) => {
                complete(checked).map_err(Error::Message)?;
                let lowered = lower_whole(checked, settings);
                let built = unit_for(&lowered);
                (lowered, file_count, built)
            }
            built => (lowered, count, built),
        };
        let crate::cache::Built {
            unit,
            mut work,
            mut kept,
            mut pending,
            ..
        } = built.map_err(Error::Codegen)?;
        // Written before the parts, whose IR digests a compile that keeps nothing reads from
        // the code records written beside the list.
        if settings.writes == Writes::Now {
            work.written = pending.take().map_or(0, |pending| {
                let written = pending.write();
                cache.inspect(|cache| cache.roll());
                written
            });
        }
        let mut records = records;
        let whole = count == file_count;
        let parts = crate::steps::start(crate::steps::Step::Parts);
        // The part of each file lowered now, and the program's, are owed for the next process.
        if let (Some(keys), Some(cache), Some(part_files)) =
            (keys.as_deref(), cache, part_files(&ids, &canonical))
            && count > 0
        {
            let owed = |key: &[u8; 32]| whole || !reusable.is_some_and(|before| before.holds(key));
            if let Some(kept) = kept.as_mut() {
                kept.keep_lowering(&lowered, keys);
                crate::cache::record::prepare_parts(
                    records.get_or_insert_with(|| Records::new(cache)),
                    kept.reusable(),
                    keys,
                    &part_files,
                    settings.lowers(),
                    owed,
                );
            } else if let Some(parts) = settings
                .unit_key(&lowered, source, cache)
                .ok()
                .and_then(|listed| crate::cache::record::listed(&lowered, cache, listed, keys))
            {
                crate::cache::record::prepare_parts(
                    records.get_or_insert_with(|| Records::new(cache)),
                    &parts,
                    keys,
                    &part_files,
                    settings.lowers(),
                    owed,
                );
            }
        } else if let (Some(kept), Some(keys)) = (kept.as_mut(), keys.as_deref()) {
            kept.keep_lowering(&lowered, keys);
        }
        drop(parts);
        if settings.writes == Writes::Now
            && let Some(records) = records.take()
        {
            records.write();
        }
        let files = nvs_diagnostics::work::so_far();
        // The program's manifest, so the next start of it unchanged reads this compile's work.
        // Its reads are taken here, before the caller's compare. A write after the swap is
        // encoded after it too, which keeps the encode off the compile.
        let manifest = manifest.zip(cache).map(|(start, cache)| {
            let _manifest = crate::steps::start(crate::steps::Step::Manifest);
            let unit = settings.unit_key(&lowered, source, cache)?;
            let served = match start.served {
                Some(served) => Some(served().ok_or(Unwritten::NotWhole("unserved"))?),
                None => None,
            };
            let start = |tests| crate::whole::Start {
                entry: start.entry,
                looked: start.looked,
                config: start.config,
                checked,
                compiled: Some(crate::whole::Compiled {
                    program: &lowered,
                    unit,
                }),
                id: id.to_string(),
                tests,
                bundled: crate::whole::Bundled::default(),
                served,
            };
            let (kind, backtracking) = (settings.kind.name(), settings.backtracking);
            match settings.writes {
                Writes::Now => {
                    let tests = if settings.tests {
                        crate::runner::test_classes(&checked.exprs)
                    } else {
                        Vec::new()
                    };
                    crate::whole::prepare(cache, kind, backtracking, start(tests))
                        .map(Prepared::Now)
                }
                Writes::AfterSwap => crate::whole::later(
                    cache,
                    kind,
                    backtracking,
                    start(Vec::new()),
                    unit,
                    settings.tests,
                )
                .map(Prepared::Later),
            }
        });
        let (owed, unwritten) = match settings.writes {
            Writes::Now => {
                let unwritten = manifest.zip(cache).and_then(|(manifest, cache)| {
                    manifest
                        .and_then(|prepared| match prepared {
                            Prepared::Now((key, manifest)) => {
                                crate::cache::manifest::write(cache, key, &manifest)
                            }
                            Prepared::Later(_) => Ok(()),
                        })
                        .err()
                });
                (Owed::default(), unwritten)
            }
            Writes::AfterSwap => {
                let (manifest, unwritten) = match manifest {
                    Some(Ok(Prepared::Later(later))) => (Some(later), None),
                    Some(Ok(Prepared::Now(_))) | None => (None, None),
                    Some(Err(why)) => (None, Some(why)),
                };
                (
                    Owed {
                        pending,
                        records,
                        manifest,
                    },
                    unwritten,
                )
            }
        };
        Ok(Output {
            unit,
            lowered,
            count,
            id,
            work,
            kept,
            owed,
            unwritten,
            files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Placement, Settings, Whole, Writes};

    /// The policy every row below is built under. The policy changes no column of a row.
    const ALLOW: nvs_types::Backtracking = nvs_types::Backtracking::Allow;

    /// The calls only this module makes: the lowering entry, the unit's emit and placement, and
    /// the writers of the parts and the manifest.
    const CALLS: [&str; 6] = [
        "lower_program_reusing(",
        "unit_for(",
        "unit_for_counted(",
        "unit_for_kept(",
        "prepare_parts(",
        "whole::prepare(",
    ];

    /// Each line of `text` outside a `#[cfg(test)]` item and outside a comment that calls one
    /// of [`CALLS`], with the call. A function's own definition is not a call.
    fn calls_outside_tests(text: &str) -> Vec<(usize, &'static str)> {
        let mut found = Vec::new();
        // 0: in code, 1: after `#[cfg(test)]`, 2: in the item it names.
        let mut state = 0;
        let mut depth = 0_i64;
        let mut opened = false;
        for (at, line) in (1..).zip(text.lines()) {
            let code = line.split("//").next().unwrap_or_default();
            let trimmed = code.trim();
            if state == 0 && trimmed == "#[cfg(test)]" {
                state = 1;
                continue;
            }
            if state == 1 && trimmed.starts_with("#[") {
                continue;
            }
            if state >= 1 {
                state = 2;
                let opens = i64::try_from(code.matches('{').count()).unwrap_or_default();
                let closes = i64::try_from(code.matches('}').count()).unwrap_or_default();
                depth += opens - closes;
                opened |= opens > 0;
                if (opened && depth <= 0) || (!opened && trimmed.ends_with(';')) {
                    state = 0;
                    depth = 0;
                    opened = false;
                }
                continue;
            }
            for call in CALLS {
                if code.contains(call) && !code.contains(&format!("fn {call}")) {
                    found.push((at, call));
                }
            }
        }
        found
    }

    #[test]
    fn only_the_back_end_lowers_emits_and_places_a_program() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut read = 0;
        let mut dirs = vec![src.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir)
                .expect("the crate's sources")
                .flatten()
            {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") || path.ends_with("back_end.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("a source file reads");
                read += 1;
                for (line, call) in calls_outside_tests(&text) {
                    let shown = path
                        .strip_prefix(&src)
                        .unwrap_or(&path)
                        .display()
                        .to_string();
                    found.push(format!("{shown}:{line} calls {call}"));
                }
            }
        }
        assert!(read > 10, "the crate's sources were read: {read} file(s)");
        assert!(
            found.is_empty(),
            "only `back_end.rs` lowers, emits and places a program:\n{}",
            found.join("\n")
        );
        // The scan sees a call, and skips a test item and a definition.
        let probe = "fn unit_for(x) {}\nlet a = unit_for(b);\n#[cfg(test)]\nfn t() {\n    \
                     unit_for(c);\n}\n// unit_for(d)\n";
        assert_eq!(calls_outside_tests(probe), vec![(2, "unit_for(")]);
    }

    #[test]
    fn each_command_compiles_with_the_settings_it_passed() {
        let row = |settings: Settings| {
            (
                settings.kind.name(),
                settings.tests,
                settings.placement,
                settings.keep,
                settings.writes,
                settings.whole,
            )
        };
        // The table of `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`'s paragraph
        // on the one back end, one row per command.
        assert_eq!(
            row(Settings::run(ALLOW, None)),
            (
                "run",
                false,
                Placement::OneMapping,
                false,
                Writes::Now,
                None
            )
        );
        assert_eq!(
            row(Settings::serve(ALLOW, true, None)),
            (
                "serve",
                false,
                Placement::PerFileWhenKept,
                true,
                Writes::AfterSwap,
                None
            )
        );
        assert_eq!(
            row(Settings::serve(ALLOW, false, None)),
            (
                "serve",
                false,
                Placement::PerFileWhenKept,
                false,
                Writes::AfterSwap,
                Some(Whole::Production)
            )
        );
        assert_eq!(
            row(Settings::test(ALLOW, None)),
            (
                "test",
                true,
                Placement::OneMapping,
                false,
                Writes::Now,
                None
            )
        );
        assert_eq!(
            row(Settings::test(ALLOW, None).watched()),
            (
                "test",
                true,
                Placement::PerFileWhenKept,
                true,
                Writes::Now,
                None
            )
        );
        assert_eq!(Kind::Build.name(), "build");

        // Where each command's code is placed per file.
        assert!(Settings::serve(ALLOW, true, None).per_file());
        assert!(!Settings::serve(ALLOW, false, None).per_file());
        assert!(Settings::test(ALLOW, None).watched().per_file());

        // A reason to lower the whole program is the caller's, and stops every part's reuse.
        assert_eq!(
            Settings::serve(ALLOW, false, Some(Whole::Coverage)).whole,
            Some(Whole::Coverage)
        );
        assert_eq!(
            Settings::test(ALLOW, Some(Whole::Mutation)).watched().whole,
            Some(Whole::Mutation)
        );
        assert!(!Settings::run(ALLOW, Some(Whole::Dump)).reuses_parts());
        assert!(!Settings::serve(ALLOW, false, None).reuses_parts());
        assert!(Settings::serve(ALLOW, true, None).reuses_parts());
        assert!(Settings::test(ALLOW, None).reuses_parts());
        assert!(matches!(
            Settings::test(ALLOW, None).lowers_tests(),
            nvs_ir::lower::Tests::Lower
        ));
        assert!(matches!(
            Settings::run(ALLOW, None).lowers_tests(),
            nvs_ir::lower::Tests::Omit
        ));
    }
}
