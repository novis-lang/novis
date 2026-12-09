//! A start's side of a program's manifest (`cache::manifest`): what a clean start writes, so the
//! next start of the same unchanged program parses, checks and lowers no file
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! The manifest's `tables` section is [`Tables`], written by `nvs_types::record`'s codec over
//! the program's source files in the manifest's read order. It holds what a start reads from the
//! check after the unit is built: the route and command tables, the warnings the check printed,
//! the spans of the `secret` literals the source map hides
//! (`rule:security/redaction-reaches-the-tools-own-renderings`), the query and copy site rows,
//! what `runner::UnderTest` reads, for `nvs test` the test classes the suite runs
//! (`runner::TestClass`), and for `nvs build --compile` the path of each file the bundle
//! carries, in the bundle's order. It also holds the working directory and the entry as the
//! command line gave it. A start from another directory, or with the entry written another way,
//! names its files another way, so it misses and prints what a cold start prints.
//!
//! **`nvs build --compile` compiles no unit**, so its manifest names none and has no load view.
//! Each file it carries that is not a source file is a `file` read, and each folder its autoload
//! roots listed is a listed folder, so an edit to any of them, or a new file in one of the
//! folders, misses.
//!
//! **No manifest is written** for a program with an error, a program whose code the store does
//! not keep (`cache::listed_key`), a bundled program, a source file with no path on disk, or a
//! table or load view the codec cannot write. Each of these takes the per-file path at the next
//! start, which is the safe default.
//!
//! **What it spends:** on disk, the tables and the program's load view per manifest. In memory,
//! nothing past the write: the tables are encoded from values the start already holds.

use std::path::{Path, PathBuf};

use nvs_config::cache::{Digest, content_hash};
use nvs_diagnostics::{Diagnostic, Severity, SourceId, Span};
use nvs_types::record::Codec;

use crate::cache::{self, Cache, manifest};
use crate::{Checked, Looked};

/// The working directory and the entry as the command line gave it. A start whose pair differs
/// names its files another way, so it does not take the manifest.
pub(crate) fn start_of(entry: &Path) -> Option<(String, String)> {
    let cwd = std::env::current_dir().ok()?;
    Some((cwd.to_str()?.to_owned(), entry.to_str()?.to_owned()))
}

/// The runtime tables and the warnings of a manifest, decoded ([`Tables::decode`]).
#[derive(Debug)]
pub(crate) struct Tables {
    /// The working directory and the entry as written ([`start_of`]).
    pub(crate) start: (String, String),
    /// Each source file's display name, in read order.
    pub(crate) names: Vec<String>,
    pub(crate) routes: nvs_types::routes::RouteTable,
    pub(crate) commands: nvs_types::commands::CommandTable,
    pub(crate) links_absolutely: bool,
    pub(crate) module_links: Vec<String>,
    /// `Checked::request`.
    pub(crate) request: Option<SourceId>,
    /// `Checked::directory`.
    pub(crate) directory: bool,
    /// The warnings the check printed, before rendering.
    pub(crate) warnings: Vec<Diagnostic>,
    /// The spans of the `secret` literals the source map hides.
    pub(crate) concealed: Vec<Span>,
    /// [`crate::script::query_site_rows`].
    pub(crate) query_sites: Vec<(String, u32, String)>,
    /// [`crate::script::copy_site_rows`].
    pub(crate) copy_sites: Vec<Option<crate::script::CopyRow>>,
    /// The test classes `nvs test` runs. Empty for every other kind of start.
    pub(crate) tests: Vec<crate::runner::TestClass>,
    /// The path of each file `nvs build --compile` carries, in the bundle's order. Empty for
    /// every other kind of start.
    pub(crate) bundled: Vec<String>,
}

/// A copy row as the codec writes it: the reason by its name.
type StoredCopy = (String, u32, (String, String));

