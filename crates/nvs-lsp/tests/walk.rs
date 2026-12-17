//! What each editor request costs the language server, counted at two project
//! sizes and never timed (`rule:ide/the-server-is-synchronous`).
//!
//! The server runs on its own thread, over an in-memory connection, with
//! `count.work` on, so it logs one `message work:` line per message
//! (`nvs_lsp::counting`). [`Client`] speaks the protocol as an editor does: it
//! answers every request the server sends, waits for the indexing run's `end`
//! before it asks anything, and reads the line of each request once the request
//! is answered. Nothing here waits on time.
//!
//! The tree is generated ([`tree`]), under neutral names, at 20 and at 160
//! files. Every file but the program's entry is a class of `Framework`, and the
//! open file, `src/Part1.nvs`, has the same text and reads the same files at
//! both sizes. So a request that reads only what it needs does the same work at
//! both sizes, and a count that differs names a request that reads the
//! project. The two sizes are small because a count is exact at any size.
//!
//! The tests of the later stages of `editor-at-speed` are here and ignored
//! until their stage, each naming it.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::{InitializeParams, Uri, WorkspaceFolder};
use nvs_test::temp::TempDir;
use serde_json::{Value, json};

/// The open file's class. It reads `Base` and `Helper`, and nothing else, at
/// every size.
fn part(n: usize) -> String {
    let uses = if n < 3 {
        "        Helper $helper = new Helper();\n        return $helper->twice($n) + 1;\n"
            .to_owned()
    } else {
        format!("        return $n + {n};\n")
    };
    format!(
        "<?nvs\nnamespace Framework;\n\nclass Part{n} extends Base\n{{\n    \
         public function value(int $n): int\n    {{\n{uses}    }}\n\n    \
         public function label(): string\n    {{\n        return $this->name();\n    }}\n}}\n"
    )
}

const BASE: &str = "<?nvs\nnamespace Framework;\n\nclass Base\n{\n    \
    public function name(): string\n    {\n        return 'base';\n    }\n}\n";

const HELPER: &str = "<?nvs\nnamespace Framework;\n\nclass Helper\n{\n    \
    public function twice(int $n): int\n    {\n        return $n * 2;\n    }\n}\n";

const ENTRY: &str = "<?nvs\nautoload('../src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Framework\\Part1;\n\n\
    Part1 $part = new Part1();\necho $part->value(3), \"\\n\";\n";

/// A tree of `files` files: the program's entry `public/index.nvs`, which
/// autoloads `Framework` from `src/`, and `Base`, `Helper` and `Part0` to
/// `Part<files - 4>` there. Only `Part0` to `Part2` call `Helper::twice`.
fn tree(files: usize) -> TempDir {
    assert!(
        files >= 6,
        "the tree needs its entry, Base, Helper and three parts"
    );
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-walk-{files}")));
    dir.write("public/index.nvs", ENTRY);
    dir.write("src/Base.nvs", BASE);
    dir.write("src/Helper.nvs", HELPER);
    for n in 0..files - 3 {
        dir.write(&format!("src/Part{n}.nvs"), &part(n));
    }
    dir
}

/// The counts of one message, as the server logged them after `; `: the
/// index's part and the thread's.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Counts(String);

impl Counts {
    /// The value of `name=` in the `part` part, `index` or `thread`.
    fn get(&self, part: &str, name: &str) -> u64 {
        let section = self
            .0
            .split("; ")
            .find_map(|section| section.strip_prefix(&format!("{part} ")))
            .unwrap_or_else(|| panic!("no `{part}` part in `{}`", self.0));
        section
            .split(' ')
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("no `{name}=` in the `{part}` part of `{}`", self.0))
    }

    /// The files checked, by the index and by this thread together.
    fn checked(&self) -> u64 {
        self.get("index", "checked") + self.get("thread", "checked")
    }
}

/// An editor's side of the connection to a server on its own thread.
struct Client {
    connection: Connection,
    server: Option<JoinHandle<()>>,
    next: i32,
    /// Every message the server sent that is not a response, in order.
    seen: Vec<Message>,
}

impl Client {
    /// Starts a server on `root` with `count.work` on and a debounce of zero,
    /// and waits for its indexing run to end, so the tree is settled.
    fn start(root: &Path) -> Self {
        Self::start_on(root, Connection::memory())
    }

    /// [`Self::start`], with a client that registers watched files, as VS Code
    /// does. The server then starts no watcher of its own, and a change on
    /// disk reaches it only as the test sends it.
    fn start_watching(root: &Path) -> Self {
        Self::start_with(
            root,
            Connection::memory(),
            json!({
                "window": { "workDoneProgress": true },
                "workspace": {
                    "codeLens": { "refreshSupport": true },
                    "didChangeWatchedFiles": {
                        "dynamicRegistration": true,
                        "relativePatternSupport": true,
                    },
                },
            }),
        )
    }

    /// [`Self::start`], with a server that waits at each message it sends
    /// until the client reads it. While the client reads nothing, every
    /// message it sends is queued before the server takes the next one.
    fn start_gated(root: &Path) -> Self {
        let (to_server, server_reads) = crossbeam_channel::unbounded();
        let (to_client, client_reads) = crossbeam_channel::bounded(0);
        let server = Connection {
            sender: to_client,
            receiver: server_reads,
        };
        let client = Connection {
            sender: to_server,
            receiver: client_reads,
        };
        Self::start_on(root, (server, client))
    }

    fn start_on(root: &Path, connections: (Connection, Connection)) -> Self {
        Self::start_with(
            root,
            connections,
            json!({
                "window": { "workDoneProgress": true },
                "workspace": { "codeLens": { "refreshSupport": true } },
            }),
        )
    }

