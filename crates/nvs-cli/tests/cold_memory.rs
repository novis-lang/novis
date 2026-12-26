//! What a process gives back once its work stops (`rule:programs/memory-comes-back-to-its-baseline`):
//! after the short idle of 30 s, the warm state that is cheap to rebuild; after the long idle of
//! 10 minutes, the whole analysis state, the kept code and every program no request used; and
//! from every connection pool, each connection idle past its idle time.
//!
//! Every test here is named by the goal's `warm-idle`, `cold-idle` or `pools` check. Each reads
//! one of two hooks: the `nvs/idle` notification, which moves the idle clock of the language
//! server running in this process on an in-memory connection, and a reload endpoint line that
//! moves a running server's idle clock. A pool's case watches its connections end at a peer of
//! its own.
//!
//! Nothing here waits on time: every idle deadline is reached by moving the idle clock. The
//! language server's clock and live heap are this process's, so each of its cases takes
//! [`ONE_AT_A_TIME`] alone for its whole run. A server case starts the built `nvs serve`, whose
//! clock is its own, and moves it with the reload endpoint's `idle 1 <seconds>` line. Its threads
//! here read the server's output and allocate in this process, so a server case shares the lock
//! with the other server cases and never runs beside a language server case.
//!
//! **A reading at rest is judged as `zero_growth.rs` judges it** ([`nvs_test::growth`]). A case
//! of rounds runs two rounds to warm up and 200 more, and reads the heap at rest after each round
//! [`READ_AFTER`] names. A case of one event, such as the first connection, reads it before and
//! after. Either fails when its last reading is more than [`nvs_test::growth::OFFSET`] bytes above
//! its first. A smaller step is a fixed offset, such as which thread made a block, and a one-time
//! residue is not growth.
//!
//! **A build with the `blocks` feature names where a server case's growth comes from**, as
//! `zero_growth.rs` does. Each server dumps its live blocks into the case's `blocks/` folder at
//! every reading at rest, and a case that grew prints the threads alive at its first and last
//! reading and the allocation sites whose live bytes differ ([`nvs_runtime::blocks::diff`]).

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use nvs_test::growth::{LAST_RUN, READ_AFTER, assert_flat};
use nvs_test::temp::TempDir;
use parking_lot::{Mutex, RwLock, RwLockReadGuard};
use serde_json::{Value, json};

/// The idle clock and the live heap are the process's. A language server case holds this
/// exclusively, so it is the only case that moves the clock or allocates while it reads the heap.
/// A server case holds it shared, because its server's clock and heap are another process's.
static ONE_AT_A_TIME: RwLock<()> = RwLock::new(());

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

/// The store a test's language server keeps each file's record in: one file per record in a
/// scratch folder, as `nvs lsp` keeps them in the data folder. A record on disk is not in the
/// live heap the tests read.
#[derive(Debug)]
struct Records(TempDir);

impl Records {
    fn path(&self, key: &[u8; 32]) -> PathBuf {
        let name: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        self.0.root().join(name)
    }
}

impl nvs_lsp::Store for Records {
    fn load(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        std::fs::read(self.path(key)).ok()
    }

