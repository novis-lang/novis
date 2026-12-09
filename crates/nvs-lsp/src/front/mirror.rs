//! What `nvs lsp`'s front keeps so that a replacement child starts where the
//! ended one was (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`).
//!
//! It is what the editor sent that is not on disk: the `initialize` request,
//! the `initialized` notification, the last configuration, the workspace
//! folders added and removed since `initialize` (a set, so a folder added and
//! removed again keeps nothing), and the text of every open document. A child
//! reads every file and its records from disk itself. [`Mirror::replay`] gives
//! the messages a replacement child is sent, in the order the editor sent
//! their originals.
//!
//! It also keeps two things a child sent the editor: the registrations the
//! editor accepted, so a replacement's repeated registration is answered by the
//! front, and the progress tokens a child began and has not ended, so the front
//! can end them for a child that ended first.
//!
//! An open document's `didChange` is applied with [`crate::document::splice`],
//! the function the child's store applies it with, in the position encoding the
//! first child's `initialize` answer named (`rule:ide/positions-have-one-home`).
//!
//! **What it costs:** the text of the open documents a second time, the saved
//! start messages and the registration ids. All of it is O(open documents), and
//! none of it grows with the work a child does.

use std::collections::{BTreeMap, HashMap, HashSet};

use nvs_diagnostics::PositionEncoding;
use serde::Deserialize;
use serde_json::{Value, json};

use super::wire::{Header, Id, Kind};

/// The method names the mirror reads.
const INITIALIZE: &str = "initialize";
const INITIALIZED: &str = "initialized";
const CONFIGURATION: &str = "workspace/didChangeConfiguration";
const FOLDERS: &str = "workspace/didChangeWorkspaceFolders";
const OPEN: &str = "textDocument/didOpen";
const CHANGE: &str = "textDocument/didChange";
const CLOSE: &str = "textDocument/didClose";
const REGISTER: &str = "client/registerCapability";
const UNREGISTER: &str = "client/unregisterCapability";
const PROGRESS: &str = "$/progress";

/// The state the front replays to a replacement child.
#[derive(Debug)]
pub(crate) struct Mirror {
    /// The editor's `initialize` request: its id and its bytes.
    initialize: Option<(Id, Vec<u8>)>,
    /// The editor's `initialized` notification.
    initialized: Option<Vec<u8>>,
    /// The last `workspace/didChangeConfiguration`.
    configuration: Option<Vec<u8>>,
    /// The workspace folders the editor added since `initialize`, by URI,
    /// with each one's name.
    added: BTreeMap<String, String>,
    /// The folders of `initialize` the editor removed since, by URI, with
    /// each one's name.
    removed: BTreeMap<String, String>,
    /// Every open document, by URI.
    documents: BTreeMap<String, Open>,
    /// The encoding of every position, from the first `initialize` answer.
    encoding: PositionEncoding,
    /// Which refresh requests the editor declared it supports.
    refresh: Refresh,
    /// Whether the editor's `initialize` asked for `count.work`, so the front
    /// logs its own live heap after each replacement.
    counting: bool,
    /// The registration ids the editor accepted.
    accepted: HashSet<String>,
    /// The registration ids of each `client/registerCapability` the editor has
    /// not answered yet, by the request's id.
    registering: HashMap<Id, Vec<String>>,
    /// The progress tokens the running child began and has not ended.
    progress: HashSet<Id>,
}

/// One open document as the editor last sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Open {
    /// The language id from `didOpen`.
    pub(crate) language: String,
    /// The version of the last change.
    pub(crate) version: i32,
    /// The whole text.
    pub(crate) text: String,
}

/// The refresh requests an editor declared in its capabilities.
#[derive(Debug, Default, Clone, Copy)]
struct Refresh {
    semantic_tokens: bool,
    inlay_hints: bool,
    code_lens: bool,
}

/// What the front does with a child's `client/registerCapability`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Registration {
    /// The editor accepted every id it names already, so the front answers it.
    Answer,
    /// It goes to the editor.
    Forward,
}

#[derive(Deserialize)]
struct Envelope<T> {
    params: T,
}