    fn start_with(
        root: &Path,
        (server, connection): (Connection, Connection),
        capabilities: Value,
    ) -> Self {
        let server = std::thread::spawn(move || {
            nvs_lsp::serve(&server).expect("the server served without a protocol error");
        });
        let mut client = Self {
            connection,
            server: Some(server),
            next: 1,
            seen: Vec::new(),
        };
        let params = InitializeParams {
            workspace_folders: Some(vec![WorkspaceFolder {
                uri: nvs_lsp::uri_of(root).expect("a scratch path is UTF-8"),
                name: "walk".to_owned(),
            }]),
            initialization_options: Some(json!({
                "check": { "scope": "workspace" },
                "lsp": { "debounce": 0 },
                "count": { "work": true },
            })),
            capabilities: serde_json::from_value(capabilities).expect("the protocol's own shape"),
            ..InitializeParams::default()
        };
        client.call(
            "initialize",
            serde_json::to_value(params).expect("params serialise"),
        );
        client.notify("initialized", json!({}));
        client.wait_for(|message| progress(message) == Some("end"));
        client
    }

    fn send(&self, message: Message) {
        self.connection
            .sender
            .send(message)
            .expect("the server is reading");
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(Message::Notification(Notification::new(
            method.to_owned(),
            params,
        )));
    }

    /// Sends a request and returns its id, without waiting for the answer.
    fn ask(&mut self, method: &str, params: Value) -> RequestId {
        self.next += 1;
        let id = RequestId::from(self.next);
        self.send(Message::Request(Request::new(
            id.clone(),
            method.to_owned(),
            params,
        )));
        id
    }

    /// The next message from the server. A request from it is answered with
    /// `null`, as an editor that accepts it does, and kept in [`Self::seen`].
    fn receive(&mut self) -> Message {
        let message = self
            .connection
            .receiver
            .recv()
            .expect("the server is still writing");
        if let Message::Request(request) = &message {
            self.send(Message::Response(Response::new_ok(
                request.id.clone(),
                Value::Null,
            )));
        }
        if !matches!(message, Message::Response(_)) {
            self.seen.push(message.clone());
        }
        message
    }

    /// Reads messages until one satisfies `done`, and returns it.
    fn wait_for(&mut self, mut done: impl FnMut(&Message) -> bool) -> Message {
        loop {
            let message = self.receive();
            if done(&message) {
                return message;
            }
        }
    }

    /// The answer to the request `id`.
    fn answer(&mut self, id: &RequestId) -> Response {
        match self.wait_for(|message| matches!(message, Message::Response(r) if r.id == *id)) {
            Message::Response(response) => response,
            _ => unreachable!("wait_for returned a response"),
        }
    }

    /// Sends a request and waits for its answer.
    fn call(&mut self, method: &str, params: Value) -> Response {
        let id = self.ask(method, params);
        self.answer(&id)
    }

    /// The counts of the last message named `method`, which the server logs
    /// once it takes the next message. A cheap request is sent to be that next
    /// message, and is answered.
    fn counts_of(&mut self, method: &str) -> Counts {
        let marker = self.ask(
            "textDocument/foldingRange",
            json!({ "textDocument": { "uri": "file:///never-opened.nvs" } }),
        );
        let prefix = format!("{}{method}; ", nvs_lsp::counting::PREFIX);
        let mut found = None;
        loop {
            let message = self.receive();
            if let Some(rest) = log_line(&message).and_then(|line| line.strip_prefix(&prefix)) {
                found = Some(Counts(rest.to_owned()));
            }
            if matches!(&message, Message::Response(r) if r.id == marker) {
                break;
            }
        }
        found.unwrap_or_else(|| panic!("the server logged no work for `{method}`"))
    }

    /// Asks every request back to back, then the marker of [`Self::counts_of`], and returns
    /// each request's counts in order. The server takes a queued message before it does idle
    /// work, so no idle settle runs between two of them, and each count is the same on every
    /// run.
    fn measure_all(&mut self, requests: Vec<(&str, Value)>) -> Vec<(String, Counts)> {
        for (method, params) in &requests {
            self.ask(method, params.clone());
        }
        let marker = self.ask(
            "textDocument/foldingRange",
            json!({ "textDocument": { "uri": "file:///never-opened.nvs" } }),
        );
        let mut lines = Vec::new();
        loop {
            let message = self.receive();
            if let Some(line) =
                log_line(&message).and_then(|line| line.strip_prefix(nvs_lsp::counting::PREFIX))
            {
                lines.push(line.to_owned());
            }
            if matches!(&message, Message::Response(r) if r.id == marker) {
                break;
            }
        }
        requests
            .iter()
            .map(|(method, _)| {
                let prefix = format!("{method}; ");
                let counts = lines
                    .iter()
                    .find_map(|line| line.strip_prefix(&prefix))
                    .unwrap_or_else(|| panic!("the server logged no work for `{method}`"));
                ((*method).to_owned(), Counts(counts.to_owned()))
            })
            .collect()
    }

    /// Asks `method` and returns its answer and its counts.
    fn measure(&mut self, method: &str, params: Value) -> (Response, Counts) {
        let answer = self.call(method, params);
        let counts = self.counts_of(method);
        (answer, counts)
    }

    /// Opens `path` with `text` and waits for its diagnostics.
    fn open(&mut self, path: &Path, text: &str) -> Counts {
        let uri = uri(path);
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": "nvs", "version": 1, "text": text,
            } }),
        );
        self.wait_for(|message| published(message) == Some(uri.as_str().to_owned()));
        self.counts_of("textDocument/didOpen")
    }

    /// Closes `path` and waits for the diagnostics that clear it.
    fn close(&mut self, path: &Path) -> Counts {
        let uri = uri(path);
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
        self.wait_for(|message| published(message) == Some(uri.as_str().to_owned()));
        self.counts_of("textDocument/didClose")
    }

    /// Sends one full-text change of `path`.
    fn change(&self, path: &Path, version: i32, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri(path), "version": version },
                "contentChanges": [{ "text": text }],
            }),
        );
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let id = self.ask("shutdown", Value::Null);
        self.answer(&id);
        self.notify("exit", Value::Null);
        if let Some(server) = self.server.take() {
            server.join().expect("the server thread ended cleanly");
        }
    }
}

fn uri(path: &Path) -> Uri {
    nvs_lsp::uri_of(path).expect("a scratch path is UTF-8")
}

