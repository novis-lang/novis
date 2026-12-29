//! No `nvs serve` operation, and no pass of `nvs test --watch`, makes the process's live heap
//! grow with the number of runs (`rule:programs/memory-comes-back-to-its-baseline`).
//!
//! Each server case starts the built `nvs serve` over a small program of its own, and reads the
//! server's live heap with the reload endpoint's `heap 1` line, as `capture_window.rs` does. A
//! reading includes the endpoint's own connection. A watched test run has no endpoint, so under `NVS_TEST_HEAP` it prints `heap <N>` to standard
//! error after each pass, and [`a_watched_test_run_grows_nothing`] reads that line.
//!
//! An operation kind starts just after a long idle ([`Served::past_the_long_idle`]), with the
//! program loaded again, and runs twice to warm up and 200 times more. The heap is read at rest
//! ([`Served::at_rest`]) after each run [`nvs_test::growth::READ_AFTER`] names, and the kind grew
//! when its last reading is more than [`nvs_test::growth::OFFSET`] bytes above its first. A
//! smaller step is a fixed offset, such as which thread made a block, and does not grow with the
//! runs. A case runs every kind it covers before it fails, so its message names each kind that
//! grew and all five of its readings.
//!
//! Each case has its own server process, so the cases run side by side. Nothing waits on time
//! alone: a reload waits for the endpoint's reply, a job for the file it writes, and the heap is
//! read once every serving core rests. The endpoint's `idle 1` line moves the server's idle clock
//! and replies once every core read it, with how many of them rest. A core that runs a request
//! does not rest, so a request that runs to its wall-time limit has ended before the reading.
//!
//! **A build with the `blocks` feature names where growth comes from.** Each server then dumps
//! its live blocks into the case's `blocks/` folder at every reading at rest. A kind that grew
//! prints, to standard error, the threads alive at its first and last reading and the allocation sites whose
//! live bytes differ ([`nvs_runtime::blocks::diff`]). With `NVS_BLOCKS_TRACE=all` every block
//! allocated after the first reading has its site. Under the feature the live heap also counts
//! the backtraces, so the cases fail, and the printed sites are what the run is for.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::growth::{LAST_RUN, READ_AFTER, assert_flat};
use nvs_test::serve::BOOT;
use parking_lot::Mutex;

mod malformed;

/// How long one wait may take before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// The time between two readings of the heap.
const POLL: Duration = Duration::from_millis(100);

/// The functions of a program whose compile takes many times as long as one reading of the heap.
const LONG_PASS: usize = 8_000;

/// How many readings at rest [`Served::at_rest`] takes before two in a row must have been equal.
const REREADS: usize = 20;

/// The configuration of every case: one serving core and a database kept in memory. A check
/// compares the content of a file, because an edit of the same size in the same second keeps the
/// file's time.
///
/// One core. A core makes its own tables at its start ([`a_cores_first_request_grows_nothing`]),
/// but some kinds make state of their own on each core at their first run there, such as a pooled
/// database connection. On many cores a run lands on a core that kind never used, and that reads
/// as growth. The warm-up run makes that state on the one core.
const CONFIG: &str = "[server]\nworkers = 1\n\n\
    [opcache]\nvalidate = \"hash\"\nsettle = \"0s\"\n\n\
    [db.notes]\ndriver = \"sqlite\"\npath = \":memory:\"\n\n\
    [capabilities.db]\nconnect = [\"notes\"]\n";

/// The limits of the case whose requests stop at a limit: a small memory limit and wall time, so
/// they stop quickly. Only that case has them, because a scheduled job in a debug build runs
/// longer than this wall time.
const LIMITS: &str = "[limits]\nmemory = \"16M\"\nwall_time = \"500ms\"\n\n";