#[derive(Deserialize)]
struct OpenParams {
    #[serde(rename = "textDocument")]
    document: OpenDocument,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenDocument {
    uri: String,
    language_id: String,
    version: i32,
    text: String,
}

#[derive(Deserialize)]
struct ChangeParams {
    #[serde(rename = "textDocument")]
    document: Versioned,
    #[serde(rename = "contentChanges")]
    changes: Vec<ContentChange>,
}

#[derive(Deserialize)]
struct Versioned {
    uri: String,
    version: i32,
}

#[derive(Deserialize)]
struct ContentChange {
    #[serde(default)]
    range: Option<lsp_types::Range>,
    text: String,
}

#[derive(Deserialize)]
struct CloseParams {
    #[serde(rename = "textDocument")]
    document: Identified,
}

#[derive(Deserialize)]
struct Identified {
    uri: String,
}

#[derive(Deserialize)]
struct FoldersParams {
    event: FoldersEvent,
}

#[derive(Deserialize)]
struct FoldersEvent {
    #[serde(default)]
    added: Vec<Folder>,
    #[serde(default)]
    removed: Vec<Folder>,
}

#[derive(Deserialize)]
struct Folder {
    uri: String,
    name: String,
}

#[derive(Deserialize)]
struct RegisterParams {
    registrations: Vec<Registered>,
}

#[derive(Deserialize)]
struct UnregisterParams {
    #[serde(rename = "unregisterations", alias = "unregistrations")]
    unregistrations: Vec<Registered>,
}

#[derive(Deserialize)]
struct Registered {
    id: String,
}

impl Default for Mirror {
    fn default() -> Self {
        Self {
            initialize: None,
            initialized: None,
            configuration: None,
            added: BTreeMap::new(),
            removed: BTreeMap::new(),
            documents: BTreeMap::new(),
            encoding: PositionEncoding::Utf16,
            refresh: Refresh::default(),
            counting: false,
            accepted: HashSet::new(),
            registering: HashMap::new(),
            progress: HashSet::new(),
        }
    }
}

impl Mirror {
    /// Keeps what the editor's message `body` changes. A response answers a
    /// registration when it names one.
    pub(crate) fn editor_sent(&mut self, header: &Header<'_>, body: &[u8]) {
        match header.kind() {
            Kind::Response => {
                let Some(id) = &header.id else { return };
                if let Some(ids) = self.registering.remove(id)
                    && !header.failed
                {
                    self.accepted.extend(ids);
                }
            }
            Kind::Request if header.is(INITIALIZE) => {
                if let Some(id) = &header.id {
                    self.initialize = Some((id.clone(), body.to_vec()));
                    (self.refresh, self.counting) = start_of(body);
                }
            }
            Kind::Request => {}
            Kind::Notification => match header.method.as_deref().unwrap_or_default() {
                INITIALIZED => self.initialized = Some(body.to_vec()),
                CONFIGURATION => self.configuration = Some(body.to_vec()),
                FOLDERS => {
                    if let Ok(folders) = serde_json::from_slice::<Envelope<FoldersParams>>(body) {
                        self.folders(folders.params.event);
                    }
                }
                OPEN => {
                    if let Ok(open) = serde_json::from_slice::<Envelope<OpenParams>>(body) {
                        let document = open.params.document;
                        self.documents.insert(
                            document.uri,
                            Open {
                                language: document.language_id,
                                version: document.version,
                                text: document.text,
                            },
                        );
                    }
                }
                CHANGE => {
                    if let Ok(change) = serde_json::from_slice::<Envelope<ChangeParams>>(body) {
                        self.change(change.params);
                    }
                }
                CLOSE => {
                    if let Ok(close) = serde_json::from_slice::<Envelope<CloseParams>>(body) {
                        self.documents.remove(&close.params.document.uri);
                    }
                }
                _ => {}
            },
        }
    }

    /// Applies one change of the workspace folders to the set kept since
    /// `initialize`. A folder added and then removed leaves nothing.
    fn folders(&mut self, event: FoldersEvent) {
        for folder in event.removed {
            if self.added.remove(&folder.uri).is_none() {
                self.removed.insert(folder.uri, folder.name);
            }
        }
        for folder in event.added {
            if self.removed.remove(&folder.uri).is_none() {
                self.added.insert(folder.uri, folder.name);
            }
        }
    }