/// The `kind` of a `$/progress` notification.
fn progress(message: &Message) -> Option<&str> {
    match message {
        Message::Notification(n) if n.method == "$/progress" => n.params["value"]["kind"].as_str(),
        _ => None,
    }
}

/// The URI a `publishDiagnostics` is about.
fn published(message: &Message) -> Option<String> {
    match message {
        Message::Notification(n) if n.method == "textDocument/publishDiagnostics" => {
            n.params["uri"].as_str().map(str::to_owned)
        }
        _ => None,
    }
}

/// The text of a `window/logMessage`.
fn log_line(message: &Message) -> Option<&str> {
    match message {
        Message::Notification(n) if n.method == "window/logMessage" => n.params["message"].as_str(),
        _ => None,
    }
}

/// The position of the `nth` character after the first `needle` in `text`,
/// which is ASCII, so a byte is a UTF-16 unit.
fn at(text: &str, needle: &str, after: usize) -> Value {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` in the text"))
        + after;
    position(text, offset)
}

/// A settled tree of `files` files with `src/Part1.nvs` open.
fn settled(files: usize) -> (TempDir, Client, PathBuf, String) {
    let dir = tree(files);
    let mut client = Client::start(dir.root());
    let path = dir.root().join("src/Part1.nvs");
    let text = part(1);
    client.open(&path, &text);
    (dir, client, path, text)
}

/// Every interactive request of `rule:ide/the-server-is-synchronous`, at the
/// open file, with its counts, in order.
fn interactive(client: &mut Client, path: &Path, text: &str) -> Vec<(String, Counts)> {
    let document = json!({ "uri": uri(path) });
    let twice = at(text, "twice(", 1);
    let whole = json!({ "start": { "line": 0, "character": 0 }, "end": at(text, "}\n}\n", 3) });
    let requests = [
        (
            "textDocument/hover",
            json!({ "textDocument": document, "position": twice }),
        ),
        (
            "textDocument/completion",
            json!({ "textDocument": document, "position": at(text, "$helper->", 9) }),
        ),
        (
            "textDocument/signatureHelp",
            json!({ "textDocument": document, "position": at(text, "twice(", 6) }),
        ),
        (
            "textDocument/definition",
            json!({ "textDocument": document, "position": twice }),
        ),
        (
            "textDocument/typeDefinition",
            json!({ "textDocument": document, "position": twice }),
        ),
        (
            "textDocument/documentHighlight",
            json!({ "textDocument": document, "position": twice }),
        ),
        (
            "textDocument/documentSymbol",
            json!({ "textDocument": document }),
        ),
        (
            "textDocument/codeAction",
            json!({ "textDocument": document, "range": whole, "context": { "diagnostics": [] } }),
        ),
        ("textDocument/codeLens", json!({ "textDocument": document })),
        (
            "textDocument/inlayHint",
            json!({ "textDocument": document, "range": whole }),
        ),
        (
            "textDocument/semanticTokens/full",
            json!({ "textDocument": document }),
        ),
        (
            "textDocument/semanticTokens/range",
            json!({ "textDocument": document, "range": whole }),
        ),
        (
            "textDocument/semanticTokens/full/delta",
            json!({ "textDocument": document, "previousResultId": "0" }),
        ),
        (
            "textDocument/foldingRange",
            json!({ "textDocument": document }),
        ),
        (
            "textDocument/selectionRange",
            json!({ "textDocument": document, "positions": [twice] }),
        ),
        (
            "textDocument/documentLink",
            json!({ "textDocument": document }),
        ),
        (
            "textDocument/prepareRename",
            json!({ "textDocument": document, "position": twice }),
        ),
        ("nvs/redactions", json!({ "textDocument": document })),
        ("nvs/regions", json!({ "textDocument": document })),
    ];
    requests
        .into_iter()
        .map(|(method, params)| {
            let (_, counts) = client.measure(method, params);
            (method.to_owned(), counts)
        })
        .collect()
}

// covers: tools:editor/nvs-lsp
#[test]
fn every_interactive_request_on_a_settled_tree_does_the_same_work_at_every_project_size() {
    let small = {
        let (_dir, mut client, path, text) = settled(20);
        interactive(&mut client, &path, &text)
    };
    let large = {
        let (_dir, mut client, path, text) = settled(160);
        interactive(&mut client, &path, &text)
    };
    let differ: Vec<String> = small
        .iter()
        .zip(&large)
        .filter(|((_, at_20), (_, at_160))| at_20 != at_160)
        .map(|((method, at_20), (_, at_160))| {
            format!(
                "{method}\n    at 20:  {}\n    at 160: {}",
                at_20.0, at_160.0
            )
        })
        .collect();
    assert!(
        differ.is_empty(),
        "these requests do more work at 160 files than at 20:\n{}",
        differ.join("\n")
    );
}

/// A body edit of an error-free open file lowers its program to find the
/// copy and form warnings, and the message's line counts those files as
/// `lowered`. The file is a program of its own beside the tree, because a file
/// of the tree is checked alone and its program is not lowered. It is one file
/// at every size, so the count is `1` at 20 and at 160 files.
// covers: tools:editor/nvs-lsp
#[test]
fn an_edit_counts_the_files_its_warnings_lower() {
    const ALONE: &str = "<?nvs\nint $n = 2;\necho $n * 2, \"\\n\";\n";
    for files in [20, 160] {
        let (dir, mut client, _, _) = settled(files);
        let path = dir.root().join("alone.nvs");
        dir.write("alone.nvs", ALONE);
        client.open(&path, ALONE);
        let uri = uri(&path);
        client.change(&path, 2, &ALONE.replace("= 2;", "= 3;"));
        client.wait_for(|message| match message {
            Message::Notification(n) if n.method == "textDocument/publishDiagnostics" => {
                n.params["uri"].as_str() == Some(uri.as_str()) && n.params["version"] == json!(2)
            }
            _ => false,
        });
        let counts = client.counts_of("textDocument/didChange");
        assert_eq!(
            counts.get("thread", "lowered"),
            1,
            "an edit of an error-free file lowers its one file at {files} files: {}",
            counts.0
        );
    }
}

/// The workers check the tree in sessions of their own, freed once the queue
/// is empty, so the server's thread has not checked the file the first time it
/// is opened. That first open checks the file alone, the same at every size.
/// Once the server's session has it, opening it again checks nothing.
// covers: tools:editor/nvs-lsp
#[test]
fn opening_a_file_of_a_settled_tree_checks_nothing() {
    let mut first_opens = Vec::new();
    for files in [20, 160] {
        let dir = tree(files);
        let mut client = Client::start(dir.root());
        let path = dir.root().join("src/Part1.nvs");
        first_opens.push(client.open(&path, &part(1)).0);
        client.close(&path);
        let begun = client.seen.len();
        let counts = client.open(&path, &part(1));
        assert_eq!(
            counts.checked(),
            0,
            "opening an unchanged file of a settled tree of {files} files checks nothing: {}",
            counts.0
        );
        assert!(
            !client.seen[begun..]
                .iter()
                .any(|message| progress(message) == Some("begin")),
            "opening an unchanged file of {files} files queues no index work"
        );
    }
    assert_eq!(
        first_opens[0], first_opens[1],
        "the first open of a file does the same work at 20 and at 160 files"
    );
}

/// A watcher may report a write made before the index read the file: FSEvents
/// reports writes made just before the watch started. The event is sent here
/// for every file of a settled tree, right before an open, as a loaded macOS
/// runner delivered it. No file changed, so no index work is queued, and the
/// open does the work it does with no event before it.
// covers: tools:editor/nvs-lsp
#[test]
fn a_watch_event_for_files_nobody_wrote_queues_no_index_work() {
    const FILES: usize = 20;
    let path_in = |dir: &TempDir| dir.root().join("src/Part1.nvs");
    let plain = {
        let dir = tree(FILES);
        let mut client = Client::start(dir.root());
        client.open(&path_in(&dir), &part(1))
    };
    let dir = tree(FILES);
    let mut client = Client::start(dir.root());
    let begun = client.seen.len();
    let names = ["public/index.nvs", "src/Base.nvs", "src/Helper.nvs"]
        .map(str::to_owned)
        .into_iter()
        .chain((0..FILES - 3).map(|n| format!("src/Part{n}.nvs")));
    let changes: Vec<Value> = names
        .map(|name| json!({ "uri": uri(&dir.root().join(name)), "type": 2 }))
        .collect();
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": changes }),
    );
    let after_event = client.open(&path_in(&dir), &part(1));
    assert!(
        !client.seen[begun..]
            .iter()
            .any(|message| progress(message) == Some("begin")),
        "a watch event for files nobody wrote queues no index work"
    );
    assert_eq!(
        after_event, plain,
        "an open after a watch event for unchanged files does the work of a plain open"
    );
}

/// The error code a response carries, and `None` for a result.
fn error_code(response: &Response) -> Option<i32> {
    response
        .response_result
        .as_ref()
        .err()
        .map(|error| error.code)
}

/// The list a response's result is, and empty for anything else.
fn listed(response: &Response) -> Vec<Value> {
    response
        .response_result
        .as_ref()
        .ok()
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// A response's result, and `null` for an error.
fn result(response: Response) -> Value {
    response.response_result.unwrap_or(Value::Null)
}

/// A surface edit of `Base`: one more public method. Every part reads `Base`,
/// so it queues every part's entry.
fn base_with_one_more_method() -> String {
    BASE.replace(
        "}\n}\n",
        "}\n\n    public function extra(): int\n    {\n        return 1;\n    }\n}\n",
    )
}

/// A surface edit of the open `Base` queues every part, and a references
/// request settles that queue. A second edit sent right behind the request
/// stops it, at its first stop point or before it starts.
// covers: tools:editor/nvs-lsp
#[test]
fn a_newer_edit_stops_a_running_request_with_content_modified() {
    let dir = tree(160);
    let mut client = Client::start(dir.root());
    let base = dir.root().join("src/Base.nvs");
    client.open(&base, BASE);
    client.change(&base, 2, &base_with_one_more_method());
    let id = client.ask(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri(&base) },
            "position": at(BASE, "name(", 1),
            "context": { "includeDeclaration": true },
        }),
    );
    client.change(&base, 3, BASE);
    let answer = client.answer(&id);
    assert_eq!(
        error_code(&answer),
        Some(ErrorCode::ContentModified as i32),
        "a request that read a document edited after it started stops: {answer:?}"
    );
    let counts = client.counts_of("textDocument/references");
    assert!(
        counts.checked() < 157,
        "a stopped request stops before it checks every part: {}",
        counts.0
    );
}

/// A cancel sent right after a long request stops it, whether the server has
/// started it or not, and the request does less work than a whole answer.
// covers: tools:editor/nvs-lsp
#[test]
fn a_cancel_stops_a_running_request() {
    let dir = tree(160);
    let mut client = Client::start(dir.root());
    let base = dir.root().join("src/Base.nvs");
    client.open(&base, BASE);
    client.change(&base, 2, &base_with_one_more_method());
    let params = json!({
        "textDocument": { "uri": uri(&base) },
        "position": at(BASE, "name(", 1),
        "context": { "includeDeclaration": true },
    });
    let id = client.ask("textDocument/references", params);
    client.notify("$/cancelRequest", json!({ "id": client.next }));
    let answer = client.answer(&id);
    assert_eq!(
        error_code(&answer),
        Some(ErrorCode::RequestCanceled as i32),
        "a cancelled request is answered RequestCancelled: {answer:?}"
    );
    let counts = client.counts_of("textDocument/references");
    assert!(
        counts.checked() < 157,
        "a cancelled request stops before it checks every part: {}",
        counts.0
    );
}

/// Two edits of the open file, the second queued before the server takes the
/// first. Only the newest version is published, and the two edits together
/// check the open file no more than twice.
///
/// The server waits at the open's diagnostics until the client reads them, and
/// the client sends both edits before it reads anything. So the second edit is
/// queued when the first one is taken, on every machine and under any load.
// covers: tools:editor/nvs-lsp
#[test]
fn a_newer_edit_stops_the_open_files_check() {
    let dir = tree(20);
    let mut client = Client::start_gated(dir.root());
    let path = dir.root().join("src/Part1.nvs");
    let text = part(1);
    let uri = uri(&path);
    let begun = client.seen.len();
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": {
            "uri": uri, "languageId": "nvs", "version": 1, "text": text,
        } }),
    );
    client.change(&path, 2, &text.replace("+ 1;", "+ 2;"));
    client.change(&path, 3, &text.replace("+ 1;", "+ 3;"));
    client.wait_for(|message| match message {
        Message::Notification(n) if n.method == "textDocument/publishDiagnostics" => {
            n.params["uri"].as_str() == Some(uri.as_str()) && n.params["version"] == json!(3)
        }
        _ => false,
    });
    let versions: Vec<Value> = client.seen[begun..]
        .iter()
        .filter(|message| published(message).as_deref() == Some(uri.as_str()))
        .filter_map(|message| match message {
            Message::Notification(n) => Some(n.params["version"].clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        versions,
        [json!(1), json!(3)],
        "the open and the newest edit are published, and the older edit is not"
    );
    // The first edit's line is logged when the second is taken, so it is
    // among the messages already seen. The second's is logged at the next
    // message, which `counts_of` sends.
    let prefix = format!("{}textDocument/didChange; ", nvs_lsp::counting::PREFIX);
    let first = client.seen[begun..]
        .iter()
        .find_map(|message| log_line(message).and_then(|line| line.strip_prefix(&prefix)))
        .map(|rest| Counts(rest.to_owned()))
        .expect("the server logged the first edit's work");
    let second = client.counts_of("textDocument/didChange");
    assert!(
        first.checked() + second.checked() <= 2,
        "the two edits checked the open file no more than twice:\n    first:  {}\n    second: {}",
        first.0,
        second.0
    );
}

/// The uses of `Helper::twice` after a surface edit of `Base` queued every
/// part: three parts name it, and the request checks no other file.
// covers: tools:editor/nvs-lsp
#[test]
fn references_check_only_the_files_that_name_the_symbol() {
    let dir = tree(160);
    let mut client = Client::start(dir.root());
    let helper = dir.root().join("src/Helper.nvs");
    let base = dir.root().join("src/Base.nvs");
    client.open(&helper, HELPER);
    client.open(&base, BASE);
    client.change(&base, 2, &base_with_one_more_method());
    let (answer, counts) = client.measure(
        "textDocument/references",
        json!({
            "textDocument": { "uri": uri(&helper) },
            "position": at(HELPER, "twice(", 1),
            "context": { "includeDeclaration": false },
        }),
    );
    let found = listed(&answer).len();
    assert_eq!(found, 3, "Part0 to Part2 call `twice`: {answer:?}");
    // The request first runs the edit's own check of `Base`, because an answer
    // is about the buffers as they stand, and then checks the three parts. The
    // `thread` part repeats what the index checked on this thread.
    assert!(
        counts.get("index", "checked") <= 4,
        "references check only the edited file and the files that name the symbol: {}",
        counts.0
    );
}

/// After a surface edit of `Base` queued every part, each request that lists
/// across files does the same work at 20 and at 160 files.
// covers: tools:editor/nvs-lsp
#[test]
fn no_request_waits_for_the_whole_queue() {
    let counts = |files: usize| -> Vec<(String, Counts)> {
        let dir = tree(files);
        // Gated: when the server takes the edit, it logs the last message's work and waits
        // until the client reads that line. The client reads nothing until it has sent every
        // request below, so all of them are queued behind the edit on every run.
        let mut client = Client::start_gated(dir.root());
        let helper = dir.root().join("src/Helper.nvs");
        let base = dir.root().join("src/Base.nvs");
        client.open(&helper, HELPER);
        client.open(&base, BASE);
        client.change(&base, 2, &base_with_one_more_method());
        let document = json!({ "uri": uri(&helper) });
        let twice = at(HELPER, "twice(", 1);
        let class = at(HELPER, "class Helper", 7);
        // Sent back to back with the edit: a request answered alone leaves the server idle,
        // and its workers settle a different part of the queue before the next one on each
        // run.
        client.measure_all(vec![
            (
                "textDocument/references",
                json!({ "textDocument": document, "position": twice,
                        "context": { "includeDeclaration": true } }),
            ),
            (
                "textDocument/implementation",
                json!({ "textDocument": document, "position": twice }),
            ),
            (
                "textDocument/prepareTypeHierarchy",
                json!({ "textDocument": document, "position": class }),
            ),
            (
                "textDocument/prepareCallHierarchy",
                json!({ "textDocument": document, "position": twice }),
            ),
            (
                "textDocument/rename",
                json!({ "textDocument": document, "position": twice, "newName": "double" }),
            ),
        ])
    };
    let small = counts(20);
    let large = counts(160);
    assert_eq!(small, large, "no request waits for the whole queue");
}

#[test]
fn a_request_on_a_settled_tree_stats_no_file() {
    let (_dir, mut client, path, text) = settled(20);
    let touched: Vec<String> = interactive(&mut client, &path, &text)
        .into_iter()
        .filter(|(_, counts)| {
            (
                counts.get("thread", "resolved"),
                counts.get("thread", "read"),
            ) != (0, 0)
        })
        .map(|(method, counts)| format!("`{method}`: {}", counts.0))
        .collect();
    assert!(
        touched.is_empty(),
        "a request on a settled tree reads a revision and touches no file:\n{}",
        touched.join("\n")
    );
}

/// The diagnostics of a `publishDiagnostics` about `uri`.
fn diagnostics_of<'a>(message: &'a Message, uri: &str) -> Option<&'a Vec<Value>> {
    match message {
        Message::Notification(n)
            if n.method == "textDocument/publishDiagnostics" && n.params["uri"] == uri =>
        {
            n.params["diagnostics"].as_array()
        }
        _ => None,
    }
}

/// A client that cannot register watched files, as this one cannot, still has
/// a change on disk reach the open file: the server watches the root itself,
/// and the change arrives as `workspace/didChangeWatchedFiles`. Renaming the
/// method the open file calls, on disk, publishes an error for the open file.
#[test]
fn a_client_without_watched_files_sees_a_change_on_disk() {
    let dir = tree(6);
    let mut client = Client::start(dir.root());
    let path = dir.root().join("src/Part1.nvs");
    let uri = uri(&path);
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": {
            "uri": uri, "languageId": "nvs", "version": 1, "text": part(1),
        } }),
    );
    let first = client.wait_for(|message| diagnostics_of(message, uri.as_str()).is_some());
    let before = diagnostics_of(&first, uri.as_str())
        .cloned()
        .unwrap_or_default();
    dir.write("src/Helper.nvs", &HELPER.replace("twice", "thrice"));
    let after = client.wait_for(|message| {
        diagnostics_of(message, uri.as_str()).is_some_and(|diagnostics| *diagnostics != before)
    });
    let text = serde_json::to_string(&after).expect("a message serialises");
    assert!(
        text.contains("twice"),
        "the new diagnostics name the method that is gone: {text}"
    );
}

/// The guide the `@see` tags of [`tagged`] point into, with the heading
/// `## Install`.
const GUIDE: &str = "# Guide\n\n## Install\n\nRun the installer.\n";

/// A class named `name` whose doc comment points at the guide's heading.
fn tagged(name: &str) -> String {
    format!("<?nvs\n/// A {name}.\n///\n/// @see docs/guide.md#install\nclass {name} {{}}\n")
}

/// A project with `Blog.nvs` and `Shop.nvs`, whose tags name the guide,
/// `Plain.nvs`, which names nothing, the guide and an unrelated Markdown file.
fn guided() -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch("lsp-walk-see"));
    dir.write("docs/guide.md", GUIDE);
    dir.write("docs/other.md", "# Other\n");
    dir.write("Blog.nvs", &tagged("Blog"));
    dir.write("Shop.nvs", &tagged("Shop"));
    dir.write("Plain.nvs", "<?nvs\nclass Plain {}\n");
    dir
}

