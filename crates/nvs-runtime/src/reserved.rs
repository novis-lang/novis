//! The folders no program and no extension uses, whatever a grant covers: the data folder's
//! `cache/` and `run/`, and the folder `[opcache] file_cache_dir` names.
//!
//! `rule:config/a-reload-command-checks-now-and-waits` says a request cannot reach the reload
//! endpoint under `run/`, and the compile cache is native code every program of the process runs. A
//! grant an operator wrote for one of these folders, or for a folder above it, must not reach it.
//!
//! Two questions are asked of a resolved path:
//!
//! - [`holding`]: is the path inside a reserved folder? Every door asks it.
//! - [`on_the_way`]: does the path name an entry that leads to a reserved folder: the folder, one
//!   above it, or a link on the path the operator wrote? A door that moves, replaces or removes a
//!   name asks it too. A program that moved the folder above the cache could write into the cache
//!   under the new name and move it back, and one that replaced such a link would choose the folder
//!   the next start reads its compiled code from.
//!
//! Where the platform's file names ignore case, both compare in lower case, because the last name
//! of a move is the one the program wrote, and so is every name that does not exist yet.
//!
//! **What it spends:** once per folder and process, one resolution per name of its path and a few
//! paths. The list only grows, by one node per distinct `file_cache_dir` a reload brings, because
//! a reload back to an older folder reads what is in it. A door call spends one comparison per
//! folder, takes no lock, and on Windows and macOS makes one lower-case copy of its path.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use nvs_config::capability::resolved;
use nvs_config::resolve::Disk;

/// How many links [`entries`] follows for one folder. Linux ends a path's resolution at 40 too.
const LINKS: usize = 40;

/// One reserved folder.
#[derive(Debug)]
pub(crate) struct Reserved {
    /// The folder resolved, as [`compared`] gives it. A folder that does not exist yet keeps its
    /// missing names as written, which is how it is spelled once it is created.
    at: PathBuf,
    /// Every entry the written path passes through, each as [`compared`] gives it.
    entries: Vec<PathBuf>,
    /// What a refusal calls the folder.
    pub(crate) name: &'static str,
}

/// A link of the list of configured folders. Each is written once, so a reader takes no lock.
#[derive(Debug)]
struct Node {
    folder: Reserved,
    next: OnceLock<Box<Node>>,
}

/// The folders [`reserve`] added, in the order it added them.
static CONFIGURED: OnceLock<Box<Node>> = OnceLock::new();

/// The data folder's two, resolved once per process, because the data folder is set once, at
/// startup. Empty when this process has no data folder.
fn of_the_data_folder() -> &'static [Reserved] {
    static FOLDERS: OnceLock<Vec<Reserved>> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        nvs_config::data::current().map_or_else(Vec::new, |folder| {
            [
                (
                    folder.cache(),
                    "the `cache/` folder of the Novis data folder",
                ),
                (folder.run(), "the `run/` folder of the Novis data folder"),
            ]
            .into_iter()
            .filter_map(|(dir, name)| Reserved::new(&dir, name))
            .collect()
        })
    })
}

/// Makes the data folder's part of the list now ([`crate::capability::resolve_reserved_folders`]).
pub(crate) fn resolve() {
    let _ = of_the_data_folder();
}

/// Reserves `dir`, the folder `[opcache] file_cache_dir` names, for the rest of the process.
/// Reserving a folder again changes nothing.
pub(crate) fn reserve(dir: &Path) {
    let Some(mut folder) = Reserved::new(dir, "the folder of `[opcache] file_cache_dir`") else {
        return;
    };
    let mut slot = &CONFIGURED;
    loop {
        if let Some(node) = slot.get() {
            if node.folder.at == folder.at && node.folder.entries == folder.entries {
                return;
            }
            slot = &node.next;
            continue;
        }
        let node = Box::new(Node {
            folder,
            next: OnceLock::new(),
        });
        // Another thread may have filled the slot since the read above. Its folder is compared next.
        match slot.set(node) {
            Ok(()) => return,
            Err(node) => folder = node.folder,
        }
    }
}

/// Every reserved folder.
fn all() -> impl Iterator<Item = &'static Reserved> {
    let configured =
        std::iter::successors(CONFIGURED.get(), |node| node.next.get()).map(|node| &node.folder);
    of_the_data_folder().iter().chain(configured)
}

/// Whether there is no reserved folder at all.
pub(crate) fn is_empty() -> bool {
    all().next().is_none()
}

/// The reserved folder that the resolved path `at` is in, or is.
pub(crate) fn holding(at: &Path) -> Option<&'static Reserved> {
    let at = compared(at);
    all().find(|folder| at.starts_with(&folder.at))
}

/// The reserved folder that the entry `at` leads to. `at` is a resolved folder and one name.
pub(crate) fn on_the_way(at: &Path) -> Option<&'static Reserved> {
    let at = compared(at);
    all().find(|folder| folder.entries.iter().any(|entry| *entry == *at))
}

impl Reserved {
    /// `dir` with everything that leads to it, or `None` where no folder above it resolves.
    fn new(dir: &Path, name: &'static str) -> Option<Self> {
        let at = resolved(dir, &Disk)?;
        Some(Self {
            at: compared(&at).into_owned(),
            entries: entries(dir),
            name,
        })
    }
}

/// Every entry that `path` passes through: `path`, each folder above it, and the same of each
/// link's target. An entry is its folder resolved and its own name, the form a door that changes a
/// name checks. One that is no link is also resolved whole, which gives a short name its long form.
fn entries(path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![path.to_path_buf()];
    let mut links = 0;
    while let Some(path) = waiting.pop() {
        for step in path.ancestors() {
            let (Some(above), Some(name)) = (step.parent(), step.file_name()) else {
                continue;
            };
            let Some(above) = resolved(above, &Disk) else {
                continue;
            };
            let entry = above.join(name);
            if let Ok(target) = std::fs::read_link(&entry) {
                links += 1;
                if links <= LINKS {
                    waiting.push(above.join(target));
                }
            } else if let Some(whole) = resolved(&entry, &Disk) {
                push(&mut found, &whole);
            }
            push(&mut found, &entry);
        }
    }
    found
}

/// Adds `entry` to `found` as [`compared`] gives it, once.
fn push(found: &mut Vec<PathBuf>, entry: &Path) {
    let entry = compared(entry);
    if !found.iter().any(|known| *known == *entry) {
        found.push(entry.into_owned());
    }
}

/// `path` as two paths are compared here: in lower case where file names ignore case, which is
/// Windows and macOS, and as it is elsewhere.
fn compared(path: &Path) -> Cow<'_, Path> {
    if cfg!(any(windows, target_os = "macos")) {
        Cow::Owned(PathBuf::from(path.to_string_lossy().to_lowercase()))
    } else {
        Cow::Borrowed(path)
    }
}