    /// Applies one `didChange` to the document it names, as the child's store
    /// applies it.
    fn change(&mut self, params: ChangeParams) {
        let Some(open) = self.documents.get_mut(&params.document.uri) else {
            return;
        };
        for change in params.changes {
            match change.range {
                Some(range) => {
                    crate::document::splice(&mut open.text, range, &change.text, self.encoding);
                }
                None => open.text = change.text,
            }
        }
        open.version = params.document.version;
    }

    /// The id of the editor's `initialize` request, once it has sent one.
    pub(crate) fn initialize_id(&self) -> Option<&Id> {
        self.initialize.as_ref().map(|(id, _)| id)
    }

    /// Whether the editor's `initialize` asked for `count.work`.
    pub(crate) fn counting(&self) -> bool {
        self.counting
    }

    /// Reads the position encoding from the first child's answer to
    /// `initialize`. A server that names none counts in UTF-16.
    pub(crate) fn initialize_answered(&mut self, body: &[u8]) {
        let encoding = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|answer| {
                answer
                    .pointer("/result/capabilities/positionEncoding")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        self.encoding = match encoding.as_deref() {
            Some("utf-8") => PositionEncoding::Utf8,
            Some("utf-32") => PositionEncoding::Utf32,
            _ => PositionEncoding::Utf16,
        };
    }

    /// Keeps what the running child's message changes, and says what the front
    /// does with a registration.
    pub(crate) fn child_sent(&mut self, header: &Header<'_>, body: &[u8]) -> Registration {
        if let Some((token, kind)) = &header.progress {
            match kind.as_deref() {
                Some("begin") => {
                    self.progress.insert(token.clone());
                }
                Some("end") => {
                    self.progress.remove(token);
                }
                _ => {}
            }
            return Registration::Forward;
        }
        if header.kind() != Kind::Request {
            return Registration::Forward;
        }
        if header.is(REGISTER) {
            let Ok(register) = serde_json::from_slice::<Envelope<RegisterParams>>(body) else {
                return Registration::Forward;
            };
            let ids: Vec<String> = register
                .params
                .registrations
                .into_iter()
                .map(|registration| registration.id)
                .collect();
            if !ids.is_empty() && ids.iter().all(|id| self.accepted.contains(id)) {
                return Registration::Answer;
            }
            if let Some(id) = &header.id {
                self.registering.insert(id.clone(), ids);
            }
        } else if header.is(UNREGISTER)
            && let Ok(unregister) = serde_json::from_slice::<Envelope<UnregisterParams>>(body)
        {
            for registration in unregister.params.unregistrations {
                self.accepted.remove(&registration.id);
            }
        }
        Registration::Forward
    }

    /// The `$/progress` `end` of every token the ended child began and did not
    /// end, which the front sends the editor. The set is empty afterwards.
    pub(crate) fn end_progress(&mut self) -> Vec<Vec<u8>> {
        self.progress
            .drain()
            .map(|token| {
                message(&json!({
                    "jsonrpc": "2.0",
                    "method": PROGRESS,
                    "params": { "token": token, "value": { "kind": "end" } },
                }))
            })
            .collect()
    }

    /// The messages a replacement child is sent, in order: `initialize`,
    /// `initialized`, the configuration, one folder change from the folders of
    /// `initialize` to the current ones, and one `didOpen` per open document
    /// with its current version and text.
    pub(crate) fn replay(&self) -> Vec<Vec<u8>> {
        let mut replay = Vec::new();
        replay.extend(self.initialize.iter().map(|(_, body)| body.clone()));
        replay.extend(self.initialized.iter().cloned());
        replay.extend(self.configuration.iter().cloned());
        if !self.added.is_empty() || !self.removed.is_empty() {
            let list = |folders: &BTreeMap<String, String>| -> Vec<Value> {
                folders
                    .iter()
                    .map(|(uri, name)| json!({ "uri": uri, "name": name }))
                    .collect()
            };
            replay.push(message(&json!({
                "jsonrpc": "2.0",
                "method": FOLDERS,
                "params": { "event": {
                    "added": list(&self.added),
                    "removed": list(&self.removed),
                } },
            })));
        }
        for (uri, open) in &self.documents {
            replay.push(message(&json!({
                "jsonrpc": "2.0",
                "method": OPEN,
                "params": { "textDocument": {
                    "uri": uri,
                    "languageId": open.language,
                    "version": open.version,
                    "text": open.text,
                } },
            })));
        }
        replay
    }

    /// The refresh requests the front sends the editor after a replacement,
    /// each only when the editor declared it supports it. Every id names
    /// `generation`, so it never repeats.
    pub(crate) fn refreshes(&self, generation: u64) -> Vec<(Id, Vec<u8>)> {
        [
            (
                self.refresh.semantic_tokens,
                "workspace/semanticTokens/refresh",
            ),
            (self.refresh.inlay_hints, "workspace/inlayHint/refresh"),
            (self.refresh.code_lens, "workspace/codeLens/refresh"),
        ]
        .into_iter()
        .filter(|(supported, _)| *supported)
        .map(|(_, method)| {
            let id = Id::String(format!("nvs/front/{method}/{generation}"));
            let body = message(&json!({ "jsonrpc": "2.0", "id": id, "method": method }));
            (id, body)
        })
        .collect()
    }

    /// The open document at `uri`, as the front holds it.
    #[cfg(test)]
    pub(crate) fn document(&self, uri: &str) -> Option<&Open> {
        self.documents.get(uri)
    }
}

/// Which refresh requests the `initialize` request `body` declares, and
/// whether it asks for `count.work`.
fn start_of(body: &[u8]) -> (Refresh, bool) {
    let Ok(request) = serde_json::from_slice::<Value>(body) else {
        return (Refresh::default(), false);
    };
    let counting = request
        .pointer("/params/initializationOptions/count/work")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let supported = |path: &str| {
        request
            .pointer(&format!(
                "/params/capabilities/workspace/{path}/refreshSupport"
            ))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let refresh = Refresh {
        semantic_tokens: supported("semanticTokens"),
        inlay_hints: supported("inlayHint"),
        code_lens: supported("codeLens"),
    };
    (refresh, counting)
}

/// `value` as the bytes of one message.
pub(crate) fn message(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(mirror: &mut Mirror, value: &Value) {
        let body = message(value);
        let header = Header::of(&body).expect("an object");
        mirror.editor_sent(&header, &body);
    }

    #[test]
    fn an_incremental_change_is_applied_as_the_store_applies_it() {
        let mut mirror = Mirror::default();
        feed(
            &mut mirror,
            &json!({"jsonrpc": "2.0", "method": OPEN, "params": {"textDocument": {
            "uri": "file:///a.nvs", "languageId": "novis", "version": 1, "text": "<?nvs\necho 'é1';\n"}}}),
        );
        feed(
            &mut mirror,
            &json!({"jsonrpc": "2.0", "method": CHANGE, "params": {
            "textDocument": {"uri": "file:///a.nvs", "version": 2},
            "contentChanges": [{"range": {"start": {"line": 1, "character": 7},
                "end": {"line": 1, "character": 8}}, "text": "2"}]}}),
        );
        let open = mirror.document("file:///a.nvs").expect("open");
        assert_eq!(open.text, "<?nvs\necho 'é2';\n");
        assert_eq!(open.version, 2);
        feed(
            &mut mirror,
            &json!({"jsonrpc": "2.0", "method": CLOSE,
            "params": {"textDocument": {"uri": "file:///a.nvs"}}}),
        );
        assert!(mirror.document("file:///a.nvs").is_none());
    }

    #[test]
    fn the_folders_are_the_current_set_whatever_the_changes() {
        let mut mirror = Mirror::default();
        let change = |added: &[&str], removed: &[&str]| {
            let list = |uris: &[&str]| -> Vec<Value> {
                uris.iter()
                    .map(|uri| json!({ "uri": uri, "name": uri }))
                    .collect()
            };
            json!({"jsonrpc": "2.0", "method": FOLDERS, "params": {"event": {
                "added": list(added), "removed": list(removed)}}})
        };
        for _ in 0..100 {
            feed(&mut mirror, &change(&["file:///b"], &[]));
            feed(&mut mirror, &change(&[], &["file:///b"]));
        }
        assert!(mirror.replay().is_empty(), "added and removed is nothing");
        feed(&mut mirror, &change(&["file:///c"], &["file:///a"]));
        let replay = mirror.replay();
        assert_eq!(replay.len(), 1);
        let sent: Value = serde_json::from_slice(&replay[0]).expect("JSON");
        assert_eq!(sent["params"]["event"]["added"][0]["uri"], "file:///c");
        assert_eq!(sent["params"]["event"]["removed"][0]["uri"], "file:///a");
    }
}
