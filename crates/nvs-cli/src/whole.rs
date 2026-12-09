//! A start's side of a program's manifest (`cache::manifest`): what a clean start writes, so the
//! next start of the same unchanged program parses, checks and lowers no file
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
//!
//! The manifest's `tables` section is [`Tables`], written by `nvs_types::record`'s codec over
//! the program's source files in the manifest's read order. It holds what a start reads from the
//! check after the unit is built: the route and command tables, the warnings the check printed,
//! the spans of the `secret` literals the source map hides
//! (`rule:security/redaction-reaches-the-tools-own-renderings`), the query and copy site rows, and
//! what `runner::UnderTest` reads. It also holds the working directory and the entry as the
//! command line gave it. A start from another directory, or with the entry written another way,
//! names its files another way, so it misses and prints what a cold start prints.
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
#[expect(
    dead_code,
    reason = "fast-commands stage 2: `run_run` reads a manifest's tables next"
)]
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
}

/// A copy row as the codec writes it: the reason by its name.
type StoredCopy = (String, u32, (String, String));

#[expect(
    dead_code,
    reason = "fast-commands stage 2: `run_run` reads a manifest's tables next"
)]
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
            })
        })
    }
}

/// What a start that ran `checked` and `program` from `entry` read, as a manifest naming the
/// unit under `unit` and the program id `id`. `None` where a manifest cannot be written for it
/// (this module's doc says when).
fn manifest_of(
    entry: &Path,
    looked: &Looked,
    checked: &Checked,
    program: &nvs_ir::Program,
    unit: Digest,
    id: String,
) -> Option<manifest::Manifest> {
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
    let listed = looked
        .listed
        .iter()
        .map(|listing| manifest::Listed::of(listing.dir.clone(), listing.names.as_deref()))
        .collect();
    let tables = encode_tables(entry, names, checked, program, &files)?;
    let view = program.load_view(|_| None).encode_load_view(&files)?;
    Some(manifest::Manifest {
        unit: *unit.as_bytes(),
        id,
        reads,
        listed,
        tables,
        program: view,
    })
}

/// The `tables` section of a manifest, over `files` in read order.
fn encode_tables(
    entry: &Path,
    names: Vec<String>,
    checked: &Checked,
    program: &nvs_ir::Program,
    files: &[SourceId],
) -> Option<Vec<u8>> {
    let start = start_of(entry)?;
    let copies: Vec<Option<StoredCopy>> = crate::script::copy_site_rows(program, &checked.map)
        .into_iter()
        .map(|row| {
            row.map(|(file, line, hash, reason)| (file, line, (hash, reason.name().to_owned())))
        })
        .collect();
    let queries = crate::script::query_site_rows(program, &checked.map);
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
    })
}

/// Writes the manifest of a clean start of `entry` as `kind` into `cache`: the program
/// `checked` and `program` hold, whose code the store keeps under `unit`, with program id `id`.
/// A start that cannot write one writes nothing, and the next start takes the per-file path.
///
/// Cost: one hash of each file the start read past its source files, the encode of the tables
/// and the load view, and one store write by rename.
#[expect(
    clippy::too_many_arguments,
    reason = "each is one input the manifest records, and every caller has them apart"
)]
pub(crate) fn write(
    cache: &Cache,
    kind: &str,
    entry: &Path,
    looked: &Looked,
    checked: &Checked,
    program: &nvs_ir::Program,
    unit: Digest,
    id: String,
) {
    let Some(manifest) = manifest_of(entry, looked, checked, program, unit, id) else {
        return;
    };
    let key = manifest::key(&canonical_entry(entry), kind, cache.env());
    manifest::write(cache, key, &manifest);
}

/// The path a manifest is keyed by: the entry's canonical path.
pub(crate) fn canonical_entry(entry: &Path) -> PathBuf {
    nvs_diagnostics::canonical_key(entry)
}

/// The key a run's unit is listed under, where the store keeps its code: `cache::listed_key`
/// over the program `checked` holds.
pub(crate) fn unit_key(checked: &Checked, program: &nvs_ir::Program, cache: &Cache) -> Option<Digest> {
    cache::listed_key(program, cache::program_source(&checked.program_files()), cache)
}