/// The program every case serves, with one kind of request per path. `version` is printed by
/// `/`, so a test can see which edit the server runs. `/fetch` calls the address `PEER`, which a
/// case that serves it replaces with its [`Peer`]'s.
fn app(version: &str) -> String {
    format!(
        "<?nvs
var $path = Core\\Request::path();
if ($path == \"/\") {{
    echo \"{version}\";
}}
if ($path == \"/db\") {{
    var $db = Core\\Db::connect('notes');
    $db->execute('create table if not exists notes (id integer primary key, text text not null)', []);
    $db->execute('insert into notes (text) values (?), (?)', ['one', 'two']);
    foreach ($db->query('select id, text from notes order by id limit 5', []) as Core\\Db\\Row $row) {{
        echo $row->int('id') ?? 0, ': ', $row->string('text') ?? '', \"\\n\";
    }}
    $db->execute('delete from notes', []);
}}
if ($path == \"/template\") {{
    tainted string $name = 'Anna <admin>';
    Core\\Html\\Markup $body = html`<p>Welcome, {{$name}}!</p>`;
    echo $body;
}}
if ($path == \"/json\") {{
    var $order = Core\\Request::json() as array<mixed>;
    Core\\Response::sendJson(['total' => ($order['price'] as int) * ($order['quantity'] as int)]);
}}
if ($path == \"/upload\") {{
    foreach (Core\\Request::files() as Core\\Request\\Part $part) {{
        echo $part->filename() ?? 'no name', ' ', Core\\Bytes::length($part->readAll({{ max: 100000 }})), \"\\n\";
    }}
}}
if ($path == \"/session\") {{
    int $visits = (Core\\Session::get('visits') ?? 0) as int;
    Core\\Session::setShortLived('visits', $visits + 1);
    echo $visits + 1;
}}
if ($path == \"/fetch\") {{
    Core\\Http\\Response $response = Core\\Http\\Client::get('http://PEER/');
    echo $response->status();
}}
if ($path == \"/throw\") {{
    throw new RuntimeError('this request fails');
}}
if ($path == \"/missing\") {{
    Core\\Response::setStatus(404);
    echo 'not found';
}}
if ($path == \"/memory\") {{
    string $text = 'xxxxxxxx';
    int $i = 0;
    for (; $i < 40; $i = $i + 1) {{
        $text = $text . $text;
    }}
    echo Core\\Str::length($text);
}}
if ($path == \"/spin\") {{
    int $j = 0;
    for (; $j >= 0; $j = ($j + 1) % 1000) {{
    }}
}}
"
    )
}

/// A private data folder, named so the reload endpoint fits a socket path on every runner.
fn data_folder() -> nvs_repo::Scratch {
    nvs_repo::scratch_private_for_socket("z", "run/serve-99999-1700000000000.new")
}

/// A running `nvs serve app.nvs`, stopped and its directory removed on drop.
struct Served {
    child: Child,
    dir: PathBuf,
    data: nvs_repo::Scratch,
    addr: SocketAddr,
    stderr: Arc<Mutex<String>>,
    /// The path of the block dump at the last reading at rest, in a `blocks` build.
    dumped: Mutex<Option<PathBuf>>,
}

impl Served {
    /// Starts the server over [`app`] with `config` added to [`CONFIG`], and `files` beside it.
    fn start(case: &str, config: &str, files: &[(&str, &str)]) -> Self {
        Self::start_on(case, 1, config, files)
    }

