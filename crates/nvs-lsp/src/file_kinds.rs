//! What each file in the workspace declares, for an editor's file list.
//!
//! `nvs/fileKinds` is the seventh request of Novis's own
//! (`rule:ide/the-request-set-is-closed`), and it is
//! `rule:ide/a-file-shows-what-it-declares`: every file the index holds that
//! declares exactly one class, interface, enum, `type` alias, attribute or
//! `extend` block and nothing else, with that kind, and every file with a route handler in it, with its
//! routes. The editor shows the kind, or that the file serves routes, beside
//! the file's name.
//!
//! **The answer is the index's, never a second walk.** Which files have that
//! shape is `nvs_hir::autoload::sole_declaration`, the scan the compiler holds
//! an autoloaded file to, run once per file where the index already reads it
//! ([`crate::SymbolIndex::sole_kinds`]). A file reached by `require` that
//! happens to have the same shape is in the list too, because it declares one
//! thing just as plainly. A file's routes are the ones the index recorded on
//! its methods, read off the route table of the analysis that indexed it
//! ([`crate::index::Declaration::routes`]), so a route is listed whatever
//! shape its file has.
//!
//! A client asks again whenever the index may have changed — at start, after
//! a workspace pass, after an open document changes, and when the server
//! sends [`CHANGED`] — and each answer costs one pass over the index's file
//! map, with no analysis.
//!
//! **A client sends the revision it last applied, and gets what changed
//! since** ([`delta`]). The server keeps the list it last sent under a
//! revision number. When the client's `since` is that number, the answer
//! names only the files whose entry changed or went away, and a settle that
//! moved no badge answers an empty list under the same number. Any other
//! `since`, such as `0` at start or after a server restart, gets the whole
//! list with `full: true`. So a client in a large tree receives, parses and
//! redraws only the files that moved. A request with no `since` gets the whole
//! list as a bare array, the answer an older client reads. **Cost:** one
//! [`FileKind`] per file with a badge, kept for the server's life. One client
//! talks to one server, so one list is kept.
//!
//! **The answer is what the index holds now.** Entries still waiting to be
//! read are not in it, so the list at start is short until the index is
//! settled. The server sends [`CHANGED`] each time the queue empties, and the
//! client asks again. Waiting for the queue instead would hold every other
//! request behind the whole tree's analysis, because a client asks for this
//! list the moment the server starts.
//!
//! **The two fields are optional on the wire, so an older client keeps
//! working.** A file with routes but not the one-type shape has no `kind`, and
//! a client that knows only `kind` draws nothing for it, as it did before.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::document::uri_of;
use crate::index::{DeclKind, SymbolIndex};

/// The method this request is asked under.
///
/// Namespaced for [`crate::redactions::METHOD`]'s reason: it is not LSP's.
pub const METHOD: &str = "nvs/fileKinds";

/// The notification the server sends when the index has settled, so the
/// client asks [`METHOD`] again. It has no parameters.
pub const CHANGED: &str = "nvs/fileKindsChanged";

/// One file, the kind of the one type it declares, and the routes its methods
/// handle. At least one of the two is present.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileKind {
    /// The file, as a `file:` URI.
    pub uri: String,
    /// `class`, `interface`, `enum`, `type`, `attribute` or `extend`, and absent for a file that
    /// declares anything but exactly one type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// Every route a method in this file handles, in source order, each as its
    /// verb in capitals and its path as written (`GET /users/{id}`). Absent
    /// when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<String>,
}

/// Every file in `index` that declares exactly one type or has a route
/// handler, in path order.
///
/// **Memory:** one map entry per one-type file for the length of the answer,
/// in the editor process.
#[must_use]
pub fn answer(index: &SymbolIndex) -> Vec<FileKind> {
    let sole: BTreeMap<_, _> = index.sole_kinds().collect();
    index
        .files()
        .filter_map(|path| {
            let kind = sole.get(path).copied().and_then(word);
            let routes: Vec<String> = index
                .declarations_in(path)
                .iter()
                .flat_map(|declared| declared.routes.iter().cloned())
                .collect();
            if kind.is_none() && routes.is_empty() {
                return None;
            }
            Some(FileKind {
                uri: uri_of(path)?.as_str().to_owned(),
                kind,
                routes,
            })
        })
        .collect()
}

/// What a client sends with [`METHOD`]: the revision of the last answer it
/// applied, `0` for none. A client that sends no params gets the whole list
/// as a bare array.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Params {
    /// The `revision` of the last answer the client applied.
    pub since: u64,
}

impl Params {
    /// The params of one request, or `None` for a request that sent none,
    /// which is how an older client asks.
    ///
    /// # Errors
    ///
    /// When params are present and are not `{ "since": <number> }`.
    pub fn from_value(value: serde_json::Value) -> Result<Option<Self>, serde_json::Error> {
        if value.is_null() {
            return Ok(None);
        }
        serde_json::from_value(value).map(Some)
    }
}