    fn store(&self, key: &[u8; 32], payload: &[u8]) {
        std::fs::write(self.path(key), payload).expect("the scratch store is writable");
    }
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
        let store: Arc<dyn nvs_lsp::Store> = Arc::new(Records(TempDir::new(nvs_repo::scratch(
            "cold-memory-records",
        ))));
        let server = std::thread::spawn(move || {
            nvs_lsp::serve_with(&server, Some(store))
                .expect("the server served without a protocol error");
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
                // The editor watches the files, so the server starts no watcher of its own,
                // and a change on disk reaches it only when the test sends one.
                "capabilities": {
                    "window": { "workDoneProgress": true },
                    "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } },
                },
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
        self.wait_for(|message| {
            matches!(message, Message::Response(r) if r.id == id).then_some(())
        });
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

    /// Replaces the open `path`'s text with `text` at `version`, and waits for its diagnostics.
    fn change(&mut self, path: &Path, version: i32, text: &str) {
        let uri = nvs_lsp::uri_of(path).expect("a scratch path is UTF-8");
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri.as_str(), "version": version },
                "contentChanges": [{ "text": text }],
            }),
        );
        self.wait_for(|message| {
            (notification(message, "textDocument/publishDiagnostics")
                .and_then(|params| params.get("version"))
                .and_then(Value::as_i64)
                == Some(i64::from(version)))
            .then_some(())
        });
    }

    /// [`change`](Self::change), and then returns the line the server logged with the change's
    /// work. The line is logged once the server takes its next message, so a request follows.
    fn counted_change(&mut self, path: &Path, version: i32, text: &str) -> String {
        self.change(path, version, text);
        let uri = nvs_lsp::uri_of(path).expect("a scratch path is UTF-8");
        self.next += 1;
        let id = RequestId::from(self.next);
        self.send(Message::Request(Request::new(
            id.clone(),
            "textDocument/documentSymbol".to_owned(),
            json!({ "textDocument": { "uri": uri.as_str() } }),
        )));
        let mut line = None;
        self.wait_for(|message| {
            if let Some(said) = notification(message, "window/logMessage")
                .and_then(|params| params.get("message"))
                .and_then(Value::as_str)
                .filter(|said| said.starts_with("message work: textDocument/didChange"))
            {
                line = Some(said.to_owned());
            }
            matches!(message, Message::Response(r) if r.id == id).then_some(())
        });
        line.expect("the server logged the change's work before it answered the next request")
    }

    /// Moves the server's idle clock past the long idle, waits for the line the server logs once
    /// the long idle freed its analysis state, and returns the process's live heap at rest then.
    fn long_idle(&mut self) -> i64 {
        self.notify(nvs_lsp::IDLE, json!({ "seconds": 630 }));
        self.wait_for(|message| {
            notification(message, "window/logMessage")
                .and_then(|params| params.get("message"))
                .and_then(Value::as_str)
                .filter(|line| line.starts_with(nvs_lsp::counting::LONG_IDLE))
                .map(|_| ())
        });
        live_at_rest()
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

/// The process's live heap once two readings in a row are equal. A thread the server stopped may
/// still be giving its last blocks back when the server logs its line.
fn live_at_rest() -> i64 {
    let start = Instant::now();
    let mut last = nvs_runtime::budget::process_live_bytes();
    loop {
        std::thread::sleep(Duration::from_millis(50));
        let now = nvs_runtime::budget::process_live_bytes();
        if now == last {
            return i64::try_from(now).expect("a live heap fits an i64");
        }
        assert!(
            start.elapsed() < BOUND,
            "the live heap did not come to rest within {BOUND:?}: last {last}, now {now}"
        );
        last = now;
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
    let _one = ONE_AT_A_TIME.write();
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
    let _one = ONE_AT_A_TIME.write();
    let dir = editor_tree();
    let mut editor = Editor::start(dir.root());
    editor.open(&dir.root().join("public/index.nvs"));
    let line = editor.short_idle();
    assert_eq!(figure(&line, "workers"), 0, "{line}");
}

/// The program every server case serves: `/` prints a word, and `/heavy` builds a long string
/// from many small ones, which fills its core's cache of freed blocks.
const SERVED: &str = "<?nvs
if (Core\\Request::path() == \"/heavy\") {
    string $text = '';
    int $i = 0;
    for (; $i < 20000; $i = $i + 1) {
        $text = $text . 'x';
    }
    echo Core\\Str::length($text);
} else {
    echo 'ok';
}
";

/// How long one wait for a server may take before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// A running `nvs serve app.nvs` over [`SERVED`], stopped and its directory removed on drop.
struct Served {
    child: Child,
    dir: PathBuf,
    data: nvs_repo::Scratch,
    addr: SocketAddr,
    stderr: Arc<Mutex<String>>,
    /// The path of the block dump at the last reading at rest, in a `blocks` build.
    dumped: Mutex<Option<PathBuf>>,
    /// [`ONE_AT_A_TIME`], shared, for as long as the server runs.
    _beside: RwLockReadGuard<'static, ()>,
}

impl Served {
    /// A server with no configuration, which starts in production mode.
    fn start(case: &str) -> Self {
        Self::start_with(case, None, SERVED)
    }

    /// A server whose `nvs.toml` starts it in development mode, with each log record on one
    /// line of JSON and the host [`Served::get`] sends allowed.
    fn developing(case: &str) -> Self {
        Self::start_with(
            case,
            Some(
                "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
                 [server]\ndevelopment_hosts = [\"example.com\"]\n",
            ),
            SERVED,
        )
    }

    /// A server over `program`, with `config` as its `nvs.toml` where there is one.
    fn start_with(case: &str, config: Option<&str>, program: &str) -> Self {
        Self::start_with_files(case, config, &[("app.nvs", program)])
    }

    /// A server over `app.nvs` among `files`, each a name and its text, with `config` as its
    /// `nvs.toml` where there is one.
    fn start_with_files(case: &str, config: Option<&str>, files: &[(&str, &str)]) -> Self {
        let beside = ONE_AT_A_TIME.read();
        // Named so the reload endpoint fits a socket path on every runner.
        let data = nvs_repo::scratch_private_for_socket("z", "run/serve-99999-1700000000000.new");
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cold-memory-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        for (name, text) in files {
            let path = dir.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("the program's directory is created");
            }
            std::fs::write(path, text).expect("the program is written");
        }
        if let Some(config) = config {
            std::fs::write(dir.join("nvs.toml"), config).expect("the configuration is written");
        }
        let blocks = dir.join("blocks");
        std::fs::create_dir_all(&blocks).expect("the dump folder is created");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data.path())
            // `--probe` makes the endpoint answer the `idle 1` line.
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0", "--probe"])
            .env("NVS_BLOCKS_DIR", &blocks)
            .current_dir(&dir)
            // A recorded run of this test binary sets the footprint log. The server's recorder
            // keeps each distinct line it wrote, so a run that reads more paths keeps more
            // bytes, and two rests would differ by the recorder's set: 5,034 bytes at a gate.
            .env_remove("NVS_FOOTPRINT_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let stderr = Arc::new(Mutex::new(String::new()));
        let err_pipe = child.stderr.take().expect("standard error is piped");
        let collected = Arc::clone(&stderr);
        std::thread::spawn(move || {
            for line in BufReader::new(err_pipe).lines().map_while(Result::ok) {
                let mut all = collected.lock();
                all.push_str(&line);
                all.push('\n');
            }
        });
        let out_pipe = child.stdout.take().expect("standard output is piped");
        let (sent, bound) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            for line in BufReader::new(out_pipe).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix("listening on http://") {
                    let _ = sent.send(rest.split_whitespace().next().unwrap_or("").to_owned());
                }
            }
        });
        let Ok(addr) = bound.recv_timeout(nvs_test::serve::BOOT) else {
            let _ = child.kill();
            let said = stderr.lock().clone();
            panic!("`nvs serve` did not listen: {said}");
        };
        Self {
            child,
            dir,
            data,
            addr: addr.parse().expect("the printed address"),
            stderr,
            dumped: Mutex::new(None),
            _beside: beside,
        }
    }

    /// The path of the block dump at the last reading at rest, `None` outside a `blocks` build.
    fn dumped(&self) -> Option<PathBuf> {
        self.dumped.lock().clone()
    }

    /// In a `blocks` build, dumps the server's live blocks and keeps the dump's path.
    fn dump(&self) {
        if cfg!(feature = "blocks") {
            let reply = self.line("blocks 1");
            let path = reply["path"]
                .as_str()
                .unwrap_or_else(|| panic!("the dump is written: {reply}"));
            *self.dumped.lock() = Some(PathBuf::from(path));
        }
    }

    /// Prints what the dumps at `before` and at the last reading say about `readings` that grew, in a
    /// `blocks` build where both exist. Otherwise nothing.
    #[cfg_attr(
        feature = "blocks",
        expect(
            clippy::print_stderr,
            reason = "the sites print beside the failure that names the case"
        )
    )]
    fn report(&self, case: &str, readings: &[i64], before: Option<PathBuf>) {
        #[cfg(feature = "blocks")]
        if nvs_test::growth::grew(readings)
            && let (Some(before), Some(after)) = (before, self.dumped())
        {
            eprintln!(
                "{case} grew, readings {readings:?}:\n{}",
                nvs_runtime::blocks::diff(&before, &after)
            );
        }
        #[cfg(not(feature = "blocks"))]
        let _ = (case, readings, before);
    }

    fn said(&self) -> String {
        self.stderr.lock().clone()
    }

    /// The first line standard error wrote after its first `from` bytes that contains `what`,
    /// and where that line ends. Waits for the line, and fails after [`BOUND`].
    fn logged(&self, what: &str, from: usize) -> (String, usize) {
        let start = Instant::now();
        loop {
            let said = self.said();
            let mut at = from;
            for line in said.get(from..).unwrap_or_default().split_inclusive('\n') {
                at += line.len();
                if line.contains(what) {
                    return (line.trim_end().to_owned(), at);
                }
            }
            assert!(
                start.elapsed() < BOUND,
                "no `{what}` record after byte {from}: {said}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// This server's reload endpoint in `run/`, once it is open.
    fn endpoint(&self) -> PathBuf {
        let prefix = format!("serve-{}-", self.child.id());
        let run = self.data.join("run");
        let start = Instant::now();
        loop {
            let found = std::fs::read_dir(&run).ok().and_then(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .find(|path| {
                        path.file_name()
                            .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
                            && path.extension().is_none_or(|ext| ext != "new")
                    })
            });
            if let Some(found) = found {
                return found;
            }
            assert!(
                start.elapsed() < BOUND,
                "the reload endpoint did not open: {}",
                self.said()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sends `line` on the reload endpoint and returns its JSON reply.
    fn line(&self, line: &str) -> Value {
        let mut connection =
            nvs_host::endpoint::connect(&self.endpoint()).unwrap_or_else(|error| {
                panic!("the endpoint is not reached: {error}\n{}", self.said())
            });
        connection
            .write_all(format!("{line}\n").as_bytes())
            .expect("the line is sent");
        let mut reply = String::new();
        BufReader::new(connection)
            .read_line(&mut reply)
            .expect("the reply is read");
        serde_json::from_str(&reply)
            .unwrap_or_else(|error| panic!("{reply:?} is not JSON: {error}\n{}", self.said()))
    }

    /// Moves the server's idle clock forward by `seconds`, and returns how many serving cores
    /// read the moved clock and how many of them rest.
    fn skip(&self, seconds: u32) -> (u64, u64, u64) {
        let reply = self.line(&format!("idle 1 {seconds}"));
        let figure = |name: &str| {
            reply[name]
                .as_u64()
                .unwrap_or_else(|| panic!("the reply {reply} names its {name}"))
        };
        (figure("cores"), figure("answered"), figure("resting"))
    }

    /// Moves the idle clock past the short idle until every serving core rests, and fails if
    /// one does not. A core that ended a turn of work as the clock moved starts its quiet clock
    /// at the moved time, so a second move is allowed.
    fn rest_every_core(&self) -> u64 {
        let mut last = (0, 0, 0);
        for _ in 0..2 {
            last = self.skip(30);
            let (cores, answered, resting) = last;
            assert!(cores > 0, "the server has a serving core: {}", self.said());
            assert_eq!(
                answered,
                cores,
                "every core read the moved clock: {}",
                self.said()
            );
            if resting == cores {
                return cores;
            }
        }
        panic!(
            "after the short idle {} of {} cores rest: {}",
            last.2,
            last.0,
            self.said()
        );
    }

    /// `GET path` on a new connection, and the body of the answer.
    fn get(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(self.addr).expect("the server takes a connection");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        stream
            .write_all(
                format!("GET {path} HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .expect("the request is sent");
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or_default()
            .to_owned()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// After the short idle, each server worker has called `release_pooled_blocks`.
#[test]
fn an_idle_server_worker_returns_its_cached_blocks() {
    let served = Served::start("idle-worker");
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    served.rest_every_core();
}

/// A heavy request fills its worker's cache. After the short idle the cache is empty again.
#[test]
fn a_heavy_request_leaves_no_cached_blocks_once_its_worker_is_idle() {
    let served = Served::start("heavy-request");
    assert_eq!(served.get("/heavy"), "20000", "{}", served.said());
    // No core has gone 30 s without work yet, so without a move of the clock none rests.
    let (cores, answered, resting) = served.skip(0);
    assert_eq!(answered, cores, "{}", served.said());
    assert!(
        resting < cores,
        "{resting} of {cores} cores rest right after a request: {}",
        served.said()
    );
    served.rest_every_core();
    // A core rests once, and again only after more work.
    assert_eq!(served.get("/heavy"), "20000", "{}", served.said());
    served.rest_every_core();
}

/// A burst of every operation kind, then the long idle: the live heap is back at the baseline
/// taken at the first long idle. The burst is one event, so the two readings are judged once.
#[test]
fn after_the_long_idle_the_live_heap_is_back_at_the_baseline() {
    let _one = ONE_AT_A_TIME.write();
    let dir = editor_tree();
    let mut editor = Editor::start(dir.root());
    let index = dir.root().join("public/index.nvs");
    let text = std::fs::read_to_string(&index).expect("the tree's file is there");
    editor.open(&index);
    let tool = dir.root().join("tools/tool1.nvs");
    let lib = dir.root().join("tools/lib2.nvs");
    let lib_uri = nvs_lsp::uri_of(&lib).expect("a scratch path is UTF-8");
    let lib_text = std::fs::read_to_string(&lib).expect("the tree's file is there");
    let baseline = editor.long_idle();
    // The burst: an edit that adds a type and is undone, a request, another program opened
    // and closed, and a file changed on disk. Every value the test keeps is made before the
    // baseline, so the two readings count the same test state.
    editor.change(&index, 2, &text.replace("value(3)", "value(3) . 'x'"));
    editor.change(&index, 3, &text);
    editor.call(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": nvs_lsp::uri_of(&index).expect("UTF-8").as_str() } }),
    );
    editor.open(&tool);
    editor.close(&tool);
    dir.write(
        "tools/lib2.nvs",
        "<?nvs

function tool2(int $n): int
{
    return $n;
}
",
    );
    editor.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": lib_uri.as_str(), "type": 2 }] }),
    );
    // The file changes back, so both readings are of the same tree.
    dir.write("tools/lib2.nvs", &lib_text);
    editor.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": lib_uri.as_str(), "type": 2 }] }),
    );
    let after = editor.long_idle();
    assert_flat(&[("a burst of every kind", vec![baseline, after])]);
}

/// Bursts that walk two sets of files in turn, each burst followed by the long idle: the rest
/// does not grow with the rounds. Opening a library file makes it an entry of the index, and the
/// long idle gives its files back to the program that reads them. Each walk opens a file, asks
/// what an editor shows of it, types into a method and closes it, as `bun nv lsp-start --walk`
/// does.
#[test]
fn walks_of_other_files_leave_the_rest_where_it_was() {
    let rests = walk_rests(&[
        &["src/Base.nvs", "src/Helper.nvs", "tools/lib0.nvs"],
        &["src/Part.nvs", "tools/lib1.nvs", "tools/lib2.nvs"],
    ]);
    assert_flat(&[("walks of two sets of files", rests)]);
}

/// A walk of a class that no class extends, then of the class `Part` extends: the rest does not
/// grow with the rounds. Only the second walk copies the lenders, so before the long idle gave
/// them one layout, the first rest was 1336 bytes above every later one on Windows.
#[test]
fn walks_of_one_library_file_and_then_another_leave_the_rest_where_it_was() {
    let rests = walk_rests(&[&["src/Helper.nvs"], &["src/Base.nvs"]]);
    assert_flat(&[("walks of one library file and then another", rests)]);
}

/// Walks `sets` in turn, [`LAST_RUN`] rounds, each followed by the long idle, and returns the
/// rest after each round [`READ_AFTER`] names. Every round it names is even, so each reading
/// follows a walk of the same set.
fn walk_rests(sets: &[&[&str]]) -> Vec<i64> {
    let _one = ONE_AT_A_TIME.write();
    let dir = editor_tree();
    let mut editor = Editor::start(dir.root());
    let mut version = 1;
    // The live heap read is the whole process's, this list included, so the list has its room
    // before the first reading.
    let mut rests = Vec::with_capacity(READ_AFTER.len());
    for round in 1..=LAST_RUN {
        for file in sets[round % sets.len()] {
            let path = dir.root().join(file);
            let text = std::fs::read_to_string(&path).expect("the tree's file is there");
            let document = json!({ "uri": nvs_lsp::uri_of(&path).expect("UTF-8").as_str() });
            editor.open(&path);
            for method in [
                "textDocument/documentSymbol",
                "textDocument/semanticTokens/full",
                "textDocument/codeLens",
            ] {
                editor.call(method, json!({ "textDocument": document }));
            }
            let position = json!({ "line": 2, "character": 10 });
            for method in [
                "textDocument/hover",
                "textDocument/documentHighlight",
                "textDocument/definition",
            ] {
                editor.call(
                    method,
                    json!({ "textDocument": document, "position": position }),
                );
            }
            let at = text.find("{\n").expect("a body opens") + 1;
            for typed in 1..=4 {
                version += 1;
                let now = format!("{}{}{}", &text[..at], &"int $"[..typed], &text[at..]);
                editor.change(&path, version, &now);
                editor.call(
                    "textDocument/completion",
                    json!({ "textDocument": document, "position": position }),
                );
            }
            version += 1;
            editor.change(&path, version, &text);
            editor.close(&path);
        }
        let rest = editor.long_idle();
        if READ_AFTER.contains(&round) {
            rests.push(rest);
        }
    }
    rests
}

/// The first change after the long idle checks the same files a change in a warm process does.
#[test]
fn the_change_after_a_long_idle_does_the_work_a_warm_one_does() {
    let _one = ONE_AT_A_TIME.write();
    let dir = editor_tree();
    let mut editor = Editor::start(dir.root());
    let index = dir.root().join("public/index.nvs");
    let part = dir.root().join("src/Part.nvs");
    let text = std::fs::read_to_string(&part).expect("the tree's file is there");
    editor.open(&index);
    editor.open(&part);
    // A body edit of the library class, warm.
    let warm = editor.counted_change(&part, 2, &text.replace("twice($n)", "twice($n + 1)"));
    editor.long_idle();
    let cold = editor.counted_change(&part, 3, &text.replace("twice($n)", "twice($n + 2)"));
    assert_eq!(
        checked(&cold),
        checked(&warm),
        "the change after the long idle: {cold}\nthe same change warm: {warm}"
    );
}

/// Every `checked=` figure of a work line, in order: the index's and the thread's.
fn checked(line: &str) -> Vec<usize> {
    line.split(' ')
        .filter_map(|part| part.strip_prefix("checked="))
        .map(|number| number.trim_end_matches(';').parse().expect("a count"))
        .collect()
}

/// The count `field` of a JSON log record, written as `"field":N`.
fn recorded(record: &str, field: &str) -> usize {
    let at = format!("\"{field}\":");
    let rest = &record[record
        .find(&at)
        .unwrap_or_else(|| panic!("the record has no `{field}` count: {record}"))
        + at.len()..];
    rest.chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("`{field}` is a whole number: {record}"))
}

/// Moves the server's idle clock past the long idle, and returns its `program unloaded`
/// record and where that record ends on standard error. It returns once the pass that unloaded
/// the program ended its collect, which the `rests` count of a `heap 1` reading shows, and
/// every serving core rests.
///
/// A core that ran a turn of work as the clock moved does not rest at that move, and its
/// blocking pool and the pool's thread stay until it rests. A test that compares two rests read
/// 365 bytes more at one of them, about once in twenty runs of six copies at once. So the last
/// step moves the clock past the short idle until every core rests ([`Served::rest_every_core`]).
fn unload(served: &Served) -> (String, usize) {
    let from = served.said().len();
    let rests = || {
        served.line("heap 1")["rests"]
            .as_u64()
            .unwrap_or_else(|| panic!("the reply has the rests: {}", served.said()))
    };
    let before = rests();
    let (cores, answered, _) = served.skip(630);
    assert_eq!(answered, cores, "{}", served.said());
    let unloaded = served.logged("program unloaded", from);
    let start = Instant::now();
    while rests() == before {
        assert!(
            start.elapsed() < BOUND,
            "the pass that unloaded the program did not end: {}",
            served.said()
        );
        std::thread::sleep(POLL);
    }
    served.rest_every_core();
    unloaded
}

/// A program no request used for the long idle leaves the unit table, and the long idle freed
/// the kept front end before it.
#[test]
fn a_program_unused_for_the_long_idle_is_unloaded() {
    let served = Served::developing("unloaded");
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    let (unloaded, _) = unload(&served);
    assert!(unloaded.contains("app.nvs"), "{unloaded}");
    for field in ["units", "traces", "interner"] {
        assert_eq!(recorded(&unloaded, field), 0, "{field}: {unloaded}");
    }
}

/// A program a `[[schedule]]` entry names stays loaded past the time that unloads a program no
/// request used. The entry runs once at the start, which loads its program, and the long idle
/// then unloads the served program alone: its record counts the one unit the job still has.
#[test]
fn a_program_a_schedule_names_is_not_unloaded_for_being_idle() {
    let served = Served::start_with_files(
        "scheduled-stays",
        Some(
            "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
             [capabilities.script]\nspawn = [\"jobs/\"]\n\n\
             [server]\ndevelopment_hosts = [\"example.com\"]\n\n\
             [[schedule]]\nname = \"warm\"\non = \"start\"\nscript = \"jobs/tick.nvs\"\n\
             scope = \"host\"\n",
        ),
        &[("app.nvs", SERVED), ("jobs/tick.nvs", "<?nvs\nreturn 1;\n")],
    );
    let mut from = 0;
    loop {
        let (loaded, at) = served.logged("program loaded", from);
        if loaded.contains("tick.nvs") {
            break;
        }
        from = at;
    }
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    let from = served.said().len();
    let (unloaded, _) = unload(&served);
    assert!(unloaded.contains("app.nvs"), "{unloaded}");
    assert_eq!(recorded(&unloaded, "units"), 1, "{unloaded}");
    let said = served.said();
    assert!(
        !said[from..]
            .lines()
            .any(|line| line.contains("program unloaded") && line.contains("tick.nvs")),
        "the scheduled program was unloaded: {said}"
    );
}

/// An idle server with no `[[schedule]]` entry makes no ticker pass until a reload. The ticker
/// waits for a reload or the stop with no deadline, so its count of passes stays still for
/// [`NO_PASS`], which holds three of the old once-a-second passes. A reload then wakes it once.
///
/// The window is a wait on time, because it shows that nothing happens. A slow runner makes no
/// more passes than a fast one, so the wait cannot make the case fail.
#[test]
fn a_server_with_no_schedule_runs_no_ticker() {
    let served = Served::developing("no-ticker");
    let ticks = || {
        served.line("heap 1")["ticks"]
            .as_u64()
            .unwrap_or_else(|| panic!("the reply has the ticks: {}", served.said()))
    };
    let start = Instant::now();
    while ticks() == 0 {
        assert!(
            start.elapsed() < BOUND,
            "the ticker made no first pass: {}",
            served.said()
        );
        std::thread::sleep(POLL);
    }
    let before = ticks();
    std::thread::sleep(NO_PASS);
    assert_eq!(
        ticks(),
        before,
        "the idle ticker made a pass: {}",
        served.said()
    );
    served.line("reload 1");
    let start = Instant::now();
    while ticks() == before {
        assert!(
            start.elapsed() < BOUND,
            "the reload did not wake the ticker: {}",
            served.said()
        );
        std::thread::sleep(POLL);
    }
}

/// How long [`a_server_with_no_schedule_runs_no_ticker`] watches an idle ticker.
const NO_PASS: Duration = Duration::from_millis(3500);

/// The next request to an unloaded program compiles it with the front end and the code of
/// every unchanged file read from the store, and answers as before.
#[test]
fn an_unloaded_program_answers_its_next_request_from_the_store() {
    let served = Served::developing("reloaded");
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    let (_, after) = unload(&served);
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    let (loaded, _) = served.logged("program loaded", after);
    for field in ["checked", "lowered", "emitted"] {
        assert_eq!(recorded(&loaded, field), 0, "{field}: {loaded}");
    }
    assert_eq!(recorded(&loaded, "units"), 1, "{loaded}");
}

/// The load after an unload keeps the stamp each file had before its read, and its text. So
/// the first edit after the load reads and hashes what the same edit reads and hashes before the
/// unload: the edited file alone, and no unchanged file of the program.
#[test]
fn the_first_check_after_an_unload_reads_no_file() {
    let tree = FirstEdit::start("first-check");
    let warm = tree.edit("'warm'");
    let (_, after) = unload(&tree.served);
    assert_eq!(tree.served.get("/"), "warmokok", "{}", tree.served.said());
    let (loaded, _) = tree.served.logged("program loaded", after);
    assert_eq!(
        recorded(&loaded, "checked"),
        0,
        "a load from the store: {loaded}"
    );
    let first = tree.edit("'cold'");
    assert_eq!(tree.served.get("/"), "coldokok", "{}", tree.served.said());
    assert_eq!(
        recorded(&first, "hashed"),
        recorded(&warm, "hashed"),
        "the first edit after the load: {first}\nthe same edit warm: {warm}\n{}",
        tree.served.said()
    );
    assert!(
        recorded(&first, "hashed") < FIRST_EDIT_NAMES.len(),
        "the unchanged files are not read again: {first}"
    );
}

/// The first edit after a load from the store reads each stored part it needs once: the list
/// of check records of every file and the record of every unchanged file, the lowered part of
/// every file and the one the edited file had, the program's own part, and the code list of the
/// edited program. The code of every unchanged file is the code the load placed, so it reads no
/// code entry. A second read of any one of them is past the bound.
///
/// The watcher may name the same write after the reload's compile began. That event stops the
/// compile at its next stop point, and the next compile reuses what the stopped one finished. So
/// a record that lowered no file comes after a `program compile stopped` record, and each of the
/// two compiles is held to the bound.
#[test]
fn the_first_edit_after_an_unload_reads_each_stored_part_at_most_once() {
    let tree = FirstEdit::start("first-edit");
    assert_eq!(tree.served.get("/"), "okokok", "{}", tree.served.said());
    let (_, after) = unload(&tree.served);
    assert_eq!(tree.served.get("/"), "okokok", "{}", tree.served.said());
    tree.served.logged("program loaded", after);
    let from = tree.served.said().len();
    let first = tree.edit("'cold'");
    assert_eq!(tree.served.get("/"), "coldokok", "{}", tree.served.said());
    let files = FIRST_EDIT_NAMES.len() + 1;
    let lowered = recorded(&first, "lowered");
    assert!(
        lowered <= 1,
        "the edited file alone: {first}\n{}",
        tree.served.said()
    );
    let stopped = (lowered == 0).then(|| tree.served.logged("program compile stopped", from).0);
    for compile in stopped.iter().chain([&first]) {
        assert!(
            recorded(compile, "store_reads") <= 3 * files + 2,
            "each stored part at most once: {compile}\n{}",
            tree.served.said()
        );
    }
}

/// The classes of [`FirstEdit`]'s program, each in a file of its own.
const FIRST_EDIT_NAMES: [&str; 6] = ["Greeting", "One", "Two", "Three", "Four", "Five"];

/// A server of a program of seven files, whose answer is `Greeting::text()` and two others,
/// and an edit of `Greeting.nvs` that a reload checks.
struct FirstEdit {
    served: Served,
}

impl FirstEdit {
    fn class(name: &str) -> String {
        format!(
            "<?nvs\nclass {name}\n{{\n    public static function text(): string\n    {{\n        \
             return 'ok';\n    }}\n}}\n"
        )
    }

    fn start(case: &str) -> Self {
        let files: Vec<(String, String)> = FIRST_EDIT_NAMES
            .iter()
            .map(|name| (format!("{name}.nvs"), Self::class(name)))
            .collect();
        let app = format!(
            "<?nvs\n{}echo Greeting::text() . One::text() . Five::text();\n",
            FIRST_EDIT_NAMES
                .iter()
                .map(|name| format!("require '{name}.nvs';\n"))
                .collect::<String>()
        );
        let mut listed: Vec<(&str, &str)> = vec![("app.nvs", &app)];
        listed.extend(
            files
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str())),
        );
        // The timed pass runs once a minute, so the watcher or the reload starts each round.
        // A stopped compile's record is at the `debug` level.
        let served = Served::start_with_files(
            case,
            Some(
                "[mode]\ndefault = \"development\"\n\n\
                 [log]\nformat = \"json\"\nlevel = \"debug\"\n\n\
                 [opcache]\nrevalidate_freq = \"1m\"\n\n\
                 [server]\ndevelopment_hosts = [\"example.com\"]\n",
            ),
            &listed,
        );
        assert_eq!(served.get("/"), "okokok", "{}", served.said());
        Self { served }
    }

    /// Writes `Greeting.nvs` with `answer` and returns the `program reloaded` record.
    fn edit(&self, answer: &str) -> String {
        let from = self.served.said().len();
        std::fs::write(
            self.served.dir.join("Greeting.nvs"),
            Self::class("Greeting").replace("'ok'", answer),
        )
        .expect("the edit is written");
        // The watches of a program loaded from the store are set by the pass its load starts,
        // so an edit right after the load may come before them. The reload checks either way.
        self.served.line("reload 1");
        self.served.logged("program reloaded", from).0
    }
}

/// An edit written after the long idle unloaded the program reaches the next request, which
/// compiles the program. `script`'s `a_compile_a_request_makes_is_not_charged_to_the_request`
/// proves that compile is not charged to the request's memory limit.
#[test]
fn an_edit_after_the_long_idle_reaches_the_next_request() {
    let served = Served::developing("edited-cold");
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    unload(&served);
    std::fs::write(
        served.dir.join("app.nvs"),
        SERVED.replace("echo 'ok';", "echo 'edited';"),
    )
    .expect("the edit is written");
    assert_eq!(served.get("/"), "edited", "{}", served.said());
}

/// The live heap at rest: two readings in a row, each taken once every serving core rests, are
/// equal. A second reading is needed because a core that ran a blocking job ends its pool at a
/// later wait than its rest.
fn live_once_rested(served: &Served) -> i64 {
    let mut last = rested_reading(served);
    for _ in 0..REREADS {
        let now = rested_reading(served);
        if now == last {
            served.dump();
            return now;
        }
        last = now;
    }
    panic!(
        "the live heap changed at each of {REREADS} rests, last {last}: {}",
        served.said()
    );
}

/// The live heap once every serving core rests. An `idle 1 0` line moves the clock by nothing
/// and says how many cores rest, and only a core that ran work since its rest needs
/// [`Served::rest_every_core`]. The line also wakes the compile check, whose pass allocates while
/// it runs, so a reading beside a pass is taken again. A `heap 1` line wakes nothing, so two equal
/// readings in a row are settled.
fn rested_reading(served: &Served) -> i64 {
    let (cores, answered, resting) = served.skip(0);
    if cores == 0 || answered != cores || resting != cores {
        served.rest_every_core();
    }
    let start = Instant::now();
    let live = || {
        loop {
            let reply = served.line("heap 1");
            if reply["passing"] == false {
                return reply["live"]
                    .as_i64()
                    .unwrap_or_else(|| panic!("the reply has the live bytes: {}", served.said()));
            }
            assert!(
                start.elapsed() < BOUND,
                "the compile check's pass did not end: {}",
                served.said()
            );
        }
    };
    let mut last = live();
    loop {
        let now = live();
        if now == last {
            return now;
        }
        last = now;
        assert!(
            start.elapsed() < BOUND,
            "the live heap did not settle: {}",
            served.said()
        );
    }
}

/// How many readings at rest [`live_once_rested`] takes before two in a row must have been equal.
const REREADS: usize = 20;

/// The time between two readings of the `rests` count in [`unload`].
const POLL: Duration = Duration::from_millis(20);

/// The first request after an unload compiles the program on the core that takes it, and that
/// core keeps nothing of it: the rest does not grow with the rounds. The server serves on two cores, and each round sends requests at
/// once, so either core may compile. The program's file watches are set by the watch thread,
/// so no core waits on the file watcher.
#[test]
fn a_first_request_after_an_unload_grows_nothing_on_any_core() {
    let served = Served::start_with(
        "unload-cores",
        Some(
            "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
             [server]\ndevelopment_hosts = [\"example.com\"]\nworkers = 2\n",
        ),
        SERVED,
    );
    let round = || {
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert_eq!(served.get("/"), "ok", "{}", served.said()));
            }
        });
        unload(&served);
    };
    // The first rounds make what the process keeps once, such as the store's files.
    let mut readings = Vec::with_capacity(READ_AFTER.len());
    let mut first = None;
    for run in 1..=LAST_RUN {
        round();
        if READ_AFTER.contains(&run) {
            readings.push(live_once_rested(&served));
            if first.is_none() {
                first = served.dumped();
            }
        }
    }
    served.report("the rounds", &readings, first);
    assert_flat(&[("a first request after an unload", readings)]);
}

/// The program [`a_long_idle_after_many_programs_leaves_the_rest_of_a_few`] serves. `/few`
/// runs two job programs and `/many` runs twelve, each with `spawn script`, and both print how
/// many ended well.
fn spawning() -> String {
    let mut program = String::from("<?nvs\nint $ok = 0;\n");
    for (route, jobs) in [("few", 2), ("many", 12)] {
        program.push_str(&format!("if (Core\\Request::path() == \"/{route}\") {{\n"));
        for job in 1..=jobs {
            program.push_str(&format!(
                "    var ${route}{job} = await spawn script 'jobs/j{job}.nvs' with(output: 'capture');\n    \
                 if (${route}{job}->ok) {{\n        $ok = $ok + 1;\n    }}\n"
            ));
        }
        program.push_str("}\n");
    }
    program.push_str("echo $ok;\n");
    program
}

/// The long idle keeps nothing of the programs it unloaded: no room in the tables of loaded
/// programs, no path, and no file watch. The server runs two job programs, rests, then runs
/// twelve at once and rests again. Each rest unloads every program, so the two rests are judged
/// as one event. Before the fix, the second rest kept 2881 bytes: the room of the tables and
/// of the watcher's sets, and one path per unloaded program. The server serves on one core,
/// because a core's first compile makes 48 bytes of per-thread state there.
#[test]
fn a_long_idle_after_many_programs_leaves_the_rest_of_a_few() {
    let program = spawning();
    let jobs: Vec<(String, &str)> = (1..=12)
        .map(|job| (format!("jobs/j{job}.nvs"), "<?nvs\nreturn 1;\n"))
        .collect();
    let mut files: Vec<(&str, &str)> = vec![("app.nvs", program.as_str())];
    files.extend(jobs.iter().map(|(name, text)| (name.as_str(), *text)));
    let served = Served::start_with_files(
        "many-programs",
        Some(
            "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
             [capabilities.script]\nspawn = [\"jobs/\"]\n\n\
             [server]\ndevelopment_hosts = [\"example.com\"]\nworkers = 1\n",
        ),
        &files,
    );
    // The first two rounds make what the process keeps once, such as the store's files.
    for _ in 0..2 {
        assert_eq!(served.get("/few"), "2", "{}", served.said());
        unload(&served);
    }
    let few = live_once_rested(&served);
    let first = served.dumped();
    assert_eq!(served.get("/many"), "12", "{}", served.said());
    unload(&served);
    let readings = vec![few, live_once_rested(&served)];
    served.report("twelve programs", &readings, first);
    assert_flat(&[("twelve programs after two", readings)]);
}

/// The first database connection and the first job a server runs after its first long idle
/// leave nothing at the next long idle, judged as one event. The core closes its pooled connection there and frees
/// the pool's room, the job's app folder is forgotten, and neither the data folder's reserved
/// folders nor SQLite's session statements are made on first use. Before the fix, `bun nv
/// serve-mem --copies 16` stepped by 1312 bytes at the rest after its first scheduled job.
#[test]
fn the_first_connection_and_job_leave_nothing_at_the_long_idle() {
    let program = "<?nvs\nif (Core\\Request::path() == \"/db\") {\n    \
                   var $db = Core\\Db::connect('notes');\n    \
                   $db->execute('create table if not exists notes (id integer primary key)', []);\n    \
                   var $job = await spawn script 'jobs/j1.nvs' with(output: 'capture');\n}\n\
                   echo \"ok\";\n";
    let served = Served::start_with_files(
        "first-connection",
        Some(
            "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
             [capabilities.script]\nspawn = [\"jobs/\"]\n\n\
             [db.notes]\ndriver = \"sqlite\"\npath = \":memory:\"\n\n\
             [capabilities.db]\nconnect = [\"notes\"]\n\n\
             [server]\ndevelopment_hosts = [\"example.com\"]\nworkers = 1\n",
        ),
        &[("app.nvs", program), ("jobs/j1.nvs", "<?nvs\nreturn 1;\n")],
    );
    // The first two rounds compile the program and make what the process keeps once.
    for _ in 0..2 {
        assert_eq!(served.get("/"), "ok", "{}", served.said());
        unload(&served);
    }
    let before = live_once_rested(&served);
    let first = served.dumped();
    assert_eq!(served.get("/db"), "ok", "{}", served.said());
    unload(&served);
    let readings = vec![before, live_once_rested(&served)];
    served.report("the first connection and job", &readings, first);
    assert_flat(&[("the first connection and job", readings)]);
}

/// After the long idle unloaded a program of two files, an edit to one of them lowers that
/// file alone: the other file's lowered part and the program's own come from the store.
#[test]
fn an_edit_after_an_unload_lowers_only_the_edited_file() {
    let lib = "<?nvs\nclass Greeting\n{\n    public static function text(): string\n    {\n        \
               return 'ok';\n    }\n}\n";
    let served = Served::start_with_files(
        "lowered-one",
        Some(
            "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
             [server]\ndevelopment_hosts = [\"example.com\"]\n",
        ),
        &[
            (
                "app.nvs",
                "<?nvs\nrequire 'lib.nvs';\necho Greeting::text();\n",
            ),
            ("lib.nvs", lib),
        ],
    );
    assert_eq!(served.get("/"), "ok", "{}", served.said());
    let (_, after) = unload(&served);
    std::fs::write(served.dir.join("lib.nvs"), lib.replace("'ok'", "'edited'"))
        .expect("the edit is written");
    assert_eq!(served.get("/"), "edited", "{}", served.said());
    let (loaded, _) = served.logged("program loaded", after);
    assert_eq!(recorded(&loaded, "lowered"), 1, "{loaded}");
}

/// A loopback peer that runs `talk` on each connection it accepts. It returns its port, a
/// channel that gets each connection's end, and how many connections it accepted. `talk`
/// returns once the client closed the connection.
fn peer(
    talk: fn(&mut BufReader<TcpStream>, &mut TcpStream) -> std::io::Result<()>,
) -> (
    u16,
    crossbeam_channel::Receiver<Result<(), String>>,
    Arc<Mutex<usize>>,
) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the peer binds a port");
    let port = listener.local_addr().expect("the peer's address").port();
    let (sent, ended) = crossbeam_channel::unbounded();
    let accepted = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&accepted);
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            *counted.lock() += 1;
            let sent = sent.clone();
            std::thread::spawn(move || {
                let ended = stream
                    .set_read_timeout(Some(BOUND))
                    .and_then(|()| stream.try_clone())
                    .and_then(|mut writer| talk(&mut BufReader::new(stream), &mut writer));
                let _ = sent.send(ended.map_err(|error| error.to_string()));
            });
        }
    });
    (port, ended, accepted)
}