/// Sends a `workspace/didChangeWatchedFiles` naming `path` with the change
/// `typ`, and returns its counts and every message the server sent while it
/// handled it.
fn watched_change(client: &mut Client, path: &Path, typ: u8) -> (Counts, Vec<Message>) {
    let before = client.seen.len();
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": uri(path), "type": typ }] }),
    );
    let counts = client.counts_of("workspace/didChangeWatchedFiles");
    (counts, client.seen[before..].to_vec())
}

/// The message of each error in the diagnostics `messages` published last for
/// `uri`, or `None` where none was published for it. A hint, such as an
/// unused class, is left out.
fn last_published(messages: &[Message], uri: &str) -> Option<Vec<String>> {
    messages.iter().rev().find_map(|message| {
        diagnostics_of(message, uri).map(|diagnostics| {
            diagnostics
                .iter()
                .filter(|diagnostic| diagnostic["severity"] == 1)
                .filter_map(|diagnostic| diagnostic["message"].as_str().map(str::to_owned))
                .collect()
        })
    })
}

/// A `@see` heading is checked against the Markdown file on disk. Deleting
/// the heading, deleting the file and writing it back each arrive as a
/// watched-file change, and each publishes the open file's diagnostics again.
/// The server asks the client to watch the guide, which none of its five
/// globs names.
#[test]
fn a_changed_see_target_publishes_the_file_whose_tag_names_it() {
    let dir = guided();
    let mut client = Client::start_watching(dir.root());
    let blog = dir.root().join("Blog.nvs");
    let blog_uri = uri(&blog).as_str().to_owned();
    client.open(&blog, &tagged("Blog"));
    let opened = last_published(&client.seen, &blog_uri).expect("the open published");
    assert!(opened.is_empty(), "the heading exists: {opened:?}");
    let registered = client.seen.iter().any(|message| {
        matches!(message, Message::Request(request)
            if request.method == "client/registerCapability"
                && request.params.to_string().contains("guide.md"))
    });
    assert!(registered, "the server asks the client to watch the guide");

    let guide = dir.root().join("docs/guide.md");
    dir.write("docs/guide.md", "# Guide\n\nNo headings here.\n");
    let (_, sent) = watched_change(&mut client, &guide, 2);
    let errors = last_published(&sent, &blog_uri).expect("the change publishes Blog.nvs");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("no heading `#install`")),
        "the missing heading is an error: {errors:?}"
    );

    std::fs::remove_file(&guide).expect("the guide is deletable");
    let (_, sent) = watched_change(&mut client, &guide, 3);
    let errors = last_published(&sent, &blog_uri).expect("the delete publishes Blog.nvs");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("which is not a file")),
        "the missing file is an error: {errors:?}"
    );

    dir.write("docs/guide.md", GUIDE);
    let (_, sent) = watched_change(&mut client, &guide, 1);
    let errors = last_published(&sent, &blog_uri).expect("the create publishes Blog.nvs");
    assert!(errors.is_empty(), "the heading is back: {errors:?}");
}

