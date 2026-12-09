//! The server's own file watcher, for a client that cannot register one.
//!
//! `rule:ide/the-server-is-synchronous` has a request read a revision, not one
//! `stat` per file it depends on, so a change on disk has to reach the store
//! as an event. A client that can register watched files sends
//! `workspace/didChangeWatchedFiles` for the globs [`crate::server`] names.
//! For a client that cannot, [`Watched::start`] watches the root itself with
//! `notify` (ReadDirectoryChangesW on Windows, inotify on Linux, FSEvents on
//! macOS) and hands each burst of events to the loop as that same
//! notification. The loop cannot tell the two apart, which is the point.
//!
//! **One channel, in the order things arrived.** The loop reads one receiver
//! at every turn and at every stop point. So a forwarding thread reads the
//! client's receiver and the watcher's events together and sends both into a
//! new channel, which becomes the loop's receiver. When the client's channel
//! closes, the forwarding thread ends and drops its sender, and the loop sees
//! the end as it would without the watcher.
//!
//! **An event is a hint, the rule `nvs serve`'s watcher follows.** A path
//! counts when it matches one of the five globs: a `.nvs` file, a `.nvsx`
//! file, a `package.toml`, an `nvs.toml`, or a `.json` file under
//! `.novis/completion/`. It also counts when it is a configuration input the
//! index records ([`Watched::watch_inputs`]), such as an included settings
//! file, or a file in an included folder. A path with no extension that is a
//! folder or is gone counts too, outside `target`, `vendor` and a
//! dot-folder: a renamed folder is one event, and the server finds the files
//! under it ([`crate::SymbolIndex::under`]). A rescan, or an error of the watch, sends a
//! notification with no changes, which still raises the store's revision, so
//! no kept analysis outlives a lost event. Events already queued when one is
//! forwarded go into the same notification, so a save that the system
//! reports as three events is one turn of the loop.
//!
//! **A watch that cannot be set is said once and replaced by a check.** The
//! server logs one `window/logMessage` warning with the folder and the
//! reason. It then compares what the index read with the disk at the long
//! idle and before a refactoring ([`crate::SymbolIndex::moved_on_disk`]), and
//! takes each path that moved as this watcher's change.
//!
//! **What it spends:** for a client without the capability only, one OS
//! watch over the root (recursive), the thread `notify` starts, the
//! forwarding thread, which only moves messages and never answers one, and
//! one path per configuration input of the index. Each event path with no
//! extension costs one `metadata` call. A
//! client that registers watched files, such as VS Code, starts none of it.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use lsp_server::{Connection, Message, Notification};
use lsp_types::notification::{DidChangeWatchedFiles, Notification as _};
use lsp_types::{DidChangeWatchedFilesParams, FileChangeType, FileEvent};
use notify::event::{ModifyKind, RenameMode};
use notify::{EventKind, EventKindMask, RecursiveMode, Watcher as _};

use crate::document::uri_of;

/// The watcher of a client that cannot watch, and the connection the loop
/// reads in place of the client's. Dropping it ends the watch.
pub(crate) struct Watched {
    /// The client's sender and the forwarded receiver.
    pub(crate) connection: Connection,
    /// Which paths count, shared with the watch's handler.
    counted: Arc<Counted>,
    /// Kept for its drop, which ends every watch.
    _watcher: notify::RecommendedWatcher,
}

/// What decides whether a path the watch reports counts ([`Counted::counts`]).
///
/// **Cost:** one path per configuration input of the index, usually one
/// `nvs.toml` per folder, replaced whenever the server says the inputs moved.
struct Counted {
    /// The root as the watch was given it, which prefixes every path it reports.
    root: PathBuf,
    /// The root's canonical key, which prefixes every input.
    canonical: PathBuf,
    /// The index's configuration inputs ([`crate::SymbolIndex::input_paths`]).
    inputs: RwLock<BTreeSet<PathBuf>>,
}