    /// [`Served::start`] on `workers` serving cores.
    fn start_on(case: &str, workers: usize, config: &str, files: &[(&str, &str)]) -> Self {
        let data = data_folder();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("zero-growth-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        std::fs::write(dir.join("app.nvs"), app("v0")).expect("the program is written");
        let base = CONFIG.replace("workers = 1", &format!("workers = {workers}"));
        std::fs::write(dir.join("nvs.toml"), format!("{base}{config}"))
            .expect("the configuration is written");
        for (name, text) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().expect("a file has a folder"))
                .expect("the file's folder is created");
            std::fs::write(path, text).expect("the file is written");
        }
        let blocks = dir.join("blocks");
        std::fs::create_dir_all(&blocks).expect("the dump folder is created");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data.path())
            // `--probe` makes the endpoint answer the `idle 1` line [`Served::rested_heap`] sends.
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0", "--probe"])
            .env("NVS_BLOCKS_DIR", &blocks)
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let stderr = Arc::new(Mutex::new(String::new()));
        let err_pipe = child.stderr.take().expect("standard error is piped");
        let collected = Arc::clone(&stderr);
        thread::spawn(move || {
            for line in BufReader::new(err_pipe).lines().map_while(Result::ok) {
                let mut all = collected.lock();
                all.push_str(&line);
                all.push('\n');
            }
        });
        let out_pipe = child.stdout.take().expect("standard output is piped");
        let (sent, bound) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            for line in BufReader::new(out_pipe).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix("listening on http://") {
                    let _ = sent.send(rest.split_whitespace().next().unwrap_or("").to_owned());
                }
            }
        });
        let Ok(addr) = bound.recv_timeout(BOOT) else {
            let _ = child.kill();
            let said = stderr.lock().clone();
            panic!("`nvs serve` did not listen within {BOOT:?}: {said}");
        };
        Self {
            child,
            dir,
            data,
            addr: addr.parse().expect("the printed address"),
            stderr,
            dumped: Mutex::new(None),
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

    /// Prints what the dumps at `before` and at the last reading say about `readings` that grew
    /// ([`nvs_test::growth::grew`]), in a `blocks` build where both exist. Otherwise nothing.
    #[cfg_attr(
        feature = "blocks",
        expect(
            clippy::print_stderr,
            reason = "the sites print beside the failure that names the kind"
        )
    )]
    fn report(&self, kind: &str, readings: &[i64], before: Option<PathBuf>) {
        #[cfg(feature = "blocks")]
        if nvs_test::growth::grew(readings)
            && let (Some(before), Some(after)) = (before, self.dumped())
        {
            eprintln!(
                "{kind} grew, readings {readings:?}:\n{}",
                nvs_runtime::blocks::diff(&before, &after)
            );
        }
        #[cfg(not(feature = "blocks"))]
        let _ = (kind, readings, before);
    }

    fn said(&self) -> String {
        self.stderr.lock().clone()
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
            thread::sleep(POLL);
        }
    }

    /// Sends `line` on the reload endpoint and returns its JSON reply.
    fn line(&self, line: &str) -> serde_json::Value {
        let endpoint = self.endpoint();
        let mut connection = nvs_host::endpoint::connect(&endpoint).unwrap_or_else(|error| {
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

    /// The server's live heap, read again while a pass of the compile check runs. A pass
    /// allocates, so a reading beside it counts bytes the pass frees before it ends.
    fn heap(&self) -> i64 {
        let start = Instant::now();
        loop {
            let reply = self.line("heap 1");
            if reply["passing"] == false {
                return reply["live"]
                    .as_i64()
                    .unwrap_or_else(|| panic!("the reply has the live bytes: {}", self.said()));
            }
            assert!(
                start.elapsed() < BOUND,
                "the compile check's pass did not end within {BOUND:?}: {reply}\n{}",
                self.said()
            );
        }
    }

    /// The server's live heap at rest: two readings in a row by [`Served::rested_heap`] are
    /// equal. A second reading is needed because a core that ran a blocking job ends its pool at
    /// a later wait than its rest.
    fn at_rest(&self) -> i64 {
        let mut last = self.rested_heap();
        for _ in 0..REREADS {
            let now = self.rested_heap();
            if now == last {
                self.dump();
                return now;
            }
            last = now;
        }
        panic!(
            "the live heap changed at each of {REREADS} rests, last {last}: {}",
            self.said()
        );
    }

    /// The server's live heap, read once every serving core rests. The first `idle 1` line moves
    /// the idle clock by nothing, so a server that already rests is read as it is. Only a core
    /// that ran work since its rest needs the clock moved past the short idle, so the clock moves
    /// about 30 seconds per reading. The readings of one kind stay below the long idle together,
    /// and [`growth`] starts each kind with a new one.
    fn rested_heap(&self) -> i64 {
        let start = Instant::now();
        let mut seconds = 0;
        loop {
            let reply = self.line(&format!("idle 1 {seconds}"));
            let figure = |name: &str| {
                reply[name]
                    .as_u64()
                    .unwrap_or_else(|| panic!("the reply {reply} names its {name}"))
            };
            let cores = figure("cores");
            if cores > 0 && figure("answered") == cores && figure("resting") == cores {
                // The line also woke the compile check. [`Served::heap`] reads outside its pass,
                // and a `heap 1` line wakes nothing, so two equal readings in a row are settled.
                let mut last = self.heap();
                loop {
                    let now = self.heap();
                    if now == last {
                        return now;
                    }
                    last = now;
                    assert!(
                        start.elapsed() < BOUND,
                        "the live heap did not settle within {BOUND:?}: {}",
                        self.said()
                    );
                }
            }
            assert!(
                start.elapsed() < BOUND,
                "the serving cores did not rest within {BOUND:?}: {reply}\n{}",
                self.said()
            );
            seconds = 30;
        }
    }

    /// Moves the idle clock past the long idle and past the hour after which a production server
    /// unloads an unused program, waits until the compile check did both, and loads the program
    /// again.
    ///
    /// The readings of many kinds move the clock past either time together. Without this, one of
    /// them came between two readings of one kind, and they differed by what the program and its
    /// compile keep. The first request loads the program, so there is always one to unload and
    /// the count of rests moves.
    fn past_the_long_idle(&self) {
        let rests = || {
            self.line("heap 1")["rests"]
                .as_u64()
                .unwrap_or_else(|| panic!("the reply has the rests: {}", self.said()))
        };
        self.get("/");
        let before = rests();
        self.line("idle 1 3630");
        let start = Instant::now();
        while rests() == before {
            assert!(
                start.elapsed() < BOUND,
                "the unused program was not unloaded within {BOUND:?}: {}",
                self.said()
            );
            thread::sleep(POLL);
        }
        self.get("/");
    }

    /// Sends one request on a new connection, reads the whole answer and returns its status.
    fn request(&self, head: &str, body: &[u8]) -> u16 {
        let text = self.exchange(head, body);
        text.split(' ')
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no status line in {text:?}\n{}", self.said()))
    }

    /// Sends one request on a new connection and returns the whole answer as text.
    fn exchange(&self, head: &str, body: &[u8]) -> String {
        let mut stream = TcpStream::connect(self.addr).expect("the server takes a connection");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        stream
            .write_all(
                format!(
                    "{head}\r\nHost: example.com\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .expect("the request is sent");
        stream.write_all(body).expect("the body is sent");
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    }

    /// `GET path` on a new connection, and its status.
    fn get(&self, path: &str) -> u16 {
        self.request(&format!("GET {path} HTTP/1.1"), b"")
    }

    /// The body of `GET /`.
    fn version(&self) -> String {
        let mut stream = TcpStream::connect(self.addr).expect("the server takes a connection");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
            .expect("the request is sent");
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or_default()
            .to_owned()
    }

    /// Replaces `name` in the program's directory with `text` whole: written beside it, then
    /// renamed over it. Written in place, the file is empty or half written for a moment, and
    /// the server's watcher can reload it then. A half-written `nvs.toml` drops the job's
    /// capabilities, and the job that reload runs fails. A rename swaps the whole file at once.
    fn write(&self, name: &str, text: &str) {
        let path = self.dir.join(name);
        let part = self.dir.join(format!("{name}.part"));
        std::fs::write(&part, text).expect("the file is written");
        std::fs::rename(&part, &path).expect("the written file replaces the old one");
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Passes a long idle, runs `kind` [`LAST_RUN`] times and returns the heap at rest after each run
/// [`READ_AFTER`] names. In a `blocks` build, a kind that grew prints the threads and sites that
/// differ between its first and its last reading ([`Served::report`]).
fn growth(served: &Served, mut kind: impl FnMut(&Served)) -> Vec<i64> {
    let mut readings = Vec::with_capacity(READ_AFTER.len());
    let mut before = None;
    served.past_the_long_idle();
    for run in 1..=LAST_RUN {
        kind(served);
        if READ_AFTER.contains(&run) {
            readings.push(served.at_rest());
            if before.is_none() {
                before = served.dumped();
            }
        }
    }
    served.report("a kind", &readings, before);
    readings
}

/// Runs each `(kind, path)` as a `GET` that answers `status`, and returns each kind's growth.
fn gets<'a>(served: &Served, kinds: &[(&'a str, &str, u16)]) -> Vec<(&'a str, Vec<i64>)> {
    kinds
        .iter()
        .map(|(kind, path, status)| {
            let bytes = growth(served, |served| {
                assert_eq!(served.get(path), *status, "{kind}: {}", served.said());
            });
            (*kind, bytes)
        })
        .collect()
}

/// A loopback HTTP server for `/fetch` to call. It answers every request with `200` and `ok`,
/// and closes the connection. Its thread ends with the test process.
struct Peer {
    addr: SocketAddr,
}

impl Peer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let addr = listener.local_addr().expect("the bound address");
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut head = Vec::new();
                let mut byte = [0_u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                    head.push(byte[0]);
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        });
        Self { addr }
    }
}