/// A change to a Markdown file no tag names publishes nothing and queues no
/// index work. The analysis the open file keeps stays current, so a hover
/// after the change does the work of a hover before it.
#[test]
fn a_markdown_change_no_tag_names_checks_nothing() {
    let dir = guided();
    let mut client = Client::start_watching(dir.root());
    let blog = dir.root().join("Blog.nvs");
    let text = tagged("Blog");
    client.open(&blog, &text);
    let hover = json!({
        "textDocument": { "uri": uri(&blog) },
        "position": at(&text, "class Blog", 6),
    });
    let (_, before) = client.measure("textDocument/hover", hover.clone());

    dir.write("docs/other.md", "# Other\n\n## Changed\n");
    let (counts, sent) = watched_change(&mut client, &dir.root().join("docs/other.md"), 2);
    assert_eq!(counts.checked(), 0, "the change checks no file: {counts:?}");
    assert!(
        !sent
            .iter()
            .any(|message| published(message).is_some() || progress(message) == Some("begin")),
        "the change publishes nothing and queues no index work: {sent:?}"
    );
    let (_, after) = client.measure("textDocument/hover", hover);
    assert_eq!(
        after, before,
        "a hover after the change does the work of a hover before it"
    );
}

/// The program of the watched-change cases below: `app.nvs` requires
/// `lib.nvs` and calls its `Blog\Post::title`, which `package.toml` allows
/// only in `Nowhere`.
const REQUIRING: &str = "<?nvs\nrequire './lib.nvs';\n\necho Blog\\Post::title(), \"\\n\";\n";

