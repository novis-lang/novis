//! The check every refactoring's edit passes before anything is written
//! (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`).
//!
//! A refactoring computes [`Rewrite`]s and file moves and hands them to
//! [`checked`]. It applies them in memory, over the open buffers, and analyses
//! each entry point the index filed a checked file under, once, after the
//! edit. An error the edit adds refuses
//! it with that error's message and position. A warning never refuses it, and
//! neither does an error the program already had. Both clients call it,
//! `nvs code` before it writes and the server before it answers, so the two
//! give one answer.
//!
//! # Decision: an error is new when its file has more errors of its code
//!
//! Errors are counted per file and per code, before and after, and the first
//! error after the edit whose count grew is the one reported. A message is not
//! compared: an error that names a renamed symbol changes its text without
//! being new. A position is not compared either, since the edit moves the
//! text. A moved file is compared at its new path.
//!
//! # Decision: the state before the edit is the index's
//!
//! The counts before the edit are the ones the index recorded for each file
//! when its analysis indexed it, so they cost no analysis. The analyses after
//! the edit check the bodies of the files the edit writes, moves or creates
//! first. A file whose check read a row the edit moved
//! ([`SymbolIndex::reached_files`]) is checked in a second pass. Every other
//! file keeps the checked output the session has for it, or is left out, as
//! an open document's analysis leaves out the files it does not own
//! (`crate::session`). A file left out reports no body error, so it adds
//! none. A moved graph row or attribute, a created file and a reader with no
//! recorded uses check every file that an entry reading a changed file read
//! (`SymbolIndex::reads_of`). Each file's output is filed in the session, and
//! each reached file is parsed and checked once per refactoring.
//!
//! # Decision: each indexing entry is analysed once, never each reader
//!
//! Every checked file is grouped under the entry whose analysis indexed it
//! (`SymbolIndex::entry_of`), and a pass analyses each distinct entry of the
//! files it added once. An error counts only in the analysis of its file's
//! entry, because that is the analysis the counts before the edit come
//! from. A file the index does not hold, such as a created file, is its own
//! entry, and so is a checked file its entry's walk does not load. A moved
//! file is grouped by its key before the move. Analysing every entry that
//! read a changed file walked the whole program once per reader, so a
//! project with many scripts on one bootstrap took a minute. Analysing each
//! checked file as its own entry was declined too: the counts before and
//! after would come from different walks, and an error only one walk has
//! would refuse a correct rename.
//!
//! The counts come from the index file too, which is untrusted. A count
//! raised there can only let an edit through that adds an error, and
//! `nvs check` reports that error. It never changes what is compiled.
//!
//! # Decision: the old path of a moved file stays readable
//!
//! The analysis overlays each moved file at its new path, and
//! `nvs_hir::requires::with_planned` lets an `autoload` probe find it there
//! before it is on disk. It cannot hide the
//! old one, which is still on disk. A use the edit forgot that still names the
//! old place therefore resolves and adds no error. The rewrites of
//! `crate::rename::moved` write every `require` again, so this is a name the
//! index already follows.
//!
//! # What it spends
//!
//! Nothing at runtime, since it only edits source. Per refactoring, one parse
//! and one check of each file the edit writes and each file whose read rows it
//! moved, and one walk of each distinct entry those files are filed under per
//! pass that adds one of its files, on the caller's thread. Many entries that
//! read a changed file add no walk. Per file the index holds, one key and one count per
//! distinct error it has. Everything else is dropped with the answer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nvs_diagnostics::{SourceMap, canonical_key};

use crate::document::{Analysed, Entry, Reads, analyse_through};
use crate::rename::Rewrite;
use crate::stubs::Stubs;
use crate::{Documents, Site, SymbolIndex};

/// An edit that passed [`checked`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// The rewrites, unchanged.
    pub rewrites: Vec<Rewrite>,
    /// Every entry the check analysed, at its path after the edit, in path
    /// order: each entry the index filed a checked file under, and each
    /// checked file analysed as its own entry.
    pub analysed: Vec<PathBuf>,
}

/// The first error an edit adds, which refuses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    /// Where the error is, in the file as the edit writes it, at its path
    /// after the edit.
    pub site: Site,
    /// Its line, from 1.
    pub line: usize,
    /// Its column, from 1, in characters.
    pub column: usize,
    /// The error's code, such as `E0405`, where it has one.
    pub code: Option<String>,
    /// The error's message.
    pub message: String,
}