impl Tables {
    /// The tables a manifest's `tables` section holds, with each file given the id in `files`,
    /// in read order. `None` where the section does not decode whole, or names a copy reason
    /// this build does not have.
    pub(crate) fn decode(bytes: &[u8], files: &[SourceId]) -> Option<Self> {
        let mut interner = nvs_types::TypeInterner::default();
        nvs_types::record::decode_with(bytes, &mut interner, files, |r| {
            let start = Codec::take(r)?;
            let names = Codec::take(r)?;
            let routes = Codec::take(r)?;
            let commands = Codec::take(r)?;
            let links_absolutely = Codec::take(r)?;
            let module_links = Codec::take(r)?;
            let request = Codec::take(r)?;
            let directory = Codec::take(r)?;
            let warnings = Codec::take(r)?;
            let concealed = Codec::take(r)?;
            let query_sites = Codec::take(r)?;
            let stored: Vec<Option<StoredCopy>> = Codec::take(r)?;
            let copy_sites = stored
                .into_iter()
                .map(|row| {
                    row.map_or(Some(None), |(file, line, (hash, reason))| {
                        let reason = nvs_ir::copies::Reason::from_name(&reason)?;
                        Some(Some((file, line, hash, reason)))
                    })
                })
                .collect::<Option<_>>()?;
            let tests = Codec::take(r)?;
            let bundled = Codec::take(r)?;
            Some(Self {
                start,
                names,
                routes,
                commands,
                links_absolutely,
                module_links,
                request,
                directory,
                warnings,
                concealed,
                query_sites,
                copy_sites,
                tests,
                bundled,
            })
        })
    }
}

/// What a start built past the check: the lowered program and the key the store lists its code
/// under. `nvs build --compile` builds neither.
#[derive(Clone, Copy)]
pub(crate) struct Compiled<'a> {
    pub(crate) program: &'a nvs_ir::Program,
    pub(crate) unit: Digest,
}

/// What `nvs build --compile` carries past the check: each file of the bundle with the text it
/// carries, in the bundle's order, and each folder its autoload roots listed. Empty for every
/// other kind of start.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bundled<'a> {
    pub(crate) files: &'a [(PathBuf, String)],
    pub(crate) listed: &'a [nvs_hir::autoload::Listing],
}

/// What one start writes a manifest from, past the store and the command kind.
pub(crate) struct Start<'a> {
    pub(crate) entry: &'a Path,
    pub(crate) looked: &'a Looked,
    pub(crate) config: Config<'a>,
    pub(crate) checked: &'a Checked,
    /// `None` for `nvs build --compile`, which compiles nothing.
    pub(crate) compiled: Option<Compiled<'a>>,
    /// The program id the start gave `Core\Program::id()`. Empty where the start runs nothing.
    pub(crate) id: String,
    /// The test classes a suite runs. Empty for a start that runs none.
    pub(crate) tests: Vec<crate::runner::TestClass>,
    pub(crate) bundled: Bundled<'a>,
}

/// What `start` read, as a manifest. `None` where a manifest cannot be written for it (this
/// module's doc says when).
fn manifest_of(start: Start<'_>) -> Option<manifest::Manifest> {
    let Start {
        entry,
        looked,
        config,
        checked,
        compiled,
        id,
        tests,
        bundled,
    } = start;
    if checked
        .warnings
        .iter()
        .any(|warning| warning.severity == Severity::Error)
    {
        return None;
    }
    // Every source file, in the map's order. A pinned map's unused slot has no path and no
    // text, and holds nothing a span names. Any other file with no path is not on disk, so no
    // later start can check it.
    let mut files = Vec::new();
    let mut reads = Vec::new();
    let mut names = Vec::new();
    let mut sources = std::collections::HashSet::new();
    for file in checked.map.files() {
        let Some(canonical) = file.canonical() else {
            if file.text().is_empty() {
                continue;
            }
            return None;
        };
        let path = canonical.into_owned();
        files.push(file.id());
        names.push(file.name().to_owned());
        reads.push(manifest::Read {
            path: path.clone(),
            seen: manifest::Seen::Source(content_hash(file.text().as_bytes())),
        });
        if let Some(path) = file.path() {
            sources.insert(path.to_path_buf());
        }
        sources.insert(path);
    }
    // Each configuration file a key came from, so an edit to one misses. The check reads only
    // the extension set and the backtracking policy from it, which the store's environment
    // already covers, and a whole file costs one hash.
    for origin in config.origins.values() {
        let path = nvs_diagnostics::canonical_key(&origin.path);
        if sources.insert(path.clone()) {
            let text = config.sources.get(origin.source)?.text();
            reads.push(manifest::Read {
                path,
                seen: manifest::Seen::File(content_hash(text.as_bytes())),
            });
        }
    }
    // Each path looked for and not found, then each autoload probe that is not a source file.
    // A probe that found something no file of the map holds is read as a file, so a change to
    // it misses too.
    for path in looked.missed.iter().chain(&looked.probed) {
        if sources.contains(path) {
            continue;
        }
        let seen = match std::fs::symlink_metadata(path) {
            Err(_) => manifest::Seen::Absent,
            Ok(_) => manifest::Seen::File(content_hash(&std::fs::read(path).ok()?)),
        };
        reads.push(manifest::Read {
            path: path.clone(),
            seen,
        });
    }
    // Each file the bundle carries that is not a source file, by the text it carries, so an
    // edit to one misses.
    let mut carried = Vec::with_capacity(bundled.files.len());
    for (path, text) in bundled.files {
        let key = nvs_diagnostics::canonical_key(path);
        if sources.insert(key.clone()) {
            reads.push(manifest::Read {
                path: key,
                seen: manifest::Seen::File(content_hash(text.as_bytes())),
            });
        }
        carried.push(path.to_str()?.to_owned());
    }
    let listed = looked
        .listed
        .iter()
        .chain(bundled.listed)
        .map(|listing| manifest::Listed::of(listing.dir.clone(), listing.names.as_deref()))
        .collect();
    let program = compiled.map(|compiled| compiled.program);
    let tables = encode_tables(entry, names, checked, program, &files, tests, carried)?;
    let view = match program {
        Some(program) => program.load_view(|_| None).encode_load_view(&files)?,
        None => Vec::new(),
    };
    Some(manifest::Manifest {
        unit: compiled.map_or([0; 32], |compiled| *compiled.unit.as_bytes()),
        id,
        reads,
        listed,
        tables,
        program: view,
    })
}