/// `lib.nvs` of [`REQUIRING`].
const POST: &str = "<?nvs\nnamespace Blog;\n\nclass Post\n{\n    public static function title(): string\n    {\n        return \"post\";\n    }\n}\n";

/// A `package.toml` whose `[[restrict]]` entry allows `Blog\Post::title` only
/// in `Nowhere`, with `gap` spaces after the `use` key, so the entry stays on
/// line 2 whatever `gap` is.
fn restricting(gap: usize) -> String {
    format!(
        "[[restrict]]\nuse{} = 'Blog\\Post::title'\nallow = ['Nowhere\\*']\n",
        " ".repeat(gap)
    )
}

/// A project with [`REQUIRING`], [`POST`] and [`restricting`] at `gap` 0.
fn requiring(name: &str) -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch(name));
    dir.write("app.nvs", REQUIRING);
    dir.write("lib.nvs", POST);
    dir.write("package.toml", &restricting(0));
    dir
}

/// Deleting a file an open document requires arrives as a watched-file
/// change, and publishes the open document again with the missing file as an
/// error. On Windows the deleted file's path no longer resolves, and it is
/// found under the key it had while it existed.
#[test]
fn a_deleted_required_file_publishes_the_file_that_requires_it() {
    let dir = requiring("lsp-walk-deleted-require");
    let mut client = Client::start_watching(dir.root());
    let app = dir.root().join("app.nvs");
    let app_uri = uri(&app).as_str().to_owned();
    client.open(&app, REQUIRING);
    let lib = dir.root().join("lib.nvs");
    std::fs::remove_file(&lib).expect("the required file is deletable");
    let (_, sent) = watched_change(&mut client, &lib, 3);
    let errors = last_published(&sent, &app_uri).expect("the delete publishes app.nvs");
    assert!(
        errors.iter().any(|error| error.contains("lib.nvs")),
        "the missing file is an error: {errors:?}"
    );
}