/// The grant `/fetch` needs to call a [`Peer`] on loopback.
const LOOPBACK: &str =
    "[capabilities.net]\nconnect = [\"127.0.0.1\"]\ninternal = [\"127.0.0.1\"]\n\n";

/// The session cookie's name, `[session] cookie`'s default.
const COOKIE: &str = "nvsid";

const UPLOAD: &str = "--b\r\ncontent-disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\n\
    content-type: text/plain\r\n\r\nsome text\r\n--b\r\n\
    content-disposition: form-data; name=\"title\"\r\n\r\nnotes\r\n--b--\r\n";

#[test]
fn every_request_kind_grows_nothing() {
    let peer = Peer::start();
    let program = app("v0").replace("PEER", &peer.addr.to_string());
    let served = Served::start("requests", LOOPBACK, &[("app.nvs", &program)]);
    let mut grown = gets(
        &served,
        &[
            ("a plain page", "/", 200),
            ("a database query", "/db", 200),
            ("a template", "/template", 200),
            ("an HTTP client call", "/fetch", 200),
        ],
    );
    // The first request opens a session, and every later one sends its cookie back, as a
    // browser does. The session store is the data folder's, which needs no other server.
    let opened = served.exchange("GET /session HTTP/1.1", b"");
    let cookie = opened
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("set-cookie")
                .then(|| value.trim().split(';').next().unwrap_or("").to_owned())
        })
        .filter(|pair| pair.starts_with(&format!("{COOKIE}=")))
        .unwrap_or_else(|| panic!("the first request sent no session cookie: {opened:?}"));
    let bytes = growth(&served, |served| {
        let status = served.request(&format!("GET /session HTTP/1.1\r\nCookie: {cookie}"), b"");
        assert_eq!(status, 200, "a session: {}", served.said());
    });
    grown.push(("a session", bytes));
    let bytes = growth(&served, |served| {
        let status = served.request(
            "POST /json HTTP/1.1\r\nContent-Type: application/json",
            br#"{"price": 3, "quantity": 4}"#,
        );
        assert_eq!(status, 200, "a JSON body: {}", served.said());
    });
    grown.push(("a JSON body", bytes));
    let bytes = growth(&served, |served| {
        let status = served.request(
            "POST /upload HTTP/1.1\r\nContent-Type: multipart/form-data; boundary=b",
            UPLOAD.as_bytes(),
        );
        assert_eq!(status, 200, "an upload: {}", served.said());
    });
    grown.push(("an upload", bytes));
    assert_flat(&grown);
}

