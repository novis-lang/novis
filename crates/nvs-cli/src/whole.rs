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
//! **A server reads and writes its manifest under `serve`** (`crate::script`'s compile). Its
//! tables also hold what the compile table keys the unit by ([`Served`]), and its unit is the
//! one the server's cold compile placed, per source file under `[opcache] incremental`. A hit
//! keeps that code for the next compile, and its manifest is written once the unit serves.
//!
//! **No manifest is written** for a program with an error, a program whose code the store does
//! not keep (`cache::listed_key`), a bundled program, a source file with no path on disk that no
//! component carries, or a table or load view the codec cannot write. Each of these takes the
//! per-file path at the next start, which is the safe default.
//!
//! **A file a component carries is a `carried` read** under its name in the source map: the
//! Novis source of a built-in component such as `Novis\Intl`, and of an `[[extension]]` entry.
//! The extension set is the start's own, passed in: the writer reads it from
//! `Checked::extensions`, the set the program was checked against, and [`hit_placed`] and
//! [`unchanged`] take the set the checking start loaded. So an edit to an extension's source, a
//! removed extension or another pin misses, as `carried:<name>`.
//!
//! **Under `--count` each miss names its cause.** The `compile:` line reads `whole=miss
//! why=<cause>` ([`Miss`]), and a start that writes no manifest prints `compile: no manifest
//! written: <why>` ([`Unwritten`]), so a person whose second start misses can say why.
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
    pub(crate) request: Option<std::sync::Arc<str>>,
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
    /// What a server's compile table keys and checks the unit by. `None` for every other kind
    /// of start.
    pub(crate) served: Option<Served>,
}

/// What a server's cold compile read, in the shape its compile table keeps it
/// (`crate::script`'s `Trace`), so a server hit keys its unit as the cold compile did, and its
/// background check finds the same edits. Each read's stamp is not kept: the first check after
/// a hit reads each file again and stamps it.
///
/// Cost: one path and one digest per file the program read, one path per autoload probe, and
/// the names of each listed folder, per server manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Served {
    /// The whole-program digest the unit is keyed by (`cache::program_source`).
    pub(crate) program: [u8; 32],
    /// Each autoload probe in probe order, and whether it found a file.
    pub(crate) answers: Vec<(String, bool)>,
    /// Each file the program read other than the entry file, with its text digest, and each
    /// path it looked for and found nothing at, with none.
    pub(crate) files: Vec<(String, Option<[u8; 32]>)>,
    /// Each folder a discovery scan listed, and the names it held.
    pub(crate) listed: Vec<(String, Option<Vec<String>>)>,
    /// Each path the program resolved through a link, and the path it found.
    pub(crate) links: Vec<(String, String)>,
}

/// [`Served`] as the codec writes it.
type StoredServed = (
    [u8; 32],
    Vec<(String, bool)>,
    (
        Vec<(String, Option<[u8; 32]>)>,
        Vec<(String, Option<Vec<String>>)>,
        Vec<(String, String)>,
    ),
);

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
            let served: Option<StoredServed> = Codec::take(r)?;
            let served = served.map(|(program, answers, (files, listed, links))| Served {
                program,
                answers,
                files,
                listed,
                links,
            });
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
                served,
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

/// What `nvs build --compile` carries past the check: each file of the bundle by its canonical
/// path with the text it carries, in the bundle's order, and each folder its autoload roots
/// listed. Empty for every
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
    /// Each configuration file the start read, by its digest ([`Config::files`]).
    pub(crate) config: &'a ConfigFiles,
    pub(crate) checked: &'a Checked,
    /// `None` for `nvs build --compile`, which compiles nothing.
    pub(crate) compiled: Option<Compiled<'a>>,
    /// The program id the start gave `Core\Program::id()`. Empty where the start runs nothing.
    pub(crate) id: String,
    /// The test classes a suite runs. Empty for a start that runs none.
    pub(crate) tests: Vec<crate::runner::TestClass>,
    pub(crate) bundled: Bundled<'a>,
    /// What a server's compile table keeps. `None` for every other kind of start.
    pub(crate) served: Option<Served>,
}