/// The answer to a request that sent `since`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Delta {
    /// The revision this answer brings the client to. The client sends it as
    /// `since` next time.
    pub revision: u64,
    /// `true` when `changed` is the whole list, and the client drops every
    /// file it held before.
    pub full: bool,
    /// Each file whose entry is new or different, or every file when `full`.
    pub changed: Vec<FileKind>,
    /// The URI of each file that had an entry and has none now. Empty when
    /// `full`.
    pub removed: Vec<String>,
}

/// The list last sent, by URI, and the revision it was sent under. `0` is
/// no list sent.
///
/// **Memory:** one [`FileKind`] per file with a badge, kept for the server's
/// life and replaced as each answer moves it.
#[derive(Debug, Default)]
pub struct Sent {
    revision: u64,
    files: BTreeMap<String, FileKind>,
}

/// The answer to a client that last applied `since`: what changed since, or
/// the whole list when `since` is not the revision `sent` holds. `sent` then
/// holds the list as it is now.
#[must_use]
pub fn delta(index: &SymbolIndex, sent: &mut Sent, since: u64) -> Delta {
    step(answer(index), sent, since)
}

/// [`delta`] over the list `now`, which is [`answer`]'s.
fn step(now: Vec<FileKind>, sent: &mut Sent, since: u64) -> Delta {
    let now: BTreeMap<String, FileKind> = now
        .into_iter()
        .map(|file| (file.uri.clone(), file))
        .collect();
    let moved = now != sent.files;
    let known = since != 0 && since == sent.revision;
    let delta = if known {
        Delta {
            revision: 0,
            full: false,
            changed: now
                .iter()
                .filter(|(uri, file)| sent.files.get(*uri) != Some(*file))
                .map(|(_, file)| file.clone())
                .collect(),
            removed: sent
                .files
                .keys()
                .filter(|uri| !now.contains_key(*uri))
                .cloned()
                .collect(),
        }
    } else {
        Delta {
            revision: 0,
            full: true,
            changed: now.values().cloned().collect(),
            removed: Vec::new(),
        }
    };
    if moved || sent.revision == 0 {
        sent.revision += 1;
        sent.files = now;
    }
    Delta {
        revision: sent.revision,
        ..delta
    }
}

/// The word the wire carries for a kind a file may declare on its own, and
/// `None` for a member, which no file declares on its own. An attribute
/// declaration is `attribute`, and an `extend` block is `extend`. A client that does not know a word draws
/// nothing for the file, so an older client needs no version check.
const fn word(kind: DeclKind) -> Option<&'static str> {
    match kind {
        DeclKind::Class => Some("class"),
        DeclKind::Interface => Some("interface"),
        DeclKind::Enum => Some("enum"),
        DeclKind::TypeAlias => Some("type"),
        DeclKind::Attribute => Some("attribute"),
        DeclKind::Extend => Some("extend"),
        DeclKind::Method
        | DeclKind::Property
        | DeclKind::Const
        | DeclKind::EnumCase
        | DeclKind::Field => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{FileKind, Sent, step};

    fn file(name: &str, kind: &'static str) -> FileKind {
        FileKind {
            uri: format!("file:///app/{name}.nvs"),
            kind: Some(kind),
            routes: Vec::new(),
        }
    }

    #[test]
    fn a_known_revision_gets_only_what_changed() {
        let mut sent = Sent::default();
        let first = step(
            vec![file("Post", "class"), file("Page", "interface")],
            &mut sent,
            0,
        );
        assert!(first.full);
        assert_eq!(first.changed.len(), 2);

        let same = step(
            vec![file("Post", "class"), file("Page", "interface")],
            &mut sent,
            first.revision,
        );
        assert_eq!(
            same.revision, first.revision,
            "nothing moved, so the revision stays"
        );
        assert!(!same.full && same.changed.is_empty() && same.removed.is_empty());

        let moved = step(
            vec![file("Post", "enum"), file("Tag", "class")],
            &mut sent,
            same.revision,
        );
        assert!(!moved.full);
        assert!(moved.revision > same.revision);
        assert_eq!(
            moved.changed,
            vec![file("Post", "enum"), file("Tag", "class")]
        );
        assert_eq!(moved.removed, vec!["file:///app/Page.nvs".to_owned()]);
    }

    #[test]
    fn an_unknown_revision_gets_the_whole_list() {
        let mut sent = Sent::default();
        let first = step(vec![file("Post", "class")], &mut sent, 0);
        let stale = step(vec![file("Post", "class")], &mut sent, first.revision + 7);
        assert!(stale.full);
        assert_eq!(stale.changed, vec![file("Post", "class")]);
        assert_eq!(stale.revision, first.revision);
    }
}
