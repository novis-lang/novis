//! The tenth run of every language server operation leaves the process's live heap where the
//! second run left it, to the byte (`rule:programs/memory-comes-back-to-its-baseline`).
//!
//! The server runs on a thread of this process, over an in-memory connection, as `walk.rs` runs
//! it. [`nvs_runtime::budget::process_live_bytes`] is the whole process's live heap, so it counts
//! the server's thread, its workers and this test's own thread together. That is why every case
//! takes [`ONE_AT_A_TIME`] for its whole run, and why [`Client`] keeps nothing of what the
//! server sends: every message is read and dropped, and a request from the server is answered
//! with `null`.
//!
//! An operation kind runs once to warm up, once more, and then eight more times. The heap is read
//! at rest after the second run and after the tenth ([`at_rest`]), and any difference is growth.
//! A case runs every kind it covers before it fails, so its message names each kind that grew
//! and by how many bytes.
//!
//! The tree is generated under neutral names: the program's entry, `Framework\Base`,
//! `Framework\Helper` and a few parts. Nothing here waits on time: [`at_rest`] reads the heap
//! each time the server logs that it is at rest, until two readings in a row are equal. The
//! server counts its work (`count.work`), because only then does it log that line.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use lsp_types::{InitializeParams, Uri, WorkspaceFolder};
use nvs_test::temp::TempDir;
use serde_json::{Value, json};

/// The live heap is the process's, so only one case measures at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// How many times each operation kind runs. The heap is compared after the second and the last.
const RUNS: usize = 10;

/// How long one wait for a message may take before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// How many readings at rest [`at_rest`] takes before two in a row must have been equal.
const REREADS: usize = 20;

/// The method of the request [`Client::rested`] sends. The server has no such method.
const REST_PROBE: &str = "zero-growth/rest";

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

/// The entry, `Base`, `Helper` and `Part0` to `Part4`.
fn tree(case: &str) -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-zero-growth-{case}")));
    dir.write("public/index.nvs", ENTRY);
    dir.write("src/Base.nvs", BASE);
    dir.write("src/Helper.nvs", HELPER);
    for n in 0..5 {
        dir.write(&format!("src/Part{n}.nvs"), &part(n));
    }
    dir
}

/// An editor's side of the connection, which keeps no message it reads.
struct Client {
    connection: Connection,
    server: Option<JoinHandle<()>>,
    next: i32,
    version: i32,
}