/// What a start read, before the manifest is encoded: each source file's id and name in the
/// map's order, every read with what it found, each listed folder, and each carried file's
/// path.
struct Gathered {
    files: Vec<SourceId>,
    names: Vec<String>,
    reads: Vec<manifest::Read>,
    listed: Vec<manifest::Listed>,
    carried: Vec<String>,
}

/// What a start read, with what each read found, or why a manifest cannot be written for it
/// (this module's doc says when).
fn gather(
    looked: &Looked,
    config: &ConfigFiles,
    checked: &Checked,
    bundled: Bundled<'_>,
    served: Option<&Served>,
) -> Result<Gathered, Unwritten> {
    if checked
        .warnings
        .iter()
        .any(|warning| warning.severity == Severity::Error)
    {
        return Err(Unwritten::Error);
    }
    // Every source file, in the map's order. A pinned map's unused slot has no path and no
    // text, and holds nothing a span names. Any other file with no path is not on disk, so no
    // later start can check it.
    let mut files = Vec::new();
    let mut reads = Vec::new();
    let mut names = Vec::new();
    let mut sources = std::collections::HashSet::new();
    let mut links: Vec<nvs_diagnostics::Link> = Vec::new();
    for file in checked.map.files() {
        let Some(canonical) = file.canonical() else {
            if file.text().is_empty() {
                continue;
            }
            // A file a component carries is named by its name in the map. A later start hashes
            // the text its own set carries under that name, since an `[[extension]]` entry
            // with no pin puts only its path into the store's environment.
            if crate::extensions::carried_source(file.name(), &checked.extensions)
                .is_some_and(|text| *text == *file.text())
            {
                files.push(file.id());
                names.push(file.name().to_owned());
                reads.push(manifest::Read {
                    path: PathBuf::from(file.name()),
                    seen: manifest::Seen::Carried(Digest::from_bytes(file.text_hash())),
                });
                continue;
            }
            return Err(Unwritten::NoPath(file.name().to_owned()));
        };
        let path = canonical.into_owned();
        files.push(file.id());
        names.push(file.name().to_owned());
        reads.push(manifest::Read {
            path: path.clone(),
            seen: manifest::Seen::Source(Digest::from_bytes(file.text_hash())),
        });
        if let Some(written) = file.path() {
            links.extend(nvs_diagnostics::Link::crossed(written, &path));
            sources.insert(written.to_path_buf());
        }
        sources.insert(path);
    }
    // Each configuration file a key came from, so an edit to one misses. The check reads only
    // the extension set and the backtracking policy from it, which the store's environment
    // already covers, and a whole file costs one hash.
    for (path, digest) in config.as_deref().ok_or(Unwritten::Config)? {
        if sources.insert(path.clone()) {
            reads.push(manifest::Read {
                path: path.clone(),
                seen: manifest::Seen::File(*digest),
            });
        }
    }
    // Each path looked for and not found, then each autoload probe and each path a doc comment
    // tag looked for that is not a source file. A path that found something no file of the map
    // holds is read as a file, so a change to it misses too: a `@see` anchor's heading is in the
    // text of its Markdown file.
    //
    // A server's compile hands over its trace ([`Served`]), which already says what each of
    // these paths held, so they are not looked at again: the compare before its swap `stat`s
    // each of them, and a compile it finds moved writes no manifest. A probe that found
    // something is still looked at, since only a look tells a file from a folder.
    let traced: std::collections::HashMap<&Path, Option<[u8; 32]>> =
        served.map_or_else(std::collections::HashMap::new, |served| {
            served
                .files
                .iter()
                .map(|(path, digest)| (Path::new(path.as_str()), *digest))
                .chain(
                    served
                        .answers
                        .iter()
                        .filter(|(_, found)| !*found)
                        .map(|(path, _)| (Path::new(path.as_str()), None)),
                )
                .collect()
        });
    for path in looked
        .missed
        .iter()
        .chain(&looked.probed)
        .chain(&looked.docs)
    {
        if sources.contains(path) {
            continue;
        }
        if let Some(digest) = traced.get(path.as_path()) {
            reads.push(manifest::Read {
                path: path.clone(),
                seen: digest.map_or(manifest::Seen::Absent, |digest| {
                    manifest::Seen::File(Digest::from_bytes(digest))
                }),
            });
            continue;
        }
        // A probe that found a folder looked for one: a path after the `*` of an `autoload` path.
        let seen = match nvs_diagnostics::work::lstat(path) {
            Err(_) => manifest::Seen::Absent,
            Ok(_) if nvs_diagnostics::work::stat(path).is_ok_and(|meta| meta.is_dir()) => {
                manifest::Seen::Folder
            }
            Ok(_) => match std::fs::read(path) {
                Ok(bytes) => manifest::Seen::File(content_hash(&bytes)),
                Err(_) => return Err(Unwritten::Probe(path.clone())),
            },
        };
        reads.push(manifest::Read {
            path: path.clone(),
            seen,
        });
    }
    // Each file the bundle carries that is not a source file, by the text it carries, so an
    // edit to one misses. The bundle names each file by its canonical path already, so none is
    // resolved again.
    let mut carried = Vec::with_capacity(bundled.files.len());
    for (path, text) in bundled.files {
        if sources.insert(path.clone()) {
            reads.push(manifest::Read {
                path: path.clone(),
                seen: manifest::Seen::File(content_hash(text.as_bytes())),
            });
        }
        carried.push(path.to_str().ok_or(Unwritten::Encode)?.to_owned());
    }
    // Each path that led through a link, so a link that names another folder now misses. The
    // reads above name the files it led to, and those did not move.
    let mut seen = std::collections::HashSet::new();
    for link in links
        .iter()
        .chain(looked.links())
        .chain(bundled.listed.iter().flat_map(|listing| &listing.links))
    {
        if seen.insert(&link.written) {
            reads.push(manifest::Read {
                path: link.written.clone(),
                seen: manifest::Seen::Link(link.found.clone()),
            });
        }
    }
    let listed = looked
        .listed
        .iter()
        .chain(bundled.listed)
        .map(|listing| manifest::Listed::of(listing.dir.clone(), listing.names.as_deref()))
        .collect();
    Ok(Gathered {
        files,
        names,
        reads,
        listed,
        carried,
    })
}