/// Answers each `GET` with `ok` and keeps the connection open for the next one.
fn answer_http(reader: &mut BufReader<TcpStream>, writer: &mut TcpStream) -> std::io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line == "\r\n" {
            writer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")?;
        }
    }
}

/// Accepts every command and every message of an SMTP session.
fn answer_smtp(reader: &mut BufReader<TcpStream>, writer: &mut TcpStream) -> std::io::Result<()> {
    writer.write_all(b"220 example.com\r\n")?;
    let mut line = String::new();
    let mut message = false;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let reply: &[u8] = if message {
            if line != ".\r\n" {
                continue;
            }
            message = false;
            b"250 ok\r\n"
        } else if line.starts_with("DATA") {
            message = true;
            b"354 go on\r\n"
        } else if line.starts_with("QUIT") {
            b"221 bye\r\n"
        } else {
            b"250 ok\r\n"
        };
        writer.write_all(reply)?;
    }
}

/// The HTTP client's pool and the pool the database, LDAP, mail and file transfer share each
/// close a connection that stayed idle past the pool's idle time, with no request to make, so an
/// idle pool holds no connection. Mail is the shared pool's case here: its idle time is 30 s,
/// and the shared pool closes every kind's connection the same way. The block writes more
/// `connections` than any runner has cores, so every core keeps its session.
#[test]
fn every_pool_closes_a_connection_idle_past_its_idle_time() {
    let (http, http_ended, http_accepted) = peer(answer_http);
    let (smtp, smtp_ended, smtp_accepted) = peer(answer_smtp);
    let config = format!(
        "[capabilities.net]\nconnect = [\"127.0.0.1\"]\ninternal = [\"127.0.0.1\"]\n\n\
         [mail.shop]\nhost = \"127.0.0.1\"\nport = {smtp}\ntls = \"none\"\n\
         from = \"shop@example.com\"\ntimeout = \"5s\"\n\n\
         [mail.shop.limits]\nconnections = 1024\n\n\
         [capabilities.mail]\nsend = [\"shop\"]\n"
    );
    let program = format!(
        "<?nvs\n\
         Core\\Http\\Response $first = Core\\Http\\Client::get('http://127.0.0.1:{http}/');\n\
         Core\\Http\\Response $second = Core\\Http\\Client::get('http://127.0.0.1:{http}/');\n\
         Core\\Mail::send('shop', ['anna@example.com'], 'Hello', 'Hello');\n\
         Core\\Mail::send('shop', ['anna@example.com'], 'Hello', 'Hello');\n\
         echo $first->status(), ' ', $second->status(), ' sent';\n"
    );
    let served = Served::start_with("pools", Some(&config), &program);
    assert_eq!(served.get("/"), "200 200 sent", "{}", served.said());
    let accepted = |count: &Arc<Mutex<usize>>| *count.lock();
    assert_eq!(
        accepted(&http_accepted),
        1,
        "two calls share one connection"
    );
    assert_eq!(
        accepted(&smtp_accepted),
        1,
        "two messages share one session"
    );
    assert!(
        http_ended.try_recv().is_err() && smtp_ended.try_recv().is_err(),
        "a pool keeps a connection within its idle time"
    );
    let (cores, answered, _) = served.skip(31);
    assert_eq!(answered, cores, "{}", served.said());
    for (pool, ended) in [("HTTP client", http_ended), ("mail", smtp_ended)] {
        ended
            .recv_timeout(BOUND)
            .unwrap_or_else(|_| {
                panic!(
                    "the {pool} pool kept its idle connection: {}",
                    served.said()
                )
            })
            .unwrap_or_else(|error| panic!("the {pool} peer failed: {error}"));
    }
}