impl Counted {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            canonical: nvs_diagnostics::canonical_key(root),
            inputs: RwLock::new(BTreeSet::new()),
        }
    }

    /// Whether `path` counts: it matches one of the globs a client is asked
    /// to watch ([`globbed`]), it is a configuration input of the index or a
    /// file in an included folder, or it is a folder that was created,
    /// renamed or deleted. A folder is a path with no extension that is a
    /// folder or is gone, outside `target`, `vendor` and a dot-folder. So a
    /// folder whose name has a dot, such as `v1.2`, is not taken as a folder.
    fn counts(&self, path: &Path) -> bool {
        if globbed(path) {
            return true;
        }
        let inside = path.strip_prefix(&self.root).ok();
        let key = inside.map_or_else(|| path.to_path_buf(), |rest| self.canonical.join(rest));
        let inputs = self
            .inputs
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if inputs.contains(&key) || key.parent().is_some_and(|dir| inputs.contains(dir)) {
            return true;
        }
        drop(inputs);
        let skipped = inside.is_some_and(|rest| {
            rest.components().any(|part| {
                part.as_os_str().to_str().is_some_and(|name| {
                    name == "target" || name == "vendor" || name.starts_with('.')
                })
            })
        });
        path.extension().is_none() && !skipped && (path.is_dir() || !path.exists())
    }
}

impl Watched {
    /// Replaces the configuration inputs whose events count with `inputs`.
    pub(crate) fn watch_inputs<'a>(&self, inputs: impl Iterator<Item = &'a Path>) {
        let now: BTreeSet<PathBuf> = inputs.map(Path::to_path_buf).collect();
        *self
            .counted
            .inputs
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = now;
    }

    /// Watches `root` and forwards `client`'s messages and the watcher's
    /// events into one channel. The error is why the watcher or the
    /// forwarding thread cannot start. The server then logs it once and
    /// checks the files' stamps itself ([`crate::SymbolIndex::moved_on_disk`]).
    /// `fail` is a debug build's test hook that fails the watch at once.
    pub(crate) fn start(client: &Connection, root: &Path, fail: bool) -> Result<Self, String> {
        if fail {
            return Err("the test hook failed the watch".to_owned());
        }
        let (events, changes) = crossbeam_channel::unbounded::<Option<FileEvent>>();
        let counted = Arc::new(Counted::new(root));
        let judge = Arc::clone(&counted);
        let handler = move |event: notify::Result<notify::Event>| {
            match event {
                Ok(event) if !event.need_rescan() => {
                    for change in file_events(&event, &judge) {
                        let _ = events.send(Some(change));
                    }
                }
                // A rescan or an error of the watch: events may be lost, so
                // the revision rises with no path named.
                _ => {
                    let _ = events.send(None);
                }
            }
            // The watcher's own thread is never told the server went quiet, so it keeps no
            // cached block and gives its freed pages back after each event.
            nvs_runtime::budget::shut_pooled_blocks();
        };
        let config = notify::Config::default()
            .with_event_kinds(EventKindMask::CORE)
            .with_fsevent_latency(Duration::ZERO);
        let mut watcher =
            notify::RecommendedWatcher::new(handler, config).map_err(|error| error.to_string())?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|error| error.to_string())?;
        let (sender, receiver) = crossbeam_channel::unbounded();
        let from_client = client.receiver.clone();
        std::thread::Builder::new()
            .name("nvs-lsp-watch".to_owned())
            .spawn(move || forward(&from_client, &changes, &sender))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            connection: Connection {
                sender: client.sender.clone(),
                receiver,
            },
            counted,
            _watcher: watcher,
        })
    }
}

/// Moves every message of `client` and every burst of `changes` into `into`,
/// until the client's channel closes or the loop's receiver is gone.
fn forward(
    client: &Receiver<Message>,
    changes: &Receiver<Option<FileEvent>>,
    into: &Sender<Message>,
) {
    loop {
        let message = crossbeam_channel::select! {
            recv(client) -> message => match message {
                Ok(message) => message,
                Err(_) => return,
            },
            recv(changes) -> change => match change {
                Ok(first) => notification(std::iter::once(first).chain(changes.try_iter())),
                // The watcher is gone, so only the client is left.
                Err(_) => {
                    for message in client {
                        if into.send(message).is_err() {
                            return;
                        }
                    }
                    return;
                }
            },
        };
        if into.send(message).is_err() {
            return;
        }
    }
}

/// One `workspace/didChangeWatchedFiles` carrying each change of a burst
/// once, in the order the burst first named it. A `None` in the burst names
/// no path and adds nothing.
fn notification(burst: impl Iterator<Item = Option<FileEvent>>) -> Message {
    let mut seen: HashSet<(String, FileChangeType)> = HashSet::new();
    let mut changes: Vec<FileEvent> = Vec::new();
    for change in burst.flatten() {
        if seen.insert((change.uri.as_str().to_owned(), change.typ)) {
            changes.push(change);
        }
    }
    let params = DidChangeWatchedFilesParams { changes };
    Message::Notification(Notification::new(
        DidChangeWatchedFiles::METHOD.to_owned(),
        params,
    ))
}