/// The manifest of what a start read ([`gather`]), with its tables and load view encoded.
fn finish(
    gathered: Gathered,
    entry: &Path,
    checked: &Checked,
    compiled: Option<Compiled<'_>>,
    id: String,
    tests: Vec<crate::runner::TestClass>,
    served: Option<Served>,
) -> Result<manifest::Manifest, Unwritten> {
    let Gathered {
        files,
        names,
        reads,
        listed,
        carried,
    } = gathered;
    let program = compiled.map(|compiled| compiled.program);
    let tables = encode_tables(
        entry, names, checked, program, &files, tests, carried, served,
    )
    .ok_or(Unwritten::Encode)?;
    let view = match program {
        Some(program) => program
            .load_view(|_| None)
            .encode_load_view(&files)
            .ok_or(Unwritten::Encode)?,
        None => Vec::new(),
    };
    Ok(manifest::Manifest {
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
#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per section of the tables, each from another part of the start"
)]
fn encode_tables(
    entry: &Path,
    names: Vec<String>,
    checked: &Checked,
    program: Option<&nvs_ir::Program>,
    files: &[SourceId],
    tests: Vec<crate::runner::TestClass>,
    bundled: Vec<String>,
    served: Option<Served>,
) -> Option<Vec<u8>> {
    let start = start_of(entry)?;
    let served: Option<StoredServed> = served.map(|served| {
        (
            served.program,
            served.answers,
            (served.files, served.listed, served.links),
        )
    });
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
        served.put(w);
    })
}