/// How many connections [`a_cores_first_request_grows_nothing`] opens at once, so that more
/// than one core takes one.
const AT_ONCE: usize = 8;

/// A serving core makes its own state at its start, so no request leaves anything behind, the
/// first on each core included. The server serves on two cores. Requests one after another may
/// all land on one core, and many at once reach every core. This is one event with no run count,
/// so the live heap at rest after all of them may sit at most [`nvs_test::growth::OFFSET`]
/// bytes above the live heap at rest before the first.
#[test]
fn a_cores_first_request_grows_nothing() {
    let served = Served::start_on("cores", 2, "", &[]);
    let before = served.at_rest();
    let first = served.dumped();
    for _ in 0..3 {
        assert_eq!(served.get("/"), 200, "a plain page: {}", served.said());
    }
    for _ in 0..4 {
        thread::scope(|scope| {
            for _ in 0..AT_ONCE {
                scope.spawn(|| {
                    assert_eq!(served.get("/"), 200, "a plain page: {}", served.said());
                });
            }
        });
    }
    let readings = vec![before, served.at_rest()];
    served.report("the requests", &readings, first);
    assert_flat(&[("the first request on each core", readings)]);
}

#[test]
fn every_failing_request_kind_grows_nothing() {
    let served = Served::start("failing", "", &[]);
    let mut grown = gets(
        &served,
        &[
            ("a thrown error", "/throw", 500),
            ("a page that is not found", "/missing", 404),
        ],
    );
    let bytes = growth(&served, |served| {
        let status = served.request(
            "POST /json HTTP/1.1\r\nContent-Type: application/json",
            b"{not json",
        );
        assert_eq!(status, 500, "a body that is not JSON: {}", served.said());
    });
    grown.push(("a body that is not JSON", bytes));
    // A write from another site is refused before the program runs.
    let bytes = growth(&served, |served| {
        let status = served.request(
            "POST /json HTTP/1.1\r\nOrigin: https://other.example.com\r\n\
             Content-Type: application/json",
            br#"{"price": 3, "quantity": 4}"#,
        );
        assert_eq!(status, 403, "a refused access: {}", served.said());
    });
    grown.push(("a refused access", bytes));
    assert_flat(&grown);
}