/// The changes one `notify` event reports, one per path that counts
/// ([`Counted::counts`]). A rename's old name is a deletion and its new name
/// a creation, for a folder as for a file.
fn file_events(event: &notify::Event, counted: &Counted) -> Vec<FileEvent> {
    let kinds: Vec<FileChangeType> = match event.kind {
        EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
            vec![FileChangeType::CREATED]
        }
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            vec![FileChangeType::DELETED]
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
            vec![FileChangeType::DELETED, FileChangeType::CREATED]
        }
        _ => vec![FileChangeType::CHANGED],
    };
    event
        .paths
        .iter()
        .enumerate()
        .filter(|(_, path)| counted.counts(path))
        .filter_map(|(at, path)| {
            let typ = *kinds.get(at).or(kinds.last())?;
            Some(FileEvent {
                uri: uri_of(path)?,
                typ,
            })
        })
        .collect()
}

/// Whether `path` matches one of the five globs a client is asked to watch:
/// `**/*.nvs`, `**/*.nvsx`, `**/package.toml`, `**/nvs.toml` and
/// `**/.novis/completion/**/*.json`.
fn globbed(path: &Path) -> bool {
    let named = |name: &str| path.file_name().is_some_and(|file| file == name);
    let extension = |wanted: &str| path.extension().is_some_and(|ext| ext == wanted);
    if extension("nvs") || extension("nvsx") || named("package.toml") || named("nvs.toml") {
        return true;
    }
    extension("json") && under_completion(path)
}

/// Whether `path` lies under a `.novis/completion` directory.
fn under_completion(path: &Path) -> bool {
    let parts: Vec<&std::ffi::OsStr> = path.components().map(|part| part.as_os_str()).collect();
    parts
        .windows(2)
        .any(|pair| pair[0] == ".novis" && pair[1] == "completion")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_globs_are_the_paths_that_count() {
        assert!(globbed(Path::new("/w/src/Shop.nvs")));
        assert!(globbed(Path::new("/w/ext/shop.nvsx")));
        assert!(globbed(Path::new("/w/package.toml")));
        assert!(globbed(Path::new("/w/app/nvs.toml")));
        assert!(globbed(Path::new("/w/.novis/completion/routes/a.json")));
        assert!(!globbed(Path::new("/w/data/a.json")));
        assert!(!globbed(Path::new("/w/README.md")));
    }

    /// A folder renamed under the root is one event with two paths: the old
    /// one, which is gone, and the new one, which is a folder. Both count,
    /// as a deletion and a creation. A folder under `target` does not count.
    #[test]
    fn a_folder_rename_passes_as_a_deletion_and_a_creation() {
        let root = nvs_repo::scratch("lsp-watch-folder-rename");
        let now = root.join("billing");
        std::fs::create_dir(&now).expect("the scratch directory is writable");
        let counted = Counted::new(root.path());
        let rename = notify::Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path(root.join("invoices"))
            .add_path(now.clone());
        let events = file_events(&rename, &counted);
        let uri = |path: &Path| uri_of(path).expect("a scratch path is UTF-8");
        assert_eq!(
            events,
            [
                FileEvent {
                    uri: uri(&root.join("invoices")),
                    typ: FileChangeType::DELETED,
                },
                FileEvent {
                    uri: uri(&now),
                    typ: FileChangeType::CREATED,
                },
            ]
        );

        let built = root.join("target").join("debug");
        std::fs::create_dir_all(&built).expect("the scratch directory is writable");
        let create = notify::Event::new(EventKind::Create(notify::event::CreateKind::Folder))
            .add_path(built);
        assert!(file_events(&create, &counted).is_empty());
    }

    /// A file the index reads as configuration counts once the server names
    /// it, whatever its name, and so does a file in an included folder.
    #[test]
    fn an_included_settings_file_counts_once_it_is_an_input() {
        let root = nvs_repo::scratch("lsp-watch-inputs");
        let included = root.join("settings.local");
        std::fs::write(&included, "").expect("the scratch directory is writable");
        let counted = Counted::new(root.path());
        assert!(!counted.counts(&included), "not an input yet");
        let key = nvs_diagnostics::canonical_key(&included);
        let folder = nvs_diagnostics::canonical_key(root.path()).join("conf.d");
        *counted.inputs.write().expect("no writer panicked") = [key, folder].into_iter().collect();
        assert!(counted.counts(&included));
        assert!(counted.counts(&root.join("conf.d").join("mail.cfg")));
    }
}