/// The `tables` section of a manifest, over `files` in read order. A start with no `program`
/// has no query or copy sites.
fn encode_tables(
    entry: &Path,
    names: Vec<String>,
    checked: &Checked,
    program: Option<&nvs_ir::Program>,
    files: &[SourceId],
    tests: Vec<crate::runner::TestClass>,
    bundled: Vec<String>,
) -> Option<Vec<u8>> {
    let start = start_of(entry)?;
    let copies: Vec<Option<StoredCopy>> = program
        .map(|program| crate::script::copy_site_rows(program, &checked.map))
        .unwrap_or_default()
        .into_iter()
        .map(|row| {
            row.map(|(file, line, hash, reason)| (file, line, (hash, reason.name().to_owned())))
        })
        .collect();
    let queries = program
        .map(|program| crate::script::query_site_rows(program, &checked.map))
        .unwrap_or_default();
    let concealed = checked.map.concealed().to_vec();
    nvs_types::record::encode_with(&checked.interner, files, |w| {
        start.put(w);
        names.put(w);
        checked.exprs.routes().put(w);
        checked.exprs.commands().put(w);
        checked.exprs.links_absolutely().put(w);
        checked.exprs.module_links().put(w);
        checked.request.put(w);
        checked.directory.put(w);
        checked.warnings.put(w);
        concealed.put(w);
        queries.put(w);
        copies.put(w);
        tests.put(w);
        bundled.put(w);
    })
}

/// The configuration a start's boot read: the file each key came from, and the map that holds
/// each file's text.
#[derive(Clone, Copy)]
pub(crate) struct Config<'a> {
    pub(crate) origins: &'a std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    pub(crate) sources: &'a nvs_diagnostics::SourceMap,
}

/// Writes the manifest of a clean `start` as `kind` into `cache`. A start that cannot write one
/// writes nothing, and the next start takes the per-file path.
///
/// Cost: one hash of each file the start read past its source files, the encode of the tables
/// and the load view, and one store write by rename.
pub(crate) fn write(cache: &Cache, kind: &str, start: Start<'_>) {
    let key = manifest::key(&canonical_entry(start.entry), kind, cache.env());
    let Some(manifest) = manifest_of(start) else {
        return;
    };
    manifest::write(cache, key, &manifest);
}

/// A manifest whose every read is unchanged, before its unit is loaded ([`unchanged`]).
pub(crate) struct Unchanged {
    /// Every source file, named as the start that wrote the manifest named it, with the
    /// `secret` literals hidden again.
    pub(crate) map: nvs_diagnostics::SourceMap,
    pub(crate) tables: Tables,
    /// With `count`, the `compile:` line of a start that parsed, checked and lowered nothing:
    /// `whole=hit`, the zeros, and the file-system work the check of the manifest did.
    pub(crate) line: Option<String>,
    manifest: manifest::Manifest,
    files: Vec<SourceId>,
}

