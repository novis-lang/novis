//! Every missing route path at once: the bulk form of `E0747`'s fix
//! (`rule:routing/a-quick-fix-writes-a-derived-path`).
//!
//! A `#[Route]` with no `path` is `E0747`, and its suggestion writes the path
//! the file's folder's `routePath` template derives. This module takes that
//! suggestion from every such diagnostic and applies them together. It derives
//! nothing itself, so the light bulb, the source action and `nvs code
//! fill-paths` write one string for one route. A route whose `path` is written,
//! at any type, has no suggestion, so it is never touched.
//!
//! Two clients read it. [`at`] is the editor's source action for the open
//! file, *Fill every missing route path in this file*. [`filled`] is `nvs code
//! fill-paths` over a list of files, and its edit passes
//! [`crate::refactor::checked`] before it is returned, as every `nvs code`
//! write does.
//!
//! # Decision: a file is analysed only when the index counted an `E0747` in it
//!
//! [`filled`] reads the error counts the index recorded for each file and
//! analyses only a file with an `E0747`. A project with no missing path
//! analyses nothing before the check, and one lookup per file is the whole
//! cost of the files it skips. Every file is a candidate, not only the folders
//! with `routes`, because `E0747` is reported for every `#[Route]` the checker
//! reads, wherever it is.
//!
//! # Decision: the source action is not checked before it is offered
//!
//! The editor's action is the light bulb's fixes applied together, as a
//! fix-all applies fixes, and it is offered only to a client that asks for a
//! source action. A filled path that adds an error, such as `E0748` for two
//! routes that derive one path, shows as a diagnostic in the open file at
//! once. `nvs code` writes files nobody is looking at, so it checks first.
//!
//! # What it spends
//!
//! Nothing at run time, since it only edits source. The source action reads
//! the diagnostics the analysis already holds. [`filled`] analyses each file
//! with an `E0747` once, then runs the refactoring check once. Everything is
//! dropped with the answer.

use std::path::PathBuf;

use nvs_diagnostics::{PositionEncoding, Suggestion, code};

use crate::diagnostics::phase_gated;
use crate::document::{Analysed, Documents, analyse_file};
use crate::position::range_at;
use crate::rename::Rewrite;
use crate::render::{Action, Edit};
use crate::{Site, SymbolIndex};

/// The kind the source action is filed under.
pub const KIND: &str = "source.fillRoutePaths.nvs";

/// What the action is called in the editor.
const TITLE: &str = "Fill every missing route path in this file";

/// The `E0747` path insertions in the entry document of `analysed`, in source
/// order, each once.
fn insertions(analysed: &Analysed) -> Vec<&Suggestion> {
    let mut found: Vec<&Suggestion> = phase_gated(&analysed.diags)
        .into_iter()
        .filter(|diagnostic| diagnostic.code == Some(code::E_ROUTE_INCOMPLETE))
        .flat_map(|diagnostic| diagnostic.suggestions.iter())
        .filter(|suggestion| suggestion.span.file == analysed.entry)
        .collect();
    found.sort_by_key(|suggestion| (suggestion.span.start, suggestion.span.end));
    found.dedup_by_key(|suggestion| (suggestion.span.start, suggestion.span.end));
    found
}

/// The source action that writes every missing route path of the open file,
/// or `None` when no `#[Route]` in it is missing one.
#[must_use]
pub fn at(analysed: &Analysed, encoding: PositionEncoding) -> Option<Action> {
    let file = analysed.map.file(analysed.entry);
    let found = insertions(analysed);
    let (first, rest) = found.split_first()?;
    Some(Action {
        title: TITLE.to_owned(),
        kind: KIND.to_owned(),
        range: range_at(file, first.span, encoding),
        replacement: first.replacement.clone(),
        also: rest
            .iter()
            .map(|suggestion| Edit {
                range: range_at(file, suggestion.span, encoding),
                replacement: suggestion.replacement.clone(),
            })
            .collect(),
    })
}

/// Every edit that writes a missing route path into `files`, each a key the
/// index holds, checked before it is returned
/// (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`). Empty when no
/// `#[Route]` in them is missing a path.
///
/// # Errors
///
/// Returns the refusal when the filled paths would add an error, or a message
/// for a file that cannot be read.
pub fn filled(
    documents: &Documents,
    index: &SymbolIndex,
    files: &[PathBuf],
) -> Result<Vec<Rewrite>, String> {
    let incomplete = code::E_ROUTE_INCOMPLETE.as_str();
    let mut rewrites: Vec<Rewrite> = Vec::new();
    for path in files {
        if index.error_count(path, incomplete) == 0 {
            continue;
        }
        let analysed = analyse_file(documents, path, 0)
            .ok_or_else(|| format!("`{}` cannot be read.", path.display()))?;
        let site_path: std::sync::Arc<std::path::Path> = path.as_path().into();
        rewrites.extend(insertions(&analysed).into_iter().map(|suggestion| Rewrite {
            site: Site {
                path: site_path.clone(),
                start: suggestion.span.start,
                end: suggestion.span.end,
            },
            text: suggestion.replacement.clone(),
        }));
    }
    if rewrites.is_empty() {
        return Ok(rewrites);
    }
    crate::refactor::checked(documents, index, rewrites, &[])
        .map(|checked| checked.rewrites)
        .map_err(|broken| broken.refusal())
}