/// The configuration a start's boot read: the file each key came from, and the map that holds
/// each file's text.
#[derive(Clone, Copy)]
pub(crate) struct Config<'a> {
    pub(crate) origins: &'a std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    pub(crate) sources: &'a nvs_diagnostics::SourceMap,
}

/// Each configuration file a start read, by its canonical path and the digest of its text.
/// `None` where a file's text is not in hand, so the start writes no manifest.
pub(crate) type ConfigFiles = Option<Vec<(PathBuf, Digest)>>;

impl Config<'_> {
    /// Each file a configuration key came from, once, by the digest of its text.
    ///
    /// A file is named by its origin's path, which the configuration read resolved when it
    /// trusted the file (`nvs_config::trust::canonical`), so no path is resolved here. Every
    /// key a file wrote carries the same path, so one file is one comparison per key and one
    /// hash. The manifest's check only reads the file at that path again.
    pub(crate) fn files(self) -> ConfigFiles {
        let mut files: Vec<(PathBuf, Digest)> = Vec::new();
        for origin in self.origins.values() {
            if files.iter().all(|(seen, _)| *seen != origin.path) {
                let text = self.sources.get(origin.source)?.text();
                files.push((origin.path.clone(), content_hash(text.as_bytes())));
            }
        }
        Some(files)
    }
}

/// The manifest of a clean `start` as `kind` in `cache`, and its key. The back end writes it
/// at the time the command's settings name (`crate::back_end::Writes`). A start that cannot
/// write one writes nothing, and the next start takes the per-file path. Why it wrote none
/// comes back, for [`report_unwritten`].
///
/// Cost: one hash of each file the start read past its source files, and the encode of the
/// tables and the load view.
pub(crate) fn prepare(
    cache: &Cache,
    kind: &str,
    backtracking: nvs_types::Backtracking,
    start: Start<'_>,
) -> Result<(Digest, manifest::Manifest), Unwritten> {
    let key = manifest::key(
        &canonical_entry(start.entry),
        kind,
        start_of(start.entry).as_ref(),
        cache.env(),
        backtracking,
    );
    let Start {
        entry,
        looked,
        config,
        checked,
        compiled,
        id,
        tests,
        bundled,
        served,
    } = start;
    let gathered = gather(looked, config, checked, bundled, served.as_ref())?;
    let manifest = finish(gathered, entry, checked, compiled, id, tests, served)?;
    Ok((key, manifest))
}

/// A server's manifest with its reads taken and its encode still owed: the key, every read
/// with what it found, and what the encode needs past the checked and lowered program. The
/// server encodes it after the swap ([`Later::finish`]).
///
/// The reads are taken during the compile, before the compare that keeps a deploy atomic. So
/// a write that lands after the compile read the disk is found by that compare, and a
/// manifest never records a disk the unit was not built from.
///
/// **Memory:** the reads, one path and 32 bytes per file, until the write.
pub(crate) struct Later {
    key: Digest,
    gathered: Gathered,
    entry: PathBuf,
    unit: Digest,
    id: String,
    tests: bool,
    served: Option<Served>,
}

/// What a server's start will write a manifest from, with its encode owed ([`Later`]).
/// `tests` says whether the manifest lists the program's test classes.
///
/// Cost: [`prepare`]'s hashes and `stat`s, and none of its encode.
pub(crate) fn later(
    cache: &Cache,
    kind: &str,
    backtracking: nvs_types::Backtracking,
    start: Start<'_>,
    unit: Digest,
    tests: bool,
) -> Result<Later, Unwritten> {
    let key = manifest::key(
        &canonical_entry(start.entry),
        kind,
        start_of(start.entry).as_ref(),
        cache.env(),
        backtracking,
    );
    let gathered = gather(
        start.looked,
        start.config,
        start.checked,
        start.bundled,
        start.served.as_ref(),
    )?;
    Ok(Later {
        key,
        gathered,
        entry: start.entry.to_path_buf(),
        unit,
        id: start.id,
        tests,
        served: start.served,
    })
}