/// Creating the file an open document requires, while it is missing, arrives
/// as a watched-file change, and publishes the open document again without
/// the error. The check that found it missing keyed the path before it
/// existed, under the key the file has once it does.
#[test]
fn a_created_required_file_publishes_the_file_that_requires_it() {
    let dir = TempDir::new(nvs_repo::scratch("lsp-walk-created-require"));
    dir.write("app.nvs", REQUIRING);
    let mut client = Client::start_watching(dir.root());
    let app = dir.root().join("app.nvs");
    let app_uri = uri(&app).as_str().to_owned();
    client.open(&app, REQUIRING);
    let opened = last_published(&client.seen, &app_uri).expect("the open published");
    assert!(!opened.is_empty(), "the missing file is an error");
    dir.write("lib.nvs", POST);
    let (_, sent) = watched_change(&mut client, &dir.root().join("lib.nvs"), 1);
    let errors = last_published(&sent, &app_uri).expect("the create publishes app.nvs");
    assert!(errors.is_empty(), "the required file is there: {errors:?}");
}

/// Deleting the `package.toml` whose `[[restrict]]` entry an open document
/// breaks arrives as a watched-file change, and publishes the open document
/// again without the restriction's error.
#[test]
fn a_deleted_package_file_publishes_the_file_its_restriction_reached() {
    let dir = requiring("lsp-walk-deleted-package");
    let mut client = Client::start_watching(dir.root());
    let app = dir.root().join("app.nvs");
    let app_uri = uri(&app).as_str().to_owned();
    client.open(&app, REQUIRING);
    let opened = last_published(&client.seen, &app_uri).expect("the open published");
    assert!(
        opened
            .iter()
            .any(|error| error.contains("cannot be used here")),
        "the restriction is an error: {opened:?}"
    );
    let manifest = dir.root().join("package.toml");
    std::fs::remove_file(&manifest).expect("the package file is deletable");
    let (_, sent) = watched_change(&mut client, &manifest, 3);
    let errors = last_published(&sent, &app_uri).expect("the delete publishes app.nvs");
    assert!(errors.is_empty(), "the restriction is gone: {errors:?}");
}

/// The start of the `relatedInformation` entry "the restriction" of the
/// error that `messages` published last for `uri`.
fn restriction_at(messages: &[Message], uri: &str) -> Option<Value> {
    messages.iter().rev().find_map(|message| {
        diagnostics_of(message, uri)?.iter().find_map(|diagnostic| {
            diagnostic["relatedInformation"]
                .as_array()?
                .iter()
                .find(|related| related["message"] == "the restriction")
                .map(|related| related["location"]["range"]["start"].clone())
        })
    })
}

/// An edit of `package.toml` that moves a `[[restrict]]` entry within its
/// line publishes the open document's error with the entry's new position.
/// The file's check keeps where the entry was, so the edit has to move that
/// check's key.
#[test]
fn a_restriction_moved_within_its_line_is_published_where_it_is() {
    let dir = requiring("lsp-walk-moved-restriction");
    let mut client = Client::start_watching(dir.root());
    let app = dir.root().join("app.nvs");
    let app_uri = uri(&app).as_str().to_owned();
    client.open(&app, REQUIRING);
    let before = restriction_at(&client.seen, &app_uri).expect("the open links the restriction");
    assert_eq!(before, json!({ "line": 1, "character": 6 }));
    dir.write("package.toml", &restricting(4));
    let (_, sent) = watched_change(&mut client, &dir.root().join("package.toml"), 2);
    let after = restriction_at(&sent, &app_uri).expect("the edit publishes app.nvs");
    assert_eq!(
        after,
        json!({ "line": 1, "character": 10 }),
        "the link is where the entry is now"
    );
}