/// The manifest of `entry` as `kind` in `cache` with every read in it unchanged, or `None` for
/// a miss: no manifest, one that fails its checksum or does not decode, a read that finds
/// something else, or another working directory or entry as written. `nvs build --compile`
/// needs nothing more. A miss takes the per-file path, which writes a new manifest.
///
/// Cost: one read and one hash per file the manifest names, one listing per listed folder, and
/// the decode of the tables. Nothing is parsed, checked or lowered.
pub(crate) fn unchanged(cache: &Cache, kind: &str, entry: &Path, count: bool) -> Option<Unchanged> {
    let key = manifest::key(&canonical_entry(entry), kind, cache.env());
    let manifest = manifest::load(cache, key)?;
    let sources = manifest.check()?;
    if sources
        .iter()
        .any(|(_, text)| text.len() > nvs_diagnostics::MAX_SOURCE_LEN)
    {
        return None;
    }
    // A fresh map numbers its files from zero in the order they are added. So the ids of a
    // scratch map decode the tables, and the real map, built in the same order, gives the same
    // ids. The comparison below makes sure of it.
    let mut scratch = nvs_diagnostics::SourceMap::new();
    let files: Vec<SourceId> = sources.iter().map(|_| scratch.add("", "")).collect();
    let tables = Tables::decode(&manifest.tables, &files)?;
    (tables.names.len() == sources.len() && Some(&tables.start) == start_of(entry).as_ref())
        .then_some(())?;
    let mut map = nvs_diagnostics::SourceMap::new();
    for ((path, text), (name, id)) in sources.into_iter().zip(tables.names.iter().zip(&files)) {
        (map.add_read(name.clone(), &path, text) == *id).then_some(())?;
    }
    map.conceal(tables.concealed.iter().copied());
    // Read here, so the file-system counts stop where a cold start's stop: before the code.
    let line = count.then(|| {
        let mut line = format!(
            "compile: whole=hit tokens=0 nodes=0 names=0 exprs=0 ir=0 {} records=0 checked=0 lowered=0",
            nvs_diagnostics::work::so_far()
        );
        if let Some(phases) = crate::phases::line() {
            line.push('\n');
            line.push_str(&phases);
        }
        line
    });
    Some(Unchanged {
        map,
        tables,
        line,
        manifest,
        files,
    })
}

/// A start that found its manifest and every read in it unchanged: the source map built from the
/// texts the check hashed, the tables, the program id, and the unit the store lists.
pub(crate) struct Hit {
    /// [`Unchanged::map`].
    pub(crate) map: nvs_diagnostics::SourceMap,
    pub(crate) tables: Tables,
    /// The program id the start that wrote the manifest gave `Core\Program::id()`.
    pub(crate) id: String,
    pub(crate) unit: nvs_codegen::Unit,
    /// What loading the unit did.
    pub(crate) work: cache::Work,
    /// [`Unchanged::line`].
    pub(crate) line: Option<String>,
}

/// The start of `entry` as `kind` from its manifest in `cache`, or `None` for a miss: each miss
/// [`unchanged`] names, a load view that does not decode, or a unit the store no longer lists.
///
/// Cost of a hit: [`unchanged`]'s, the decode of the load view, and the load of the unit.
pub(crate) fn hit(cache: &Cache, kind: &str, entry: &Path, count: bool) -> Option<Hit> {
    let Unchanged {
        map,
        tables,
        line,
        manifest,
        files,
    } = unchanged(cache, kind, entry, count)?;
    let view = nvs_ir::Program::decode_load_view(&manifest.program, &files)?;
    let (unit, work) = cache::listed_unit(&view, cache, Digest::from_bytes(manifest.unit))?;
    Some(Hit {
        map,
        tables,
        id: manifest.id,
        unit,
        work,
        line,
    })
}

/// The path a manifest is keyed by: the entry's canonical path.
pub(crate) fn canonical_entry(entry: &Path) -> PathBuf {
    nvs_diagnostics::canonical_key(entry)
}

/// The key a run's unit is listed under, where the store keeps its code: `cache::listed_key`
/// over the program `checked` holds.
pub(crate) fn unit_key(
    checked: &Checked,
    program: &nvs_ir::Program,
    cache: &Cache,
) -> Option<Digest> {
    cache::listed_key(
        program,
        cache::program_source(&checked.program_files()),
        cache,
    )
}
