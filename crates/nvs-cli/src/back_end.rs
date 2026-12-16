//! The back end every command compiles through: every step from a checked program to a placed
//! unit (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
//!
//! [`compile`] lowers the program, reusing each file's lowered part where one is kept in memory,
//! found by the check or stored, emits and places its code, and lowers the whole program and
//! compiles again once where a reused stub fails. It gives the unit, the lowered program, the
//! work it did and the store writes it owes. The front end and the manifest hit stay with each
//! command, because each starts a program differently.
//!
//! Each difference between two commands is a field of [`Settings`], and each command passes
//! what it did before it compiled through here. The server is the first caller. The other
//! commands move onto it one by one, and each adds the values only it uses.
//!
//! **Cost:** nothing past the work it moved. A server's compile keeps the same state, and
//! writes the same records, parts, code and manifest after the swap.

use std::path::Path;
use std::sync::Arc;

use nvs_config::cache::{Digest, EnvHash};

use crate::cache::record::{Found, PartFile, Records};
use crate::cache::{Cache, Kept, Pending, Source, Work};

/// What one command's compile does differently from another's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    /// The kind the program's manifest is written under.
    pub(crate) kind: Kind,
    /// Whether the program's test code is lowered. A test lowering is never linked from parts
    /// yet, so it lowers every file.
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
    /// A server's compile.
    Serve,
}

impl Kind {
    /// The kind's name in the manifest's key.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Serve => "serve",
        }
    }
}

/// How a unit's code is placed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Placement {
    /// Per source file with a call table where [`Settings::keep`] is set, so one file's code
    /// is replaced alone, and as one mapping with direct calls otherwise.
    PerFileWhenKept,
}

/// When the store writes a compile owes are made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Writes {
    /// By the caller, once the unit serves, so a swap waits on no disk write.
    AfterSwap,
}

/// Why a compile lowers every file of the program.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Whole {
    /// A debugger is attached, and the lowering gives every variable a debug slot.
    Debugger,
    /// Statement counts are collected for coverage.
    Coverage,
    /// The process checks every value's type against its declared type.
    TypeChecks,
}

impl Settings {
    /// Whether the unit's code is placed per source file with a call table.
    const fn per_file(self) -> bool {
        match self.placement {
            Placement::PerFileWhenKept => self.keep,
        }
    }

    /// Whether a file's lowered part may be reused.
    pub(crate) const fn reuses_parts(self) -> bool {
        self.keep && self.whole.is_none() && !self.tests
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
    /// The store's environment.
    pub(crate) env: EnvHash,
    /// Decodes every file's facts that the check left encoded. Called before a lowering reads
    /// a file whose part is not reused.
    pub(crate) complete: &'a mut dyn FnMut(&mut crate::Checked) -> Result<(), String>,
    /// Whether the compile is outdated and stops.
    pub(crate) stop: &'a dyn Fn() -> bool,
    /// What the program's manifest is written from, or `None` where none is written.
    pub(crate) manifest: Option<Manifest<'a>>,
}

/// What a compile writes the program's manifest from, past the checked and lowered program.
pub(crate) struct Manifest<'a> {
    pub(crate) entry: &'a Path,
    pub(crate) looked: &'a crate::Looked,
    pub(crate) config: &'a crate::whole::ConfigFiles,
    /// What a server's compile table keeps, or `None` where no manifest can be written.
    pub(crate) served: &'a dyn Fn() -> Option<crate::whole::Served>,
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
}

/// The store writes a compile owes, made at the time [`Settings::writes`] names.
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