impl Client {
    /// Starts a server on `root` with a debounce of zero, and waits for its indexing run to end.
    fn start(root: &Path) -> Self {
        let (server, connection) = Connection::memory();
        let server = std::thread::spawn(move || {
            nvs_lsp::serve(&server).expect("the server served without a protocol error");
        });
        let mut client = Self {
            connection,
            server: Some(server),
            next: 1,
            version: 1,
        };
        let params = InitializeParams {
            workspace_folders: Some(vec![WorkspaceFolder {
                uri: nvs_lsp::uri_of(root).expect("a scratch path is UTF-8"),
                name: "zero-growth".to_owned(),
            }]),
            initialization_options: Some(json!({
                "check": { "scope": "workspace" },
                "count": { "work": true },
                "lsp": { "debounce": 0 },
            })),
            capabilities: serde_json::from_value(json!({
                "window": { "workDoneProgress": true },
                "workspace": { "codeLens": { "refreshSupport": true } },
            }))
            .expect("the protocol's own shape"),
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

    /// Reads messages until one satisfies `done`, for at most [`BOUND`]. A request from the
    /// server is answered with `null`, and every message is dropped once it is read. A wait that
    /// ends at the bound fails with each diagnostics publish it read.
    fn wait_for(&mut self, mut done: impl FnMut(&Message) -> bool) {
        let deadline = Instant::now() + BOUND;
        let mut publishes = Vec::new();
        loop {
            let message = self
                .connection
                .receiver
                .recv_deadline(deadline)
                .unwrap_or_else(|_| {
                    panic!(
                        "no awaited message within {BOUND:?}; the publishes read:\n{}",
                        publishes.join("\n")
                    )
                });
            if let Message::Notification(n) = &message
                && n.method == "textDocument/publishDiagnostics"
            {
                publishes.push(n.params.to_string());
            }
            if let Message::Request(request) = &message {
                self.send(Message::Response(Response::new_ok(
                    request.id.clone(),
                    Value::Null,
                )));
            }
            if done(&message) {
                return;
            }
        }
    }

    /// Reads and drops every message the server has sent so far, and answers each request from
    /// the server with `null`. A message nobody read stays in the connection's channel, which is
    /// on this process's heap too.
    fn drain(&mut self) {
        while let Ok(message) = self.connection.receiver.try_recv() {
            if let Message::Request(request) = &message {
                self.send(Message::Response(Response::new_ok(
                    request.id.clone(),
                    Value::Null,
                )));
            }
        }
    }

    /// The process's live heap once the server rested. It sends [`REST_PROBE`], a request with
    /// a method the server does not have, so the server answers it with an error and does no
    /// work. Then it waits for the line the server logs once it is at rest and gave its freed
    /// memory back ([`nvs_lsp::counting::RESTED`]). The client reads every message the server
    /// sent before the reading, so no message waits in the channel.
    fn rested(&mut self) -> isize {
        self.call(REST_PROBE, Value::Null);
        self.wait_for(|message| {
            matches!(message, Message::Notification(n)
                if n.method == "window/logMessage"
                    && n.params.get("message").and_then(Value::as_str)
                        .is_some_and(|said| said.starts_with(nvs_lsp::counting::RESTED)))
        });
        self.drain();
        nvs_runtime::budget::process_live_bytes()
    }

    /// Sends a request and waits for its answer, which is dropped.
    fn call(&mut self, method: &str, params: Value) {
        self.next += 1;
        let id = RequestId::from(self.next);
        self.send(Message::Request(Request::new(
            id.clone(),
            method.to_owned(),
            params,
        )));
        self.wait_for(|message| matches!(message, Message::Response(r) if r.id == id));
    }

    /// Opens `path` with `text` and waits for its diagnostics.
    fn open(&mut self, path: &Path, text: &str) {
        let uri = uri(path);
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": "nvs", "version": 1, "text": text,
            } }),
        );
        self.wait_for(|message| published(message) == Some(uri.as_str()));
    }

    /// Closes `path` and waits for the diagnostics that clear it.
    fn close(&mut self, path: &Path) {
        let uri = uri(path);
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
        self.wait_for(|message| published(message) == Some(uri.as_str()));
    }

    /// Sends one change of `path` and waits for its diagnostics.
    fn change(&mut self, path: &Path, change: Value) {
        self.version += 1;
        let uri = uri(path);
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": self.version },
                "contentChanges": [change],
            }),
        );
        self.wait_for(|message| published(message) == Some(uri.as_str()));
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        self.call("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        if let Some(server) = self.server.take() {
            server.join().expect("the server thread ended cleanly");
        }
    }
}

fn uri(path: &Path) -> Uri {
    nvs_lsp::uri_of(path).expect("a scratch path is UTF-8")
}

fn progress(message: &Message) -> Option<&str> {
    match message {
        Message::Notification(n) if n.method == "$/progress" => n.params["value"]["kind"].as_str(),
        _ => None,
    }
}

/// Whether `message` publishes diagnostics of `open`, and one of them says `Helper` has no
/// `twice`.
fn misses_twice(message: &Message, open: &Uri) -> bool {
    diagnostics(message, open).is_some_and(|diagnostics| {
        diagnostics.iter().any(|diagnostic| {
            diagnostic["message"]
                .as_str()
                .is_some_and(|text| text.contains("no method named `twice`"))
        })
    })
}

/// Whether `message` publishes diagnostics of `open`, and none of them is an error.
///
/// A hint may be there: once the index has settled, the server greys `Part1::label`, which
/// nothing uses. Whether a publish comes before or after that settle depends on how fast the
/// previous change settled, so a wait for no diagnostics at all waits on timing.
fn has_no_error(message: &Message, open: &Uri) -> bool {
    let error = json!(lsp_types::DiagnosticSeverity::ERROR);
    diagnostics(message, open).is_some_and(|diagnostics| {
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic["severity"] != error)
    })
}

/// The diagnostics of `open`, if `message` publishes them.
fn diagnostics<'a>(message: &'a Message, open: &Uri) -> Option<&'a [serde_json::Value]> {
    if published(message) != Some(open.as_str()) {
        return None;
    }
    let Message::Notification(n) = message else {
        return None;
    };
    n.params["diagnostics"].as_array().map(Vec::as_slice)
}

fn published(message: &Message) -> Option<&str> {
    match message {
        Message::Notification(n) if n.method == "textDocument/publishDiagnostics" => {
            n.params["uri"].as_str()
        }
        _ => None,
    }
}

