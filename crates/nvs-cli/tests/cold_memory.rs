//! What a process gives back once its work stops (`rule:programs/memory-comes-back-to-its-baseline`):
//! after the short idle of 30 s, the warm state that is cheap to rebuild; after the long idle of
//! 10 minutes, the whole analysis state, the kept code and every program no request used; and
//! from every connection pool, each connection idle past its idle time.
//!
//! Every test here is named by the goal's `warm-idle`, `cold-idle` or `pools` check. A test whose
//! mechanism is not built yet is ignored and fails with the check it owes. Each reads a hook its
//! stage adds: the `nvs/idle` notification, which moves the idle clock of the language server
//! running in this process on an in-memory connection; a reload endpoint line that moves a
//! running server's idle clock; and a pool's idle time.
//!
//! Nothing here waits on time: every idle deadline is reached by moving the idle clock. The clock
//! is the process's, so every case takes [`ONE_AT_A_TIME`] for its whole run.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use nvs_test::temp::TempDir;
use serde_json::{Value, json};

/// The idle clock is the process's, so only one case moves it at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Fails with the check a test owes until its stage writes it.
fn owed(check: &str) -> ! {
    panic!("not built yet: {check}")
}

/// A library of three classes under `src/`, the program `public/index.nvs` that reads them, and
/// five tools under `tools/`, each a program of two files that no other program reads.
fn editor_tree() -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch("cold-memory-editor"));
    dir.write(
        "public/index.nvs",
        "<?nvs\nautoload('../src', {prefix: 'Framework', code: true});\n\n\
         use Framework\\Part;\n\nPart $part = new Part();\necho $part->value(3), \"\\n\";\n",
    );
    dir.write(
        "src/Base.nvs",
        "<?nvs\nnamespace Framework;\n\nclass Base\n{\n    \
         public function name(): string\n    {\n        return 'base';\n    }\n}\n",
    );
    dir.write(
        "src/Helper.nvs",
        "<?nvs\nnamespace Framework;\n\nclass Helper\n{\n    \
         public function twice(int $n): int\n    {\n        return $n * 2;\n    }\n}\n",
    );
    dir.write(
        "src/Part.nvs",
        "<?nvs\nnamespace Framework;\n\nclass Part extends Base\n{\n    \
         public function value(int $n): int\n    {\n        \
         Helper $helper = new Helper();\n        return $helper->twice($n);\n    }\n}\n",
    );
    for n in 0..5 {
        dir.write(
            &format!("tools/lib{n}.nvs"),
            &format!("<?nvs\n\nfunction tool{n}(int $n): int\n{{\n    return $n + {n};\n}}\n"),
        );
        dir.write(
            &format!("tools/tool{n}.nvs"),
            &format!("<?nvs\nrequire 'lib{n}.nvs';\n\necho tool{n}(1), \"\\n\";\n"),
        );
    }
    dir
}

/// An editor's side of an in-memory connection to a language server on a thread of this
/// process. It answers each request from the server with `null`.
struct Editor {
    connection: Connection,
    server: Option<JoinHandle<()>>,
    next: i32,
}

impl Editor {
    /// Starts a server on `root` at workspace scope, which logs its work, and waits for its
    /// index to settle.
    fn start(root: &Path) -> Self {
        let (server, connection) = Connection::memory();
        let server = std::thread::spawn(move || {
            nvs_lsp::serve(&server).expect("the server served without a protocol error");
        });
        let mut editor = Self {
            connection,
            server: Some(server),
            next: 0,
        };
        let root = nvs_lsp::uri_of(root).expect("a scratch path is UTF-8");
        editor.call(
            "initialize",
            json!({
                "processId": null,
                "rootUri": null,
                "workspaceFolders": [{ "uri": root.as_str(), "name": "cold-memory" }],
                "initializationOptions": {
                    "check": { "scope": "workspace" },
                    "lsp": { "debounce": 0 },
                    "count": { "work": true },
                },
                "capabilities": { "window": { "workDoneProgress": true } },
            }),
        );
        editor.notify("initialized", json!({}));
        editor.wait_for(|message| {
            (notification(message, "$/progress")
                .and_then(|params| params.pointer("/value/kind"))
                .and_then(Value::as_str)
                == Some("end"))
            .then_some(())
        });
        editor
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

    /// Reads messages until `done` returns a value, and returns it.
    fn wait_for<T>(&mut self, mut done: impl FnMut(&Message) -> Option<T>) -> T {
        loop {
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
            if let Some(value) = done(&message) {
                return value;
            }
        }
    }

    /// Sends a request and waits for its answer.
    fn call(&mut self, method: &str, params: Value) {
        self.next += 1;
        let id = RequestId::from(self.next);
        self.send(Message::Request(Request::new(
            id.clone(),
            method.to_owned(),
            params,
        )));
        self.wait_for(|message| matches!(message, Message::Response(r) if r.id == id).then_some(()));
    }

    /// Opens `path` and waits for its diagnostics.
    fn open(&mut self, path: &Path) {
        let uri = nvs_lsp::uri_of(path).expect("a scratch path is UTF-8");
        let text = std::fs::read_to_string(path).expect("the tree's file is there");
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri.as_str(), "languageId": "nvs", "version": 1, "text": text,
            } }),
        );
        self.wait_for(|message| {
            (notification(message, "textDocument/publishDiagnostics")
                .and_then(|params| params.get("uri"))
                .and_then(Value::as_str)
                == Some(uri.as_str()))
            .then_some(())
        });
    }

    /// Closes `path`.
    fn close(&self, path: &Path) {
        let uri = nvs_lsp::uri_of(path).expect("a scratch path is UTF-8");
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri.as_str() } }),
        );
    }

    /// Moves the server's idle clock past the short idle, and returns the line the server logs
    /// once the short idle freed its warm state.
    fn short_idle(&mut self) -> String {
        self.notify(nvs_lsp::IDLE, json!({ "seconds": 30 }));
        self.wait_for(|message| {
            notification(message, "window/logMessage")
                .and_then(|params| params.get("message"))
                .and_then(Value::as_str)
                .filter(|line| line.starts_with(nvs_lsp::counting::SHORT_IDLE))
                .map(str::to_owned)
        })
    }
}