/// Compiles `checked` under `settings`: lowers it, reusing every part it can, and emits and
/// places its code. A program whose reused stubs the code generator cannot take is lowered
/// whole and compiled once more.
///
/// # Errors
///
/// [`Error::Message`] where a file's facts do not decode or the compile stopped after the
/// lowering, and [`Error::Codegen`] where the code generator failed.
pub(crate) fn compile(
    checked: &mut crate::Checked,
    settings: Settings,
    input: Input<'_>,
) -> Result<Output, Error> {
    let Input {
        source,
        rows,
        found,
        records,
        cache,
        kept,
        env,
        complete,
        stop,
        manifest,
    } = input;
    let whole = |checked: &crate::Checked| {
        let files = checked.program_files();
        let lower = || {
            let lower = if settings.tests {
                nvs_ir::lower::lower_program_with_tests
            } else {
                nvs_ir::lower::lower_program
            };
            lower(
                nvs_ir::lower::ENTRY_SCRIPT_LABEL,
                &files,
                &checked.exprs,
                &checked.interner,
                &checked.enums,
                &checked.layouts,
            )
        };
        if settings.whole == Some(Whole::Debugger) {
            nvs_ir::lower::with_debug_slots(|| crate::in_place::lower(lower))
        } else {
            crate::in_place::lower(lower)
        }
    };
    let files = checked.program_files();
    let file_count = files.len();
    let texts = crate::cache::unit_digests(&files);
    // Each file is lowered under a key over its text and every row of the program, and a file
    // whose key the last compile kept is linked from its stubs. A program with no rows hash
    // lowers every file.
    let canonical: Vec<Option<std::path::PathBuf>> = files
        .iter()
        .map(|file| crate::cache::record::part_path(file.src, &checked.extensions))
        .collect();
    let keys = rows.filter(|_| settings.reuses_parts()).map(|rows| {
        crate::cache::record::lowering_keys(rows, env, &checked.grants, &files, &texts, &canonical)
    });
    let ids: Vec<nvs_diagnostics::SourceId> = files.iter().map(|file| file.src.id()).collect();
    drop(files);
    let part_files: Option<Vec<PartFile<'_>>> = ids
        .iter()
        .zip(&canonical)
        .map(|(id, path)| Some((*id, path.as_deref()?)))
        .collect();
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
                crate::cache::record::reusable(cache, keys, part_files)
            })
    });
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
                keys,
                reusable,
            )
        })
    });
    drop(files);
    let (lowered, count, stubs) = match reused {
        Some((program, count)) => (program, count, true),
        None => {
            complete(checked).map_err(Error::Message)?;
            (whole(checked), file_count, false)
        }
    };
    // A stop point after the lowering. The caller reads the stop again, so this error is never
    // reported.
    if stop() {
        return Err(Error::Message(String::new()));
    }
    let id: Arc<str> = nvs_config::cache::program_id(&texts, env)
        .to_string()
        .into();
    let unit_for = |lowered: &nvs_ir::Program| {
        crate::cache::unit_for_kept(lowered, source, cache, kept, settings.per_file())
    };
    // A stub the code generator must emit, or any other failure of a program with stubs, lowers
    // the whole program and compiles again.
    let (lowered, count, built) = match unit_for(&lowered) {
        Err(_) if stubs => {
            complete(checked).map_err(Error::Message)?;
            let lowered = whole(checked);
            let built = unit_for(&lowered);
            (lowered, file_count, built)
        }
        built => (lowered, count, built),
    };
    let crate::cache::Built {
        unit,
        work,
        mut kept,
        pending,
        ..
    } = built.map_err(Error::Codegen)?;
    let mut records = records;
    if let (Some(kept), Some(keys)) = (kept.as_mut(), keys.as_deref()) {
        kept.keep_lowering(&lowered, keys);
        // The part of each file lowered now, and the program's, are owed for the next process.
        if count > 0
            && let (Some(cache), Some(part_files)) = (cache, part_files.as_deref())
        {
            let whole = count == file_count;
            crate::cache::record::prepare_parts(
                records.get_or_insert_with(|| Records::new(cache)),
                kept.reusable(),
                keys,
                part_files,
                |key| whole || !reusable.is_some_and(|before| before.holds(key)),
            );
        }
    }
    // The program's manifest, so the next start of it unchanged reads this compile's work.
    let manifest = manifest.zip(cache).and_then(|(start, cache)| {
        let unit = crate::cache::kept_key(&lowered, source, cache, settings.per_file())?;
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
                tests: Vec::new(),
                bundled: crate::whole::Bundled::default(),
                served: Some((start.served)()?),
            },
        )
        .ok()
    });
    let owed = match settings.writes {
        Writes::AfterSwap => Owed {
            pending,
            records,
            manifest,
        },
    };
    Ok(Output {
        unit,
        lowered,
        count,
        id,
        work,
        kept,
        owed,
    })
}