/// Every malformed and unfinished request kind in `malformed`, two hundred runs each. Each kind
/// is first sent once and its answer checked, and every kind that answered otherwise is named
/// together. A kind whose client leaves first is answered by nobody, so its runs check nothing
/// but the heap.
#[test]
fn every_malformed_wire_request_kind_grows_nothing() {
    let served = Served::start("malformed", "", &[]);
    let kinds = malformed::kinds("/json");
    let wrong: Vec<String> = kinds
        .iter()
        .filter_map(|kind| kind.checked(served.addr, None).err())
        .collect();
    assert!(wrong.is_empty(), "{}\n{}", wrong.join("\n"), served.said());
    let grown: Vec<_> = kinds
        .iter()
        .map(|kind| {
            let bytes = growth(&served, |served| {
                if let Err(wrong) = kind.checked(served.addr, None) {
                    panic!("{wrong}\n{}", served.said());
                }
            });
            (kind.name, bytes)
        })
        .collect();
    assert_flat(&grown);
}

#[test]
fn a_cancelled_or_limited_request_grows_nothing() {
    let served = Served::start("limited", LIMITS, &[]);
    let mut grown = gets(
        &served,
        &[
            ("a request stopped by its memory limit", "/memory", 500),
            ("a request stopped by its time limit", "/spin", 500),
        ],
    );
    // The client sends the request and closes the connection before the answer. The request may
    // end before the program runs, or run until its wall time stops it. The core replies to the
    // line once that turn ended, so one cancelled request runs at a time, as in the warm-up. The
    // line moves the idle clock by nothing, so the 200 runs do not reach the long idle.
    let bytes = growth(&served, |served| {
        let mut stream = TcpStream::connect(served.addr).expect("the server takes a connection");
        stream
            .write_all(b"GET /spin HTTP/1.1\r\nHost: example.com\r\n\r\n")
            .expect("the request is sent");
        let _ = stream.shutdown(Shutdown::Both);
        served.line("idle 1 0");
    });
    grown.push(("a cancelled request", bytes));
    assert_flat(&grown);
}