impl Later {
    /// The manifest and its key, encoded from the checked and lowered program the compile
    /// built.
    ///
    /// Cost: the encode of the tables and the load view.
    pub(crate) fn finish(
        self,
        checked: &Checked,
        program: &nvs_ir::Program,
    ) -> Result<(Digest, manifest::Manifest), Unwritten> {
        let tests = if self.tests {
            crate::runner::test_classes(&checked.exprs)
        } else {
            Vec::new()
        };
        let manifest = finish(
            self.gathered,
            &self.entry,
            checked,
            Some(Compiled {
                program,
                unit: self.unit,
            }),
            self.id,
            tests,
            self.served,
        )?;
        Ok((self.key, manifest))
    }
}

/// Why a start wrote no manifest ([`manifest::Unwritten`]).
pub(crate) use manifest::Unwritten;

/// Why a start did not take its manifest ([`manifest::Miss`]).
pub(crate) use manifest::Miss;

/// With `count`, prints why a start wrote no manifest, on a line of its own after the
/// `compile:` line: `compile: no manifest written: <why>`. A start that wrote one prints
/// nothing.
pub(crate) fn report_unwritten(count: bool, written: Result<(), Unwritten>) {
    if count && let Err(why) = written {
        eprintln!("compile: no manifest written: {why}");
    }
}

/// `line`, a cold start's `compile:` line, with `whole=miss why=<why>` after its `compile:`.
pub(crate) fn missed(line: &str, why: &Miss) -> String {
    line.replacen("compile: ", &format!("compile: whole=miss why={why} "), 1)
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
    /// [`manifest::Checked::stamps`].
    pub(crate) stamps: std::collections::HashMap<PathBuf, nvs_diagnostics::Stamp>,
    manifest: manifest::Manifest,
    files: Vec<SourceId>,
}