/// A small generator of edits, so the test is the same on every run.
fn next(seed: &mut u64) -> usize {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    usize::try_from(*seed >> 33).expect("a 31-bit value fits")
}

/// The line and character of byte `offset` in ASCII `text`.
fn position(text: &str, offset: usize) -> Value {
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
    json!({ "line": line, "character": character })
}

/// Forty random range edits of the open file, sent as incremental changes,
/// leave the server with the text the client has. The document symbols and
/// semantic tokens of that text match a fresh open of the same text.
#[test]
fn an_incremental_change_matches_the_full_text() {
    let dir = tree(20);
    let mut client = Client::start(dir.root());
    let path = dir.root().join("src/Part1.nvs");
    let mut text = part(1);
    client.open(&path, &text);
    let mut seed = 7;
    for version in 2..42 {
        let start = next(&mut seed) % text.len();
        let end = (start + next(&mut seed) % 8).min(text.len());
        let inserted = ["x", "\n", " ", "$n", "();", ""][next(&mut seed) % 6];
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri(&path), "version": version },
                "contentChanges": [{
                    "range": { "start": position(&text, start), "end": position(&text, end) },
                    "text": inserted,
                }],
            }),
        );
        text.replace_range(start..end, inserted);
    }
    let document = json!({ "textDocument": { "uri": uri(&path) } });
    let applied = (
        result(client.call("textDocument/documentSymbol", document.clone())),
        result(client.call("textDocument/semanticTokens/full", document)),
    );
    let fresh_path = dir.root().join("src/Fresh.nvs");
    client.open(&fresh_path, &text);
    let fresh_document = json!({ "textDocument": { "uri": uri(&fresh_path) } });
    let fresh = (
        result(client.call("textDocument/documentSymbol", fresh_document.clone())),
        result(client.call("textDocument/semanticTokens/full", fresh_document)),
    );
    assert_eq!(applied.0, fresh.0, "the symbols of the applied text");
    assert_eq!(
        applied.1["data"], fresh.1["data"],
        "the tokens of the applied text"
    );
}

/// The tokens a delta answer gives, applied to the tokens before it, are the
/// tokens a full answer gives.
#[test]
fn semantic_tokens_by_delta_match_a_full_answer() {
    let (_dir, mut client, path, text) = settled(20);
    let document = json!({ "uri": uri(&path) });
    let before = result(client.call(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": document }),
    ));
    let result_id = before["resultId"]
        .as_str()
        .expect("a full answer has a result id")
        .to_owned();
    let mut data: Vec<Value> = before["data"].as_array().expect("tokens").clone();
    client.change(&path, 2, &text.replace("+ 1;", "+ 1 + 0;"));
    client.change(&path, 3, &text.replace("+ 1;", "+ 1 + $n;"));
    let delta = result(client.call(
        "textDocument/semanticTokens/full/delta",
        json!({ "textDocument": document, "previousResultId": result_id }),
    ));
    let mut edits: Vec<Value> = delta["edits"]
        .as_array()
        .expect("a delta has edits")
        .clone();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit["start"].as_u64()));
    for edit in edits {
        let start = usize::try_from(edit["start"].as_u64().expect("a start")).expect("fits");
        let delete = usize::try_from(edit["deleteCount"].as_u64().expect("a count")).expect("fits");
        let inserted = edit["data"].as_array().cloned().unwrap_or_default();
        data.splice(start..start + delete, inserted);
    }
    let full = result(client.call(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": document }),
    ));
    assert_eq!(
        Value::Array(data),
        full["data"],
        "the delta applied is the full answer"
    );
}

/// A body edit moves no lens, so the server asks for none again. A new method
/// adds one, so it asks once.
#[test]
fn code_lenses_are_refreshed_only_where_they_moved() {
    let (_dir, mut client, path, text) = settled(20);
    let refreshes = |client: &Client, from: usize| {
        client.seen[from..]
            .iter()
            .filter(|message| {
                matches!(message, Message::Request(r) if r.method == "workspace/codeLens/refresh")
            })
            .count()
    };
    client.call(
        "textDocument/codeLens",
        json!({ "textDocument": { "uri": uri(&path) } }),
    );
    let from = client.seen.len();
    let body = text.replace("+ 1;", "+ 2;");
    client.change(&path, 2, &body);
    client.counts_of("textDocument/didChange");
    assert_eq!(refreshes(&client, from), 0, "a body edit moves no lens");
    let from = client.seen.len();
    client.change(
        &path,
        3,
        &body.replace(
            "}\n}\n",
            "}\n\n    public function more(): int\n    {\n        return 1;\n    }\n}\n",
        ),
    );
    client.counts_of("textDocument/didChange");
    assert_eq!(refreshes(&client, from), 1, "a new method adds a lens");
}

/// `workspace/symbol` reads the name index: it loads no file and reads none
/// from disk, its exact match comes first, and it gives at most 256 matches.
#[test]
fn workspace_symbol_loads_no_file_and_ranks_its_matches() {
    let dir = tree(160);
    let mut client = Client::start(dir.root());
    let (answer, counts) = client.measure("workspace/symbol", json!({ "query": "Part1" }));
    assert_eq!(
        (counts.get("thread", "loaded"), counts.get("thread", "read")),
        (0, 0),
        "workspace/symbol loads no file: {}",
        counts.0
    );
    let found = listed(&answer);
    assert!(found.len() <= 256, "at most 256 matches");
    assert_eq!(
        found.first().and_then(|symbol| symbol["name"].as_str()),
        Some("Part1"),
        "the exact match comes first: {found:?}"
    );
}