/// The position of the character `after` bytes past the first `needle` in `text`, which is
/// ASCII, so a byte is a UTF-16 unit.
fn at(text: &str, needle: &str, after: usize) -> Value {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` in the text"))
        + after;
    let before = &text[..offset];
    let line = before.matches('\n').count();
    let character = offset - before.rfind('\n').map_or(0, |newline| newline + 1);
    json!({ "line": line, "character": character })
}

/// The process's live heap once two readings in a row by [`Client::rested`] are equal.
fn at_rest(client: &mut Client) -> isize {
    let mut last = client.rested();
    for _ in 0..REREADS {
        let now = client.rested();
        if now == last {
            dump_blocks();
            return now;
        }
        last = now;
    }
    panic!("the live heap changed at each of {REREADS} rests, last {last}");
}

/// The path of the last dump [`dump_blocks`] wrote.
static LAST_DUMP: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Under the `blocks` feature with `NVS_BLOCKS_DIR` set, writes every live block to the next
/// `test-blocks-<n>.txt` there, to name the owner of a step between two rests. The server's own
/// dumps there are `blocks-<n>.txt`. The first dump is before the server starts, so
/// `NVS_BLOCKS_TRACE` traces from then on, and [`growth`] rests after every run. Otherwise
/// nothing.
fn dump_blocks() {
    #[cfg(feature = "blocks")]
    if let Some(dir) = std::env::var_os("NVS_BLOCKS_DIR") {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = PathBuf::from(dir).join(format!("test-blocks-{n}.txt"));
        nvs_runtime::blocks::dump(&path).expect("the dump folder is writable");
        *LAST_DUMP.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
    }
}

/// The path of the last dump, `None` where nothing dumps.
fn last_dump() -> Option<PathBuf> {
    LAST_DUMP
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Runs `kind` [`RUNS`] times and returns how many bytes the tenth run left beyond the second.
/// Where both readings dumped, growth prints the threads alive at each and the allocation sites
/// whose live bytes differ ([`nvs_runtime::blocks::diff`]).
#[cfg_attr(
    feature = "blocks",
    expect(
        clippy::print_stderr,
        reason = "the sites print beside the failure that names the kind"
    )
)]
fn growth(client: &mut Client, mut kind: impl FnMut(&mut Client)) -> isize {
    kind(client);
    kind(client);
    let second = at_rest(client);
    let before = last_dump();
    for _ in 2..RUNS {
        kind(client);
        if cfg!(feature = "blocks") && std::env::var_os("NVS_BLOCKS_DIR").is_some() {
            at_rest(client);
        }
    }
    let grown = at_rest(client) - second;
    #[cfg(feature = "blocks")]
    if grown != 0
        && let (Some(before), Some(after)) = (before, last_dump())
    {
        eprintln!(
            "a kind grew {grown} bytes:\n{}",
            nvs_runtime::blocks::diff(&before, &after)
        );
    }
    #[cfg(not(feature = "blocks"))]
    let _ = before;
    grown
}

/// Fails with every kind in `grown` whose growth is not zero, and its bytes.
fn assert_none_grew(grown: &[(&str, isize)]) {
    let named: Vec<String> = grown
        .iter()
        .filter(|(_, bytes)| *bytes != 0)
        .map(|(kind, bytes)| format!("{kind}: {bytes} bytes"))
        .collect();
    assert!(
        named.is_empty(),
        "the tenth run left the live heap above the second:\n{}",
        named.join("\n")
    );
}

/// A settled tree with `src/Part1.nvs` open.
fn settled(case: &str) -> (TempDir, Client, PathBuf, String) {
    let dir = tree(case);
    dump_blocks();
    let mut client = Client::start(dir.root());
    let path = dir.root().join("src/Part1.nvs");
    let text = part(1);
    client.open(&path, &text);
    (dir, client, path, text)
}

/// Every request kind `editor-at-speed` lists, at the open file.
fn requests(path: &Path, text: &str) -> Vec<(&'static str, Value)> {
    let document = json!({ "uri": uri(path) });
    let twice = at(text, "twice(", 1);
    let whole = json!({ "start": { "line": 0, "character": 0 }, "end": at(text, "}\n}\n", 3) });
    vec![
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
            "textDocument/references",
            json!({ "textDocument": document, "position": twice,
                    "context": { "includeDeclaration": true } }),
        ),
        (
            "textDocument/prepareRename",
            json!({ "textDocument": document, "position": twice }),
        ),
        (
            "textDocument/rename",
            json!({ "textDocument": document, "position": twice, "newName": "double" }),
        ),
        (
            "textDocument/documentSymbol",
            json!({ "textDocument": document }),
        ),
        ("workspace/symbol", json!({ "query": "Part" })),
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
        ("nvs/redactions", json!({ "textDocument": document })),
        ("nvs/regions", json!({ "textDocument": document })),
    ]
}

#[test]
fn every_request_kind_grows_nothing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (_dir, mut client, path, text) = settled("requests");
    let kinds = requests(&path, &text);
    let grown: Vec<(&str, isize)> = kinds
        .iter()
        .map(|(method, params)| {
            let bytes = growth(&mut client, |client| client.call(method, params.clone()));
            (*method, bytes)
        })
        .collect();
    assert_none_grew(&grown);
}

#[test]
fn every_edit_kind_grows_nothing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (_dir, mut client, path, text) = settled("edits");
    let full = |text: &str| json!({ "text": text });
    // Each kind changes the open file and then changes it back, so every run starts from the
    // same text.
    let body = text.replace("+ 1;", "+ 2;");
    let surface = text.replace(
        "    public function label()",
        "    public function extra(): int\n    {\n        return 1;\n    }\n\n    public function label()",
    );
    let broken = text.replace("+ 1;", "+ ;");
    let typo = text.replace("twice($n)", "twicee($n)");
    let one = at(&text, "+ 1;", 2);
    let typed = json!({ "range": { "start": one, "end": at(&text, "+ 1;", 3) }, "text": "7" });
    let back = json!({ "range": { "start": one, "end": at(&text, "+ 1;", 3) }, "text": "1" });
    let mut grown = Vec::new();
    for (kind, edited) in [
        ("a body edit", &body),
        ("a surface edit", &surface),
        ("an edit that does not parse", &broken),
        ("an edit that does not check", &typo),
    ] {
        let bytes = growth(&mut client, |client| {
            client.change(&path, full(edited));
            client.change(&path, full(&text));
        });
        grown.push((kind, bytes));
    }
    let bytes = growth(&mut client, |client| {
        client.change(&path, typed.clone());
        client.change(&path, back.clone());
    });
    grown.push(("an incremental edit", bytes));
    assert_none_grew(&grown);
}

#[test]
fn open_and_close_grow_nothing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, mut client, _path, _text) = settled("open");
    let other = dir.root().join("src/Part2.nvs");
    let text = part(2);
    let bytes = growth(&mut client, |client| {
        client.open(&other, &text);
        client.close(&other);
    });
    assert_none_grew(&[("an open and a close", bytes)]);
}

#[test]
fn a_disk_change_grows_nothing() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (dir, mut client, path, _text) = settled("disk");
    let open = uri(&path);
    let renamed = HELPER.replace("twice", "thrice");
    // The open file calls `twice`, so its diagnostics change each time `Helper` changes on disk.
    // Each wait is for the diagnostics of the text just written. A write is a truncate and a
    // write, and Windows can report them as two events. So a publish of the text before, or of
    // the empty file, can come between the two. The empty file has no `Helper`, so its
    // diagnostics do not name `twice` either, and the wait after the write back takes only a
    // publish with no error. Only the text written back has none.
    //
    // The first analysis of the tree with `Helper` missing leaves the server's kept analyses, its
    // check cache and its type interner in another shape, and every later change keeps that
    // shape: one more block here, one less there. Whether a write is reported as one event or two depends on timing, so a
    // run's write may or may not reach that state. The warm-up writes the empty file itself, so
    // the second reading is taken in the state every order of events reaches.
    through_empty(&mut client, &dir, &open, &renamed);
    let bytes = growth(&mut client, |client| {
        dir.write("src/Helper.nvs", &renamed);
        client.wait_for(|message| misses_twice(message, &open));
        dir.write("src/Helper.nvs", HELPER);
        client.wait_for(|message| has_no_error(message, &open));
    });
    assert_none_grew(&[("a change on disk", bytes)]);
}

/// Whether `message` publishes diagnostics of `open` with an error, and none of them says
/// `Helper` has no `twice`: the diagnostics of an empty `Helper.nvs`.
fn misses_helper(message: &Message, open: &Uri) -> bool {
    let error = json!(lsp_types::DiagnosticSeverity::ERROR);
    diagnostics(message, open).is_some_and(|diagnostics| {
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic["severity"] == error)
    }) && !misses_twice(message, open)
}

/// Writes `Helper.nvs` empty, then as `renamed`, empty again and back as it was, waiting for the
/// diagnostics of each text. A disk change whose write is reported as a truncate and a write
/// passes through these texts.
fn through_empty(client: &mut Client, dir: &TempDir, open: &Uri, renamed: &str) {
    dir.write("src/Helper.nvs", "");
    client.wait_for(|message| misses_helper(message, open));
    dir.write("src/Helper.nvs", renamed);
    client.wait_for(|message| misses_twice(message, open));
    dir.write("src/Helper.nvs", "");
    client.wait_for(|message| misses_helper(message, open));
    dir.write("src/Helper.nvs", HELPER);
    client.wait_for(|message| has_no_error(message, open));
}