/// The manifest of `entry` as `kind` in `cache` with every read in it unchanged, or the miss
/// ([`Miss`]): no manifest, one that fails its checksum or does not decode, a read that finds
/// something else, or another working directory or entry as written. `nvs build --compile`
/// needs nothing more. A miss takes the per-file path, which writes a new manifest.
/// `extensions` is this start's `[[extension]]` set, which holds the text of each file an
/// extension carries ([`manifest::Manifest::check`]).
///
/// Cost: one read and one hash per file the manifest names, one hash per carried file, one
/// listing per listed folder, and the decode of the tables. Nothing is parsed, checked or
/// lowered.
pub(crate) fn unchanged(
    cache: &Cache,
    kind: &str,
    backtracking: nvs_types::Backtracking,
    entry: &Path,
    count: bool,
    extensions: &[nvs_ext::manifest::Manifest],
) -> Result<Unchanged, Miss> {
    let start = start_of(entry);
    let key = manifest::key(
        &canonical_entry(entry),
        kind,
        start.as_ref(),
        cache.env(),
        backtracking,
    );
    let manifest = manifest::load(cache, key)?;
    let manifest::Checked { sources, stamps } =
        crate::steps::timed(crate::steps::Step::Sources, || manifest.check(extensions))?;
    if let Some((read, _)) = manifest
        .reads
        .iter()
        .filter(|read| {
            matches!(
                read.seen,
                manifest::Seen::Source(_) | manifest::Seen::Carried(_)
            )
        })
        .zip(&sources)
        .find(|(_, (_, text))| text.len() > nvs_diagnostics::MAX_SOURCE_LEN)
    {
        return Err(Miss::Long(read.path.clone()));
    }
    // A fresh map numbers its files from zero in the order they are added. So the ids of a
    // scratch map decode the tables, and the real map, built in the same order, gives the same
    // ids. The comparison below makes sure of it.
    let mut scratch = nvs_diagnostics::SourceMap::new();
    let files: Vec<SourceId> = sources.iter().map(|_| scratch.add("", "")).collect();
    let tables = crate::steps::timed(crate::steps::Step::View, || {
        Tables::decode(&manifest.tables, &files)
    })
    .ok_or(Miss::Decode)?;
    if tables.names.len() != sources.len() || Some(&tables.start) != start.as_ref() {
        return Err(Miss::Start);
    }
    let mut map = nvs_diagnostics::SourceMap::new();
    for ((path, text), (name, id)) in sources.into_iter().zip(tables.names.iter().zip(&files)) {
        let added = match path {
            Some(path) => map.add_read(name.clone(), &path, text),
            None => map.add(name.clone(), text),
        };
        if added != *id {
            return Err(Miss::Start);
        }
    }
    map.conceal(tables.concealed.iter().copied());
    // Read here, so the file-system counts stop where a cold start's stop: before the code.
    let line = count.then(|| {
        let mut line = format!(
            "compile: whole=hit tokens=0 nodes=0 names=0 exprs=0 ir=0 {} records=0 facts=0 checked=0 lowered=0",
            nvs_diagnostics::work::so_far()
        );
        if let Some(phases) = crate::phases::line() {
            line.push('\n');
            line.push_str(&phases);
        }
        line
    });
    Ok(Unchanged {
        map,
        tables,
        line,
        stamps,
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
    /// The code the load placed, for a server to keep until its next compile of the program
    /// (`cache::Kept`). `None` for every other kind of start.
    pub(crate) kept: Option<cache::Kept>,
    /// [`Unchanged::stamps`], which a server's trace keeps.
    pub(crate) stamps: std::collections::HashMap<PathBuf, nvs_diagnostics::Stamp>,
    /// By path, the digest the check compared each source file's text against, the entry's
    /// included. A server keeps each text under it and hashes none again.
    pub(crate) digests: std::collections::HashMap<PathBuf, [u8; 32]>,
}

/// The start of `entry` as `kind` from its manifest in `cache`, or the miss: each miss
/// [`unchanged`] names, a load view that does not decode, or a unit the store no longer lists.
/// `extensions` is this start's `[[extension]]` set. The kind and how the unit is placed come
/// from the command's `settings` (`crate::back_end::place_stored`).
///
/// Cost of a hit: [`unchanged`]'s, the decode of the load view, and the load of the unit.
pub(crate) fn hit_placed(
    cache: &Cache,
    settings: crate::back_end::Settings,
    entry: &Path,
    count: bool,
    extensions: &[nvs_ext::manifest::Manifest],
) -> Result<Hit, Miss> {
    let Unchanged {
        map,
        tables,
        line,
        stamps,
        manifest,
        files,
    } = unchanged(
        cache,
        settings.kind.name(),
        settings.backtracking,
        entry,
        count,
        extensions,
    )?;
    let view = crate::steps::timed(crate::steps::Step::View, || {
        nvs_ir::Program::decode_load_view(&manifest.program, &files)
    })
    .ok_or(Miss::Decode)?;
    let (unit, work, kept) =
        crate::back_end::place_stored(&view, cache, Digest::from_bytes(manifest.unit), settings)
            .ok_or(Miss::Unit)?;
    let digests = manifest
        .reads
        .iter()
        .filter_map(|read| match &read.seen {
            manifest::Seen::Source(digest) => Some((read.path.clone(), *digest.as_bytes())),
            _ => None,
        })
        .collect();
    Ok(Hit {
        digests,
        map,
        tables,
        id: manifest.id,
        unit,
        work,
        line,
        kept,
        stamps,
    })
}

/// The path a manifest is keyed by: the entry's canonical path.
pub(crate) fn canonical_entry(entry: &Path) -> PathBuf {
    nvs_diagnostics::canonical_key(entry)
}
