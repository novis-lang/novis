//! A server's compile takes its program's kept walk in place of a second walk,
//! the grant read and the package check, where the walk would give the same
//! result (`rule:config/an-edit-reaches-the-next-request-without-a-restart`).
//!
//! The session keeps the last clean walk of each entry
//! (`nvs_lsp::graph::KeptResolution`). A compile takes it where all of these
//! hold:
//!
//! - the walk's inputs are the same: what was asked and the extension set, and
//!   no borrowed map and no lent files;
//! - the round's look found every probe, missed path and listed directory of
//!   the program's trace as it was (`Looked::walk_may_hold`);
//! - every file the map held besides the walk's own, such as a `package.toml`,
//!   was confirmed by that look to hold the text the walk's compile read;
//! - each file of the walk loads at the id it had, and each one whose text
//!   moved parses clean and splices ([`nvs_hir::KeptWalk::splice`]).
//!
//! Then every file is loaded into the map in the kept order, each missed path
//! and each link is noted again, and the kept grant table and packages are the
//! result. So the map, and the trace the server builds from it, name every
//! file, missed path and link a fresh walk names.
//!
//! **What it spends:** see `nvs_lsp::graph::KeptResolution`. A compile where it
//! does not hold after files were loaded builds the map again, so it reads
//! each moved file twice.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_diagnostics::{Diagnostics, SourceId, SourceMap};
use nvs_lsp::graph::{Confirmed, KeptFile, KeptResolution};
use rustc_hash::FxHashSet;

/// What [`take`] found.
pub(crate) enum Took {
    /// The kept walk holds, spliced for the files that moved.
    Held(Box<KeptResolution>),
    /// No kept walk holds, and the map is as it was.
    Missed,
    /// No kept walk holds, and the map has files loaded the walk will load
    /// again, so the caller builds it again.
    Spoiled,
}

/// The digest of a walk's inputs beside its files: `asked` and the extension
/// set `extensions`.
pub(crate) fn inputs(
    asked: nvs_hir::Asked,
    extensions: &[Arc<nvs_ext::manifest::Manifest>],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"nvs kept walk\0");
    hasher.update(&[u8::from(asked.strict_docs), u8::from(asked.scan)]);
    hasher.update(&nvs_lsp::records::extensions(extensions));
    *hasher.finalize().as_bytes()
}

/// What a fresh clean walk leaves for a kept one, taken right after the
/// package check: each file's shape, what the map held and missed, and the
/// packages.
pub(crate) struct Fresh {
    shapes: Option<nvs_hir::Shapes>,
    files: Vec<KeptFile>,
    missed: Vec<PathBuf>,
    links: Vec<nvs_diagnostics::Link>,
    packages: nvs_types::package::Packages,
}

impl Fresh {
    /// Records every file `map` holds with a path, in its order, and every path
    /// it missed, beside `shapes` and `packages`.
    pub(crate) fn new(
        shapes: nvs_hir::Shapes,
        map: &SourceMap,
        packages: nvs_types::package::Packages,
    ) -> Self {
        let files = map
            .files()
            .filter_map(|file| {
                Some(KeptFile {
                    path: file.path()?.to_path_buf(),
                    key: file.key().map(Path::to_path_buf),
                    id: file.id(),
                    hash: file.text_hash(),
                })
            })
            .collect();
        Self {
            shapes: Some(shapes),
            files,
            missed: map.missed().to_vec(),
            links: map.links().to_vec(),
            packages,
        }
    }

    /// Takes the shapes out, for the walk.
    pub(crate) fn shapes(&mut self) -> nvs_hir::Shapes {
        self.shapes.take().unwrap_or_default()
    }

    /// The kept resolution of `walk`, whose inputs are `inputs` and whose grant
    /// table read `grants`.
    pub(crate) fn kept(
        self,
        walk: nvs_hir::KeptWalk,
        inputs: [u8; 32],
        grants: nvs_config::grants::Grants,
    ) -> KeptResolution {
        KeptResolution {
            walk,
            inputs,
            files: self.files,
            missed: self.missed,
            links: self.links,
            grants,
            packages: self.packages,
        }
    }
}

/// Takes the kept walk of the entry `entry`, loaded at `entry_id` and keyed by
/// its canonical path, where it holds for this compile. `confirmed` is what the
/// round's look confirmed, `inputs` is [`inputs`] of this compile, and `roster`
/// and `strict_docs` are what the walk takes.
pub(crate) fn take(
    session: &mut nvs_lsp::Session,
    (entry, entry_id): (&Path, SourceId),
    map: &mut SourceMap,
    confirmed: &Confirmed,
    inputs: [u8; 32],
    roster: nvs_hir::CoreRoster<'_>,
    strict_docs: bool,
) -> Took {
    let Some(mut kept) = session.take_resolution(entry) else {
        return Took::Missed;
    };
    if kept.inputs != inputs || kept.walk.loaded.first().map(|file| file.id) != Some(entry_id) {
        return Took::Missed;
    }
    let walked: FxHashSet<SourceId> = kept.walk.loaded.iter().map(|file| file.id).collect();
    if kept
        .files
        .iter()
        .any(|file| !walked.contains(&file.id) && confirmed.get(&file.path) != Some(&file.hash))
    {
        return Took::Missed;
    }
    let mut moved = Vec::new();
    for file in &kept.files {
        let id = if file.id == entry_id {
            entry_id
        } else if file.key.as_deref() == Some(file.path.as_path()) {
            match map.load_keyed(&file.path) {
                Ok(id) => id,
                Err(_) => return Took::Spoiled,
            }
        } else {
            match map.load(&file.path) {
                Ok(id) => id,
                Err(_) => return Took::Spoiled,
            }
        };
        if id != file.id {
            return Took::Spoiled;
        }
        if map.file(id).text_hash() != file.hash {
            if !walked.contains(&id) {
                return Took::Spoiled;
            }
            moved.push(id);
        }
    }
    for path in &kept.missed {
        map.note_missing(path);
    }
    for link in &kept.links {
        map.note_link(&link.written, &link.found);
    }
    for id in moved {
        let mut diags = Diagnostics::new();
        let stmts = session.parse_entry(map.file(id), &mut diags);
        if !diags.is_empty()
            || !kept.walk.splice(
                map.file(id),
                stmts,
                roster,
                strict_docs,
                session.kept_links(),
            )
        {
            return Took::Spoiled;
        }
    }
    Took::Held(Box::new(kept))
}