impl Broken {
    /// The refusal both clients show, with the file's name, line and column.
    #[must_use]
    pub fn refusal(&self) -> String {
        let file = self.site.path.file_name().map_or_else(
            || self.site.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let code = self
            .code
            .as_ref()
            .map_or_else(String::new, |code| format!("{code} "));
        format!(
            "This change is not made, because the code would not compile: {code}{} at {file}:{}:{}.",
            self.message, self.line, self.column
        )
    }
}

/// Whether `path` is a file of a fetched package: it lies under a folder
/// named `vendor` whose parent has an `nvs.toml`, which is where
/// `nvs pkg fetch` writes each package. A refactoring changes no such file,
/// because the next fetch writes it again. Both clients refuse an edit that
/// would ([`fetched_refusal`]). It costs one `metadata` call per `vendor`
/// folder above `path`, and none for a path with no such folder.
#[must_use]
pub fn fetched(path: &Path) -> bool {
    path.ancestors().skip(1).any(|dir| {
        dir.file_name().is_some_and(|name| name == "vendor")
            && dir
                .parent()
                .is_some_and(|app| app.join("nvs.toml").is_file())
    })
}

/// The refusal of an edit that would change `shown`, a file of a fetched
/// package ([`fetched`]).
#[must_use]
pub fn fetched_refusal(shown: &str) -> String {
    format!(
        "`{shown}` belongs to a fetched package, so nothing was changed. Change the package \
         in its own project, then fetch it again."
    )
}

/// `rewrites` and `moves`, applied in memory and analysed, or the first error
/// they add.
///
/// `moves` are `(old, new)` paths, applied after the rewrites, which are keyed
/// by each file's current path. A directory moves every indexed file under
/// it. An edit that changes and moves nothing analyses nothing.
///
/// # Errors
///
/// Returns the first error the edit adds, as the module doc defines it.
pub fn checked(
    documents: &Documents,
    index: &SymbolIndex,
    rewrites: Vec<Rewrite>,
    moves: &[(PathBuf, PathBuf)],
) -> Result<Checked, Broken> {
    checked_creating(documents, index, rewrites, moves, &[])
}

/// [`checked`], with each `(path, text)` of `created` a new file the edit
/// writes. Each analysis after the edit reads it at its path, and an
/// `autoload` probe finds it there. Extract interface writes one
/// (`crate::extract_interface`).
///
/// # Errors
///
/// Returns the first error the edit adds, in a changed file, a reader or a
/// created file.
pub fn checked_creating(
    documents: &Documents,
    index: &SymbolIndex,
    rewrites: Vec<Rewrite>,
    moves: &[(PathBuf, PathBuf)],
    created: &[(PathBuf, String)],
) -> Result<Checked, Broken> {
    let mut texts = read_texts(documents, &rewrites);
    apply(&mut texts, &rewrites);
    let places = places(index, moves, &texts);

    let read = texts
        .keys()
        .chain(places.keys())
        .any(|changed| index.holds(changed) || !index.readers(changed).is_empty());
    if !read {
        return Ok(Checked {
            rewrites,
            analysed: Vec::new(),
        });
    }

    let now = |path: &Path| -> PathBuf {
        let key = canonical_key(path);
        places.get(&key).cloned().unwrap_or(key)
    };
    let mut overlaid: Vec<(PathBuf, String)> = Vec::new();
    for (path, text) in &texts {
        overlaid.push((now(path), text.clone()));
    }
    for (old, new) in &places {
        if !texts.contains_key(old) {
            let Some(text) = disk_text(documents, old) else {
                continue;
            };
            overlaid.push((new.clone(), text));
        }
    }
    for (path, text) in created {
        overlaid.push((crate::rename::new_key(path), text.clone()));
    }
    // The files the edit writes, at their keys after it, each with its key
    // before it where the index may hold it.
    let mut changed: BTreeMap<PathBuf, Option<PathBuf>> = BTreeMap::new();
    for (path, _) in &overlaid {
        changed.insert(path.clone(), None);
    }
    for path in texts.keys() {
        changed.insert(now(path), Some(path.clone()));
    }
    for (old, new) in &places {
        changed.insert(new.clone(), Some(old.clone()));
    }
    let after_reads = Overlaid {
        base: documents,
        texts: overlaid,
    };
    let planned: Vec<PathBuf> = places
        .values()
        .cloned()
        .chain(created.iter().map(|(path, _)| crate::rename::new_key(path)))
        .collect();

    // The state before the edit is the index's: what each file's analysis
    // reported there, by the file's path after the edit. It is looked up for
    // each file an error names, so the check reads no other file's record.
    let before = |path: &Path, kind: &str| -> usize {
        let moved_here = places
            .iter()
            .filter(|(_, new)| new.as_path() == path)
            .map(|(old, _)| index.error_count(old, kind));
        let stayed = (!places.contains_key(path)).then(|| index.error_count(path, kind));
        moved_here.chain(stayed).map(|count| count as usize).sum()
    };

    // Each file's key before the edit, for a file the edit moved.
    let was_at: BTreeMap<&Path, &Path> = places
        .iter()
        .map(|(old, new)| (new.as_path(), old.as_path()))
        .collect();
    // The entry whose analysis counts a file's errors, at its path after the
    // edit: the one the index filed the file under, so the counts before and
    // after come from the same walk. A file the index does not hold, and one
    // in `own`, is its own entry.
    let owner = |path: &Path, own: &BTreeSet<PathBuf>| -> PathBuf {
        if own.contains(path) {
            return path.to_path_buf();
        }
        let key = was_at.get(path).copied().unwrap_or(path);
        index.entry_of(key).map_or_else(|| path.to_path_buf(), &now)
    };

    // The first pass checks the files the edit writes. A file whose check read
    // a row the edit moved is checked in a later pass, and every other file
    // keeps the output it has, or is left out. A pass analyses the entries of
    // the files it added, each once, and never walks once per reader.
    let mut checks: BTreeSet<PathBuf> = changed.keys().cloned().collect();
    let mut fresh: BTreeSet<PathBuf> = checks.clone();
    let mut whole = false;
    let mut own: BTreeSet<PathBuf> = BTreeSet::new();
    let mut rows: BTreeMap<PathBuf, crate::surface::Rows> = BTreeMap::new();
    let mut analysed = BTreeSet::new();
    let mut first: Option<Broken> = None;
    loop {
        let mut entries: BTreeSet<PathBuf> = fresh.iter().map(|file| owner(file, &own)).collect();
        while let Some(at) = entries.pop_first() {
            let after = nvs_hir::requires::with_planned(planned.clone(), || {
                analyse_with(documents, &after_reads, &at, Some(&checks))
            });
            let mut loaded: BTreeSet<PathBuf> = BTreeSet::new();
            if let Some(after) = &after {
                index.count(after.work);
                let (session, _) = documents.caches();
                for file in after.loaded.iter() {
                    let src = after.map.file(file.id);
                    let Some(key) = src.path().map(Path::to_path_buf) else {
                        continue;
                    };
                    if changed.contains_key(&key)
                        && !rows.contains_key(&key)
                        && let Some((_, file_rows)) = session.parses.hashes(src)
                    {
                        rows.insert(key.clone(), file_rows.clone());
                    }
                    loaded.insert(key);
                }
                analysed.insert(at.clone());
            }
            // A checked file this entry owns that its walk did not load is
            // analysed as its own entry.
            let missed: Vec<PathBuf> = checks
                .iter()
                .filter(|file| **file != at && !loaded.contains(*file) && owner(file, &own) == at)
                .cloned()
                .collect();
            for file in missed {
                own.insert(file.clone());
                entries.insert(file);
            }
            if let Some(after) = &after
                && first.is_none()
            {
                first = added(after, &before, &now, &|path| owner(path, &own) == at);
            }
        }
        if whole {
            break;
        }
        fresh = if let Some(more) = reached(index, (&changed, &rows), &checks, &now) {
            more
        } else {
            // Every file the readers of a changed file read is checked.
            whole = true;
            texts
                .keys()
                .chain(places.keys())
                .flat_map(|changed| index.readers(changed))
                .collect::<BTreeSet<PathBuf>>()
                .iter()
                .flat_map(|reader| index.reads_of(reader))
                .map(|file| now(file))
                .filter(|file| !checks.contains(file))
                .collect()
        };
        if fresh.is_empty() {
            break;
        }
        checks.extend(fresh.iter().cloned());
    }
    match first {
        Some(broken) => Err(broken),
        None => Ok(Checked {
            rewrites,
            analysed: analysed.into_iter().collect(),
        }),
    }
}

/// The files outside `checks` whose check read a row of a file in `changed`
/// that the edit moved, by their keys after the edit (`now`), or `None` where every
/// file of every reader must be checked. Each changed file is compared at its
/// key before the edit with the rows it has after it, in `rows`. A file the
/// edit creates, and one whose rows are not known, reach every file.
fn reached(
    index: &SymbolIndex,
    (changed, rows): (
        &BTreeMap<PathBuf, Option<PathBuf>>,
        &BTreeMap<PathBuf, crate::surface::Rows>,
    ),
    checks: &BTreeSet<PathBuf>,
    now: &impl Fn(&Path) -> PathBuf,
) -> Option<BTreeSet<PathBuf>> {
    let mut more = BTreeSet::new();
    for (key, old) in changed {
        let new = rows.get(key)?;
        let files = index.reached_files(old.as_ref()?, new)?;
        more.extend(
            files
                .iter()
                .map(|file| now(file))
                .filter(|file| !checks.contains(file)),
        );
    }
    Some(more)
}

/// Whether the entry document of `analysed`, with each `(start, end, text)`
/// of `edits` written into it, analyses with no error that `analysed` does not
/// already have, as the module doc counts them.
///
/// The check for an edit to one open document that reads nothing outside its
/// own graph: the four generators of `crate::generate` and an override
/// completion row. `analysed` is the analysis before the edit, so this costs
/// one analysis, of the rewritten text. A range outside the text is `false`.
pub(crate) fn adds_no_error_in_entry(
    documents: &Documents,
    analysed: &Analysed,
    edits: &[(usize, usize, &str)],
) -> bool {
    let mut text = analysed.map.file(analysed.entry).text().to_owned();
    let mut ordered: Vec<&(usize, usize, &str)> = edits.iter().collect();
    ordered.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    for (start, end, replacement) in ordered {
        if text.get(*start..*end).is_none() {
            return false;
        }
        text.replace_range(*start..*end, replacement);
    }
    let Some(after) = crate::document::analyse_rewritten(documents, analysed, text) else {
        return false;
    };
    let same = |path: &Path| path.to_path_buf();
    let before = errors(analysed, &same);
    let counted = |path: &Path, kind: &str| {
        before
            .get(&(path.to_path_buf(), kind.to_owned()))
            .copied()
            .unwrap_or(0)
    };
    added(&after, &counted, &same, &|_| true).is_none()
}

/// The text of each file `rewrites` edits, by `canonical_key`, as it is now.
fn read_texts(documents: &Documents, rewrites: &[Rewrite]) -> BTreeMap<PathBuf, String> {
    let mut texts = BTreeMap::new();
    for rewrite in rewrites {
        let key = canonical_key(&rewrite.site.path);
        if texts.contains_key(&key) {
            continue;
        }
        if let Some(text) = disk_text(documents, &key) {
            texts.insert(key, text);
        }
    }
    texts
}

/// The text of `path` with the open buffers overlaid, or `None` for a file
/// that cannot be read.
fn disk_text(documents: &Documents, path: &Path) -> Option<String> {
    let mut map = SourceMap::new();
    documents.overlay(&mut map);
    let id = map.load(path).ok()?;
    Some(map.file(id).text().to_owned())
}

/// Writes each rewrite into its file's text, last first, so an earlier site's
/// bytes do not move. A rewrite whose range is outside its text, or that
/// overlaps the one after it, is skipped.
fn apply(texts: &mut BTreeMap<PathBuf, String>, rewrites: &[Rewrite]) {
    let mut by_file: BTreeMap<PathBuf, Vec<&Rewrite>> = BTreeMap::new();
    for rewrite in rewrites {
        by_file
            .entry(canonical_key(&rewrite.site.path))
            .or_default()
            .push(rewrite);
    }
    for (path, mut edits) in by_file {
        let Some(text) = texts.get_mut(&path) else {
            continue;
        };
        edits.sort_by_key(|rewrite| (rewrite.site.start, rewrite.site.end));
        let mut limit = usize::MAX;
        for rewrite in edits.into_iter().rev() {
            let (Ok(start), Ok(end)) = (
                usize::try_from(rewrite.site.start),
                usize::try_from(rewrite.site.end),
            ) else {
                continue;
            };
            if end > limit || text.get(start..end).is_none() {
                continue;
            }
            text.replace_range(start..end, &rewrite.text);
            limit = start;
        }
    }
}

/// Each moved file, by `canonical_key`, and the key it has after the move.
/// A directory moves every file under it that the index holds or the edit
/// changes.
fn places(
    index: &SymbolIndex,
    moves: &[(PathBuf, PathBuf)],
    texts: &BTreeMap<PathBuf, String>,
) -> BTreeMap<PathBuf, PathBuf> {
    let mut places = BTreeMap::new();
    for (old, new) in moves {
        let old = canonical_key(old);
        let new = crate::rename::new_key(new);
        for file in index.files().chain(texts.keys().map(PathBuf::as_path)) {
            if let Ok(rest) = file.strip_prefix(&old) {
                let moved = if rest.as_os_str().is_empty() {
                    new.clone()
                } else {
                    new.join(rest)
                };
                places.insert(file.to_path_buf(), moved);
            }
        }
    }
    places
}

/// `entry` analysed through `reads`, with the caches `documents` keeps.
/// Only the bodies of the files in `checks` are checked, or of every file
/// where it is `None`. Every other file keeps its current output, or is left
/// out.
fn analyse_with(
    documents: &Documents,
    reads: &Overlaid<'_>,
    entry: &Path,
    checks: Option<&BTreeSet<PathBuf>>,
) -> Option<Analysed> {
    let (mut session, mut trees) = documents.caches();
    analyse_through(
        reads,
        &mut session,
        &mut trees,
        Entry {
            path: entry,
            key: &canonical_key(entry),
        },
        0,
        None,
        &|key| checks.is_some_and(|checks| !checks.contains(key)),
        true,
    )
}

/// How many errors of each code each file of `analysed` has, by the file's
/// path after the edit. An error with no code is counted under its message.
fn errors(
    analysed: &Analysed,
    now: &impl Fn(&Path) -> PathBuf,
) -> BTreeMap<(PathBuf, String), usize> {
    let mut counts = BTreeMap::new();
    for (path, kind, _) in error_sites(analysed, now) {
        *counts.entry((path, kind)).or_insert(0) += 1;
    }
    counts
}

/// The first error of `after`, in a file `counts` takes, whose file has more
/// errors of its code than `before` counted.
fn added(
    after: &Analysed,
    before: &dyn Fn(&Path, &str) -> usize,
    now: &impl Fn(&Path) -> PathBuf,
    counts: &dyn Fn(&Path) -> bool,
) -> Option<Broken> {
    let mut seen: BTreeMap<(PathBuf, String), usize> = BTreeMap::new();
    for (path, kind, broken) in error_sites(after, now) {
        if !counts(&path) {
            continue;
        }
        let count = seen.entry((path.clone(), kind.clone())).or_insert(0);
        *count += 1;
        if *count > before(&path, &kind) {
            return Some(broken);
        }
    }
    None
}

/// Every error of `analysed` that has a position in a file with a path: the
/// file's path after the edit, the code or message it is counted under, and
/// the error as [`Broken`] reports it.
fn error_sites(
    analysed: &Analysed,
    now: &impl Fn(&Path) -> PathBuf,
) -> Vec<(PathBuf, String, Broken)> {
    let mut found = Vec::new();
    for diagnostic in analysed.diags.iter() {
        if !diagnostic.is_error() {
            continue;
        }
        let Some(span) = diagnostic.primary_span() else {
            continue;
        };
        let file = analysed.map.file(span.file);
        let Some(path) = file.path().map(now) else {
            continue;
        };
        let code = diagnostic.code.map(|code| code.to_string());
        let kind = code.clone().unwrap_or_else(|| diagnostic.message.clone());
        let (line, column) = file.line_col(span.start);
        found.push((
            path.clone(),
            kind,
            Broken {
                site: Site {
                    path: path.into(),
                    start: span.start,
                    end: span.end,
                },
                line: line + 1,
                column: column + 1,
                code,
                message: diagnostic.message.clone(),
            },
        ));
    }
    found
}

/// The open buffers, with the edit's texts overlaid on top at their paths
/// after the edit.
struct Overlaid<'a> {
    /// What every analysis reads.
    base: &'a Documents,
    /// Each changed or moved file's text, by its `canonical_key` after the edit.
    texts: Vec<(PathBuf, String)>,
}

impl Reads for Overlaid<'_> {
    fn overlay(&self, map: &mut SourceMap) {
        self.base.overlay(map);
        for (key, text) in &self.texts {
            map.overlay_key(key.clone(), text.clone());
        }
    }

    fn lender_for(&self, key: &Path) -> Option<&nvs_hir::Lender> {
        self.base.lender_for(key)
    }

    fn stubs(&self) -> Option<&Stubs> {
        Reads::stubs(self.base)
    }

    fn open_keys(&self) -> Vec<PathBuf> {
        self.base.open_keys()
    }

    fn walked(&self) -> Option<&Path> {
        self.base.walked()
    }

    fn siblings(&self) -> Option<&crate::document::Siblings> {
        None
    }
}
