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
//! what it did before it compiled through here. The server, `nvs run` and `nvs test` are the
//! callers so far. The other commands move onto it one by one, and each adds the values only it
//! uses.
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

/// What one command's compile does differently from another's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    /// The kind the program's manifest is written under.
    pub(crate) kind: Kind,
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
}

impl Kind {
    /// The kind's name in the manifest's key.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Serve => "serve",
            Self::Test => "test",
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
    /// The program's manifest under its key.
    pub(crate) manifest: Option<(Digest, crate::cache::manifest::Manifest)>,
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

/// Every file of `checked` lowered, with debug slots under [`Whole::Debugger`].
fn lower_whole(checked: &crate::Checked, settings: Settings) -> nvs_ir::Program {
    let files = checked.program_files();
    let lower = || {
        nvs_ir::lower::lower_program_reusing(
            nvs_ir::lower::ENTRY_SCRIPT_LABEL,
            &files,
            &checked.exprs,
            &checked.interner,
            &checked.enums,
            &checked.layouts,
            settings.lowers_tests(),
            None,
        )
        .expect("with nothing reusable, every file is lowered")
        .0
    };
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
                settings.lowers_tests(),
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
                crate::cache::record::reusable(cache, keys, part_files, settings.lowers_tests())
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
                    settings.lowers_tests(),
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
                    settings.lowers_tests(),
                    owed,
                );
            }
        } else if let (Some(kept), Some(keys)) = (kept.as_mut(), keys.as_deref()) {
            kept.keep_lowering(&lowered, keys);
        }
        if settings.writes == Writes::Now
            && let Some(records) = records.take()
        {
            records.write();
        }
        let files = nvs_diagnostics::work::so_far();
        // The program's manifest, so the next start of it unchanged reads this compile's work.
        let manifest = manifest.zip(cache).map(|(start, cache)| {
            let unit = settings.unit_key(&lowered, source, cache)?;
            let served = match start.served {
                Some(served) => Some(served().ok_or(Unwritten::NotWhole("unserved"))?),
                None => None,
            };
            crate::whole::prepare(
                cache,
                settings.kind.name(),
                crate::whole::Start {
                    entry: start.entry,
                    looked: start.looked,
                    config: start.config,
                    checked,
                    compiled: Some(crate::whole::Compiled {
                        program: &lowered,
                        unit,
                    }),
                    id: id.to_string(),
                    tests: if settings.tests {
                        crate::runner::test_classes(&checked.exprs)
                    } else {
                        Vec::new()
                    },
                    bundled: crate::whole::Bundled::default(),
                    served,
                },
            )
        });
        let (owed, unwritten) = match settings.writes {
            Writes::Now => {
                let unwritten = manifest.zip(cache).and_then(|(manifest, cache)| {
                    manifest
                        .and_then(|(key, manifest)| {
                            crate::cache::manifest::write(cache, key, &manifest)
                        })
                        .err()
                });
                (Owed::default(), unwritten)
            }
            Writes::AfterSwap => {
                let (manifest, unwritten) = match manifest {
                    Some(Ok(manifest)) => (Some(manifest), None),
                    Some(Err(why)) => (None, Some(why)),
                    None => (None, None),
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
