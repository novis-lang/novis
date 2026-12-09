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
//! counts when it matches one of the four globs: a `.nvs` file, a
//! `package.toml`, an `nvs.toml`, or a `.json` file under
//! `.novis/completion/`. A rescan, or an error of the watch, sends a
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
//! watch over the root (recursive), the thread `notify` starts, and the
//! forwarding thread, which only moves messages and never answers one. A
//! client that registers watched files, such as VS Code, starts none of it.

use std::path::Path;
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
    /// Kept for its drop, which ends every watch.
    _watcher: notify::RecommendedWatcher,
}

impl Watched {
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
        let handler = move |event: notify::Result<notify::Event>| {
            match event {
                Ok(event) if !event.need_rescan() => {
                    for change in file_events(&event) {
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
/// once. A `None` in the burst names no path and adds nothing.
fn notification(burst: impl Iterator<Item = Option<FileEvent>>) -> Message {
    let mut changes: Vec<FileEvent> = Vec::new();
    for change in burst.flatten() {
        if !changes.contains(&change) {
            changes.push(change);
        }
    }
    let params = DidChangeWatchedFilesParams { changes };
    Message::Notification(Notification::new(
        DidChangeWatchedFiles::METHOD.to_owned(),
        params,
    ))
}

/// The changes one `notify` event reports, one per path that matches the
/// four watched globs. A rename's old name is a deletion and its new name a
/// creation.
fn file_events(event: &notify::Event) -> Vec<FileEvent> {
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
        .filter(|(_, path)| watched(path))
        .filter_map(|(at, path)| {
            let typ = *kinds.get(at).or(kinds.last())?;
            Some(FileEvent {
                uri: uri_of(path)?,
                typ,
            })
        })
        .collect()
}

/// Whether `path` matches one of the four globs a client is asked to watch:
/// `**/*.nvs`, `**/package.toml`, `**/nvs.toml` and
/// `**/.novis/completion/**/*.json`.
fn watched(path: &Path) -> bool {
    let named = |name: &str| path.file_name().is_some_and(|file| file == name);
    let extension = |wanted: &str| path.extension().is_some_and(|ext| ext == wanted);
    if extension("nvs") || named("package.toml") || named("nvs.toml") {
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
    fn the_four_globs_are_the_paths_that_count() {
        assert!(watched(Path::new("/w/src/Shop.nvs")));
        assert!(watched(Path::new("/w/package.toml")));
        assert!(watched(Path::new("/w/app/nvs.toml")));
        assert!(watched(Path::new("/w/.novis/completion/routes/a.json")));
        assert!(!watched(Path::new("/w/data/a.json")));
        assert!(!watched(Path::new("/w/README.md")));
    }
}