impl Drop for Editor {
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

/// The params of `message` when it is a notification of `method`.
fn notification<'a>(message: &'a Message, method: &str) -> Option<&'a Value> {
    match message {
        Message::Notification(notification) if notification.method == method => {
            Some(&notification.params)
        }
        _ => None,
    }
}

/// The number after `; <name> ` in a line the server logged.
fn figure(line: &str, name: &str) -> usize {
    line.split("; ")
        .find_map(|part| part.strip_prefix(name)?.strip_prefix(' '))
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("the line {line:?} names its {name}"))
}

/// After the short idle, the language server keeps a full result only for each open document.
#[test]
fn an_idle_language_server_keeps_only_open_documents_full_results() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = editor_tree();
    let mut editor = Editor::start(dir.root());
    // The settled index read all 14 files. The program of `public/index.nvs` is its 4 files.
    editor.open(&dir.root().join("public/index.nvs"));
    let tool = dir.root().join("tools/tool0.nvs");
    editor.open(&tool);
    editor.close(&tool);
    let line = editor.short_idle();
    let files = figure(&line, "files");
    assert!(
        (1..=4).contains(&files),
        "after the short idle the server keeps a parse of {files} files, and the open document's \
         program has 4: {line}"
    );
}

/// After the short idle, the language server has stopped every worker thread.
#[test]
fn an_idle_language_server_has_no_worker_thread() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = editor_tree();
    let mut editor = Editor::start(dir.root());
    editor.open(&dir.root().join("public/index.nvs"));
    let line = editor.short_idle();
    assert_eq!(figure(&line, "workers"), 0, "{line}");
}

/// After the short idle, each server worker has called `release_pooled_blocks`.
#[test]
#[ignore = "fails until cold-memory-returns stage 4"]
fn an_idle_server_worker_returns_its_cached_blocks() {
    owed("a server worker whose queue stays empty for the short idle returns its cached blocks");
}

/// A heavy request fills its worker's cache. After the short idle the cache is empty again.
#[test]
#[ignore = "fails until cold-memory-returns stage 4"]
fn a_heavy_request_leaves_no_cached_blocks_once_its_worker_is_idle() {
    owed("the cached blocks a heavy request left are returned at the short idle");
}

/// A burst of every operation kind, then the long idle: the live heap equals the baseline taken
/// at the first long idle, to the byte.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn after_the_long_idle_the_live_heap_is_the_baseline_to_the_byte() {
    owed("the long idle brings the live heap back to its baseline");
}

/// The first change after the long idle checks the same files a change in a warm process does.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn the_change_after_a_long_idle_does_the_work_a_warm_one_does() {
    owed("the analysis state the long idle dropped is read back from the store");
}

/// A program no request used for the long idle leaves the unit table.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn a_program_unused_for_the_long_idle_is_unloaded() {
    owed("the long idle unloads a program nobody used");
}

/// The next request to an unloaded program compiles it with the front end of every unchanged
/// file read from the store, and answers as before.
#[test]
#[ignore = "fails until cold-memory-returns stage 5"]
fn an_unloaded_program_answers_its_next_request_from_the_store() {
    owed("an unloaded program's next request reads its unchanged files from the store");
}

/// The database, HTTP client, mail and file transfer pools each close a connection that stayed
/// idle past the pool's idle time, so an idle pool holds no connection.
#[test]
#[ignore = "fails until cold-memory-returns stage 6"]
fn every_pool_closes_a_connection_idle_past_its_idle_time() {
    owed("every connection pool closes an idle connection");
}