/// Every reading at rest starts with an `idle 1 0` line, which moves the idle clock by nothing.
/// Its reply counts a core as resting only from a wait after the line. A core that rested and
/// then took a request is not resting, so the heap is never read while a request runs.
#[test]
fn an_idle_line_that_moves_nothing_counts_no_core_with_a_request_as_resting() {
    let served = Served::start("stale", LIMITS, &[]);
    served.at_rest();
    let mut stream = TcpStream::connect(served.addr).expect("the server takes a connection");
    stream
        .write_all(b"GET /spin HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
        .expect("the request is sent");
    // The connection is open before the line is sent, so the core takes the request before its
    // next wait. The request runs to its wall-time limit, so the reply comes after it ended.
    let reply = served.line("idle 1 0");
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    assert_eq!(
        reply["resting"],
        0,
        "a core that ran a request after its rest was counted as resting: {reply}\n{}",
        served.said()
    );
}

/// A `heap 1` reading says whether a pass of the compile check ran beside it, and one with no
/// pass is the heap at rest. A reading in a pass was up to 2322 bytes above the rest, which is
/// more than [`nvs_test::growth::OFFSET`]. Each `idle 1 0` line wakes the check, and its reply may
/// come after the pass ended, so those readings only prove the rest. Then the program is edited to
/// one with [`LONG_PASS`] functions. The pass that finds the edit compiles it, which takes many
/// times as long as one reading, so a reading falls in it.
#[test]
fn a_heap_reading_says_whether_a_pass_of_the_compile_check_ran() {
    let served = Served::start("passes", "", &[]);
    served.past_the_long_idle();
    let rest = served.at_rest();
    for _ in 0..REREADS {
        served.line("idle 1 0");
        let reply = served.line("heap 1");
        let live = reply["live"]
            .as_i64()
            .expect("the reply has the live bytes");
        assert!(
            reply["passing"] == true || (live - rest).abs() <= nvs_test::growth::OFFSET,
            "a reading outside a pass is {live}, and the rest is {rest}: {}",
            served.said()
        );
    }
    let mut functions = String::new();
    for n in 0..LONG_PASS {
        functions.push_str(&format!(
            "\nfunction f{n}(int $n): int {{ return $n + {n}; }}"
        ));
    }
    let start = Instant::now();
    let mut edits = 0;
    let mut passing = false;
    while !passing {
        assert!(
            start.elapsed() < BOUND,
            "no reading fell in the pass of one of {edits} edits within {BOUND:?}: {}",
            served.said()
        );
        edits += 1;
        served.write(
            "app.nvs",
            &format!("{}{functions}\n", app(&format!("v{edits}"))),
        );
        served.line("idle 1 0");
        passing = (0..4).any(|_| served.line("heap 1")["passing"] == true);
    }
}

#[test]
fn every_reload_kind_grows_nothing() {
    let served = Served::start("reloads", "", &[]);
    let body = app("v0");
    let mut grown = Vec::new();
    // A body edit: the page prints another version, and then the first one again.
    let bytes = growth(&served, |served| {
        for version in ["v1", "v0"] {
            served.write(
                "app.nvs",
                &body.replacen("\"v0\"", &format!("\"{version}\""), 1),
            );
            served.line("reload 1");
            assert_eq!(served.version(), version, "{}", served.said());
        }
    });
    grown.push(("a body edit", bytes));
    // A method edit: the program gets a class with one more method, and then loses it.
    let method =
        format!("{body}\nclass Extra {{\n    public function value(): int {{ return 1; }}\n}}\n");
    let bytes = growth(&served, |served| {
        for text in [&method, &body] {
            served.write("app.nvs", text);
            served.line("reload 1");
            assert_eq!(served.version(), "v0", "{}", served.said());
        }
    });
    grown.push(("a method edit", bytes));
    // A failing edit: the program does not compile, so a development server answers each
    // request with the error until the next edit compiles.
    let broken = body.replacen("echo \"v0\";", "echo \"v0\"", 1);
    let bytes = growth(&served, |served| {
        served.write("app.nvs", &broken);
        let reply = served.line("reload 1");
        assert_eq!(served.get("/"), 500, "{reply}: {}", served.said());
        served.write("app.nvs", &body);
        served.line("reload 1");
        assert_eq!(served.version(), "v0", "{}", served.said());
    });
    grown.push(("a failing edit", bytes));
    // A stopped compile: a second reload arrives while the first one compiles, which stops it.
    // The first run also compiles one edit to its end. The compile thread keeps the lists of a
    // front end and a lowering for its next file, and the program keeps what a finished compile
    // built. A stop before the lowering makes neither, so where the stops of the warm-up land
    // would otherwise decide whether a later run adds that fixed amount.
    let mut warm = false;
    let bytes = growth(&served, |served| {
        served.write("app.nvs", &body.replacen("\"v0\"", "\"v1\"", 1));
        if !std::mem::replace(&mut warm, true) {
            served.line("reload 1");
            assert_eq!(served.version(), "v1", "{}", served.said());
            served.write("app.nvs", &body);
            served.line("reload 1");
            assert_eq!(served.version(), "v0", "{}", served.said());
            served.write("app.nvs", &body.replacen("\"v0\"", "\"v1\"", 1));
        }
        thread::scope(|scope| {
            let first = scope.spawn(|| served.line("reload 1"));
            served.write("app.nvs", &body);
            served.line("reload 1");
            first.join().expect("the first reload ended");
        });
        assert_eq!(served.version(), "v0", "{}", served.said());
    });
    grown.push(("a stopped compile", bytes));
    assert_flat(&grown);
}

#[test]
fn nvs_reload_grows_nothing() {
    let served = Served::start("nvs-reload", "", &[]);
    let bytes = growth(&served, |served| {
        let ran = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(served.data.path())
            .arg("reload")
            .stdin(Stdio::null())
            .output()
            .expect("the `nvs` binary this test was built beside starts");
        assert!(
            ran.status.success(),
            "`nvs reload` failed: {}\n{}",
            String::from_utf8_lossy(&ran.stderr),
            served.said()
        );
    });
    assert_flat(&[("nvs reload", bytes)]);
}

#[test]
fn a_scheduled_job_grows_nothing() {
    let entry = "[capabilities.script]\nspawn = [\"jobs/\"]\n\n\
                 [capabilities.fs]\nwrite = [\"jobs/\"]\n\n\
                 [[schedule]]\nname = \"redeploy\"\non = \"reload\"\n\
                 script = \"jobs/redeploy.nvs\"\nscope = \"host\"\n\n";
    let job =
        "<?nvs\nCore\\IO::write('ran.json', Core\\Json::encode(Core\\Script::arguments()));\n";
    let served = Served::start("job", entry, &[("jobs/redeploy.nvs", job)]);
    let ran = served.dir.join("jobs").join("ran.json");
    let mut policy = ["same-origin", "no-referrer"].into_iter().cycle();
    // Each run saves a changed configuration and reloads it, which runs the job once.
    let bytes = growth(&served, |served| {
        let _ = std::fs::remove_file(&ran);
        let next = policy.next().expect("the cycle never ends");
        served.write(
            "nvs.toml",
            &format!("{CONFIG}{entry}[http.headers]\nreferrer_policy = \"{next}\"\n"),
        );
        served.line("reload 1");
        let start = Instant::now();
        while !ran.exists() {
            assert!(
                start.elapsed() < BOUND,
                "the job did not run: {}",
                served.said()
            );
            thread::sleep(POLL);
        }
    });
    assert_flat(&[("a scheduled job", bytes)]);
}

/// The library a watched test reads. `Shop::word` returns `one`, and `note` is a comment, so
/// two notes are two contents with the same result.
fn shop(note: &str) -> String {
    format!(
        "<?nvs\n// {note}\nclass Shop {{\n    public static function word(): string {{\n        return 'one';\n    }}\n}}\n"
    )
}

/// The test program a watched run runs.
const SHOP_TEST: &str = "<?nvs\nuse Core\\Test;\nrequire './shop.nvs';\n\n\
final class ShopTest\n{\n    #[Test]\n    public function itGivesTheWord(): void\n    {\n        \
Test::assertSame('one', Shop::word());\n    }\n}\n";

/// A watched test run prints `heap <N>` to standard error after each pass when `NVS_TEST_HEAP`
/// is set. An edit of the library runs one pass, and each pass is one run of the kind. The
/// readings after each pass [`READ_AFTER`] names are judged.
#[test]
fn a_watched_test_run_grows_nothing() {
    let dir = nvs_repo::scratch("zero-growth-watch");
    let data = nvs_repo::scratch_private("nvsdata");
    for (name, text) in [
        (
            "nvs.toml",
            "[opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"100ms\"\nsettle = \"0s\"\n",
        ),
        ("tests.nvs", SHOP_TEST),
        ("shop.nvs", &shop("first")),
    ] {
        std::fs::write(dir.join(name), text).expect("the file is written");
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["test", "tests.nvs", "--watch"])
        .env("NVS_TEST_HEAP", "1")
        .current_dir(&*dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("`nvs test --watch` starts");
    let (sent, readings) = crossbeam_channel::unbounded();
    let err_pipe = child.stderr.take().expect("standard error is piped");
    let said = Arc::new(Mutex::new(String::new()));
    let collected = Arc::clone(&said);
    thread::spawn(move || {
        for line in BufReader::new(err_pipe).lines().map_while(Result::ok) {
            if let Some(bytes) = line.strip_prefix("heap ") {
                let _ = sent.send(bytes.parse::<i64>().expect("the heap line is a number"));
            }
            let mut all = collected.lock();
            all.push_str(&line);
            all.push('\n');
        }
    });
    let next = || {
        readings.recv_timeout(BOUND).unwrap_or_else(|_| {
            panic!(
                "the run printed no heap line within {BOUND:?}: {}",
                said.lock()
            )
        })
    };
    // The first pass starts with the watch. Each later one is an edit that changes a comment.
    // Each edit is written beside the tree and moved over the library in one step. A write in
    // place empties the file first, and a pass that reads the empty file is one more pass.
    let staged = nvs_repo::scratch("zero-growth-watch-staged");
    let mut heaps = vec![next()];
    for run in 1..LAST_RUN {
        let edit = staged.join("shop.nvs");
        std::fs::write(&edit, shop(&format!("edit {}", run % 2))).expect("the edit is written");
        std::fs::rename(&edit, dir.join("shop.nvs")).expect("the library is replaced");
        heaps.push(next());
    }
    let _ = child.kill();
    let _ = child.wait();
    let readings = READ_AFTER.iter().map(|pass| heaps[pass - 1]).collect();
    assert_flat(&[("a watched test run", readings)]);
}
