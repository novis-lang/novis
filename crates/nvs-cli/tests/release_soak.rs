//! A server on the release allocator serves the corpus under concurrent load while its cores rest
//! (`rule:security/the-allocators-pool-checks-its-free-list`).
//!
//! The pool in front of the heap checks every next pointer it follows and every block it is given
//! (`crates/nvs-runtime/src/alloc.rs`). Its unit tests corrupt one block on a cache of their own.
//! This test is the other half: the release `nvs`, with the pool and mimalloc, serves every
//! program of `tests/conformance` that a server can run, over [`CONNECTIONS`] keep-alive
//! connections on [`CORES`] cores, for [`ROUNDS`] rounds. Each round sends every request once,
//! and the connections share them: each takes another eighth in the next round, so every
//! connection sends every request within eight rounds. Between rounds, and once in the middle
//! of each round, the reload endpoint's `idle 1 30` line moves the idle clock, so each core with
//! no work rests and hands its pooled blocks back while the cores with work go on. A block freed
//! on one core and reused on another, a rest that frees a block still in use, and a check that
//! fires on a sound list all show here as a changed response or a `heap corruption` line.
//!
//! **The corpus is the `.nvst` cases a server reproduces.** Neither harness runs a program under
//! `nvs serve`: `examples.rs` runs each example with `nvs run`, and the conformance harness runs
//! each case with `nvs run --request`. So this test mounts every case's `--FILE--` as its own
//! entry, `c<n>/index.nvs`, under one `[[server.mount]]` scan, and sends the case's own request:
//! its query, body, cookies and headers. A case is left out when a server cannot reproduce it:
//! a `--SKIPIF--`, a subcommand other than `run`, arguments, environment, extensions, copies, a
//! `--CLEAN--`, a configuration file of its own, a client address or a scheme. A program that
//! uses `Core\RateLimit` or `Core\Cache` is left out too: both keep state for the next request on
//! purpose, so its answer depends on the requests before it. A case that does not compile is
//! kept: its answer is a 500, every round.
//!
//! **A response must equal the first one, and a case whose output changes alone is left out.**
//! Before the first round, every request is sent twice. A request whose two answers differ prints
//! a time, a random value or an id, and is dropped from the rounds and counted. Each connection
//! sends its whole share once and then again, at least [`CLOCK_STEP`] later, so an answer with
//! the time in it differs: a zip archive has the second it was written in. The answer
//! compared is the status and the body. The headers carry the date and a trace id.
//!
//! **A request the server holds unanswered is a failure, not a retry.** The client opens a new
//! connection once when the server closes one with no byte of an answer, because a program that
//! fails before its stream's first byte closes its connection every time. A request the new
//! connection then answers was held on the old one, and the failure names the request sent
//! before it on that connection. Every response is bounded by [`BOUND`], under the server's
//! keep-alive wait, so a held request fails before the server closes its connection.
//!
//! `SOAK_ONLY` narrows the corpus to the cases whose path contains one of its comma-separated
//! parts, such as `SOAK_ONLY=novis/spreadsheet,reject/`, to reproduce a failure on a few cases.
//!
//! Its assertions are counts: every response equals the first answer, the cores that rest add up
//! to at least one per round, the server's standard error has no `heap corruption` line, and the
//! server ends with status zero once it is stopped the way a service manager stops it.
//!
//! It is `#[ignore]`d: only the cost-guards job runs it, on its release build, on every platform.
//! A debug build has no pool, so the debug `test` legs gain nothing from it.

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nvs_test::case::{Body, Case, Subcommand};
use parking_lot::Mutex;
use serde_json::Value;

/// The serving cores.
const CORES: usize = 4;
/// The keep-alive connections, which share the requests of each round.
const CONNECTIONS: usize = 8;
/// The rounds after the first pair of answers.
const ROUNDS: usize = 20;
/// The least time between the two answers of a pair. It is over the 2 seconds a zip entry's
/// time counts in, the coarsest clock a case's output has.
const CLOCK_STEP: Duration = Duration::from_millis(2100);
/// How long one response, one rest or the stop may take before the test fails. It is under the
/// server's keep-alive wait of 75 seconds, so a request the server holds unanswered fails here
/// before the server closes its connection.
const BOUND: Duration = Duration::from_secs(30);
/// How many mismatches the failure message lists in full.
const SHOWN: usize = 8;

/// One request of the corpus: the case it came from and its bytes on the wire.
struct Sent {
    case: PathBuf,
    wire: Vec<u8>,
}

/// One request's two answers before the first round, by its place in the corpus, and how long
/// the pair took.
type Pair = (usize, Answer, Answer, Duration);

/// What the server answered: the status and the body.
#[derive(Clone, PartialEq, Eq)]
struct Answer {
    status: u16,
    body: Vec<u8>,
    /// The server closed the connection before the answer ended.
    cut: bool,
}

impl Answer {
    fn show(&self) -> String {
        let body = String::from_utf8_lossy(&self.body);
        let cut: String = body.chars().take(200).collect();
        let ended = if self.cut { ", cut short" } else { "" };
        format!("{}{ended} {cut:?}", self.status)
    }
}

/// Whether a server reproduces `case` as `nvs run --request` runs it.
fn served(case: &Case) -> bool {
    case.skipif.is_none()
        && case.run == Subcommand::Run
        && case.args.is_empty()
        && case.env.is_empty()
        && case.extensions.is_empty()
        && case.copies.is_empty()
        && case.clean.is_none()
        && !case.aux.iter().any(|aux| aux.path.ends_with(".toml"))
        && case
            .request
            .as_ref()
            .is_none_or(|request| request.client_ip.is_none() && request.scheme.is_none())
}

/// Whether a program keeps state for the next request on purpose, so its answer depends on the
/// requests before it: a rate limit counts them, and a cache keeps what they stored.
fn keeps_state(program: &str) -> bool {
    program.contains("Core\\RateLimit") || program.contains("Core\\Cache")
}

/// The request `case` sends to its mounted entry `/c<n>/`.
fn wire(n: usize, case: &Case) -> Vec<u8> {
    let mut target = format!("/c{n}/");
    let mut method = "GET";
    let mut head = Vec::new();
    let mut body = Vec::new();
    if let Some(request) = &case.request {
        if let Some(query) = &request.query {
            target.push('?');
            target.push_str(query);
        }
        match &request.body {
            Some(Body::Form(form)) => {
                method = "POST";
                head.push((
                    "Content-Type".to_owned(),
                    "application/x-www-form-urlencoded".to_owned(),
                ));
                body = form.clone().into_bytes();
            }
            Some(Body::Raw(raw)) => {
                method = "POST";
                body = raw.clone().into_bytes();
            }
            None => {}
        }
        if !request.cookies.is_empty() {
            let pairs: Vec<String> = request
                .cookies
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            head.push(("Cookie".to_owned(), pairs.join("; ")));
        }
        head.extend(request.headers.iter().cloned());
    }
    // The request's length and connection are this client's: a case's own would break the
    // keep-alive stream every later request shares.
    head.retain(|(name, _)| {
        !name.eq_ignore_ascii_case("content-length")
            && !name.eq_ignore_ascii_case("connection")
            && !name.eq_ignore_ascii_case("transfer-encoding")
    });
    if !head
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        head.push(("Host".to_owned(), "localhost".to_owned()));
    }
    let mut text = format!("{method} {target} HTTP/1.1\r\n");
    for (name, value) in head {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    if method == "POST" {
        text.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    text.push_str("\r\n");
    let mut wire = text.into_bytes();
    wire.extend(body);
    wire
}

/// Writes every case a server reproduces under `tree` as `c<n>/index.nvs`, with its other files
/// beside it, and returns each one's request and how many cases were left out.
fn corpus(tree: &Path) -> (Vec<Sent>, usize) {
    let cases = nvs_test::discover(&[nvs_repo::root().join("tests").join("conformance")])
        .expect("the conformance tree is read");
    let mut sent = Vec::new();
    let mut left_out = 0;
    for path in cases {
        if path.extension().is_none_or(|ext| ext != "nvst") {
            continue;
        }
        if let Ok(only) = std::env::var("SOAK_ONLY") {
            let shown = path.to_string_lossy().replace('\\', "/");
            if !only.split(',').any(|part| shown.contains(part)) {
                continue;
            }
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("`{}` is not read: {error}", path.display()));
        let Ok(case) = nvs_test::case::parse(&path, &text) else {
            left_out += 1;
            continue;
        };
        if !served(&case) || keeps_state(&case.file) {
            left_out += 1;
            continue;
        }
        let n = sent.len();
        let dir = tree.join(format!("c{n}"));
        write(&dir.join("index.nvs"), &case.file);
        for aux in &case.aux {
            write(&dir.join(&aux.path), &aux.body);
        }
        sent.push(Sent {
            case: path,
            wire: wire(n, &case),
        });
    }
    (sent, left_out)
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .unwrap_or_else(|error| panic!("`{}` is not created: {error}", parent.display()));
    }
    std::fs::write(path, text)
        .unwrap_or_else(|error| panic!("`{}` is not written: {error}", path.display()));
}

/// What the server wrote to standard error: its first and last lines, for a failure message, and
/// every line that named a heap corruption. The whole of it is not kept, because every request
/// whose program fails writes a record.
#[derive(Default)]
struct Said {
    head: String,
    tail: VecDeque<String>,
    corrupted: Vec<String>,
}

impl Said {
    /// How many of the last lines are kept.
    const TAIL: usize = 40;

    fn show(&self) -> String {
        let tail: Vec<&str> = self.tail.iter().map(String::as_str).collect();
        format!("{}...\n{}", self.head, tail.join("\n"))
    }
}

/// The release `nvs serve` over the corpus tree.
struct Server {
    child: Child,
    addr: SocketAddr,
    data: nvs_repo::Scratch,
    said: Arc<Mutex<Said>>,
    reader: Option<JoinHandle<()>>,
}

impl Server {
    fn start(tree: &Path) -> Self {
        // Named so the reload endpoint fits a socket path on every runner.
        let data = nvs_repo::scratch_private_for_socket("z", "run/serve-99999-1700000000000.new");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command
            .arg("--data")
            .arg(data.path())
            // `--probe` makes the endpoint answer the `idle 1` line.
            .args(["serve", "--listen", "127.0.0.1:0", "--probe"])
            .current_dir(tree)
            .env_remove("NVS_FOOTPRINT_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its own process group, so the Ctrl-Break `stop` sends reaches the server and not this
        // test.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP,
        );
        let mut child = command
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let said = Arc::new(Mutex::new(Said::default()));
        let err_pipe = child.stderr.take().expect("standard error is piped");
        let collected = Arc::clone(&said);
        let reader = thread::spawn(move || {
            for line in BufReader::new(err_pipe).lines().map_while(Result::ok) {
                let mut said = collected.lock();
                if line.contains("heap corruption") {
                    said.corrupted.push(line.clone());
                }
                if said.head.len() < 16 * 1024 {
                    said.head.push_str(&line);
                    said.head.push('\n');
                } else {
                    if said.tail.len() == Said::TAIL {
                        said.tail.pop_front();
                    }
                    said.tail.push_back(line);
                }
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
        let mut server = Self {
            child,
            addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            data,
            said,
            reader: Some(reader),
        };
        let Ok(addr) = bound.recv_timeout(nvs_test::serve::SLOW_BOOT) else {
            panic!("`nvs serve` did not listen: {}", server.said());
        };
        server.addr = addr.parse().expect("the printed address");
        server
    }

    fn said(&self) -> String {
        self.said.lock().show()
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
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Moves the idle clock 30 seconds forward and returns the reply's serving and resting cores.
    fn skip(&self) -> (u64, u64) {
        let mut connection =
            nvs_host::endpoint::connect(&self.endpoint()).unwrap_or_else(|error| {
                panic!("the endpoint is not reached: {error}\n{}", self.said())
            });
        connection
            .write_all(b"idle 1 30\n")
            .expect("the line is sent");
        let mut reply = String::new();
        BufReader::new(connection)
            .read_line(&mut reply)
            .expect("the reply is read");
        let reply: Value = serde_json::from_str(&reply)
            .unwrap_or_else(|error| panic!("{reply:?} is not JSON: {error}\n{}", self.said()));
        let figure = |name: &str| {
            reply[name]
                .as_u64()
                .unwrap_or_else(|| panic!("the reply {reply} names its {name}"))
        };
        (figure("cores"), figure("resting"))
    }

    /// Moves the idle clock until every core rests, at most twice, and returns how many rest.
    fn rest(&self) -> u64 {
        let mut resting = 0;
        for _ in 0..2 {
            let (cores, now) = self.skip();
            resting = now;
            if now == cores {
                break;
            }
        }
        resting
    }

    /// Stops the server the way a service manager does, and returns its status.
    fn stop(&mut self) -> ExitStatus {
        stop(self.child.id());
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("the server's status is read") {
                break status;
            }
            assert!(
                started.elapsed() < BOUND,
                "`nvs serve` did not exit after the stop: {}",
                self.said()
            );
            thread::sleep(Duration::from_millis(50));
        };
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        status
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Asks the server `pid` to stop, the way a service manager does.
#[cfg(unix)]
fn stop(pid: u32) {
    let sent = nvs_repo::spawn("kill", &[])
        .args(["-TERM", &pid.to_string()])
        .status()
        .expect("`kill` runs");
    assert!(sent.success(), "`kill -TERM {pid}` was refused");
}

/// Asks the server `pid` to stop, the way Ctrl-Break in its console does. The server was started
/// as the leader of its own process group, so `pid` is that group's id.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "`GenerateConsoleCtrlEvent` is the platform's only way to send a console's stop"
)]
fn stop(pid: u32) {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: the call takes two integers and reads no memory of ours.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) };
    assert_ne!(
        sent,
        0,
        "the Ctrl-Break was not sent: {}",
        std::io::Error::last_os_error()
    );
}

/// One keep-alive connection, opened again when the server closes it.
struct Client {
    addr: SocketAddr,
    stream: Option<(TcpStream, BufReader<TcpStream>)>,
    /// The place in the corpus of the request this connection sent last, which a stall names.
    previous: Option<usize>,
}

impl Client {
    fn new(addr: SocketAddr) -> Self {
        Self {
            addr,
            stream: None,
            previous: None,
        }
    }

    /// Sends the request at `place` in `corpus` and reads its answer.
    ///
    /// A connection the server closes with no byte of an answer is opened again once. A program
    /// that fails before its stream's first byte closes the new connection too, and that is its
    /// answer. A request the new connection answers is an error: the server held it unanswered
    /// on a connection it then closed, and the error names the request sent before it there.
    fn send(&mut self, corpus: &[Sent], place: usize) -> Result<Answer, String> {
        let wire = &corpus[place].wire;
        let previous = self.previous.replace(place);
        let sent = Instant::now();
        let first = match self.try_send(wire) {
            Ok(answer) => return Ok(answer),
            Err(first) => first,
        };
        let waited = sent.elapsed();
        self.stream = None;
        match self.try_send(wire) {
            Err(second) if first == CLOSED && second == CLOSED => {
                self.stream = None;
                Ok(Answer {
                    status: 0,
                    body: Vec::new(),
                    cut: true,
                })
            }
            Ok(answer) => Err(format!(
                "{first} after {waited:?} with no answer, and a new connection answered {}; \
                 the request before it there was {}",
                answer.show(),
                previous.map_or_else(
                    || "none".to_owned(),
                    |previous| format!("`{}`", corpus[previous].case.display())
                ),
            )),
            Err(second) => Err(format!("{first} after {waited:?}, then {second}")),
        }
    }

    fn try_send(&mut self, wire: &[u8]) -> Result<Answer, String> {
        if self.stream.is_none() {
            let stream = TcpStream::connect(self.addr).map_err(|error| error.to_string())?;
            stream
                .set_read_timeout(Some(BOUND))
                .map_err(|error| error.to_string())?;
            let reader = BufReader::new(stream.try_clone().map_err(|error| error.to_string())?);
            self.stream = Some((stream, reader));
        }
        let (stream, reader) = self.stream.as_mut().expect("the connection is open");
        stream.write_all(wire).map_err(|error| error.to_string())?;
        let (answer, close) = read_answer(reader)?;
        if close {
            self.stream = None;
        }
        Ok(answer)
    }
}

/// Reads one HTTP/1.1 response, and whether the server closes the connection after it.
///
/// A response the server cuts short is an answer too: a program that fails in the middle of a
/// stream ends its connection there, every round. It is kept with what arrived and `cut` set.
/// A connection closed before any byte, and a read that times out, are errors.
fn read_answer(reader: &mut BufReader<TcpStream>) -> Result<(Answer, bool), String> {
    let mut line = String::new();
    let read = reader
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    if read == 0 {
        return Err(CLOSED.to_owned());
    }
    let status: u16 = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("{line:?} is not a status line"))?;
    let mut answer = Answer {
        status,
        body: Vec::new(),
        cut: false,
    };
    match read_rest(reader, status, &mut answer.body) {
        Ok(close) => Ok((answer, close)),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            Err(format!("status {status}, then {error}"))
        }
        Err(_) => {
            answer.cut = true;
            Ok((answer, true))
        }
    }
}

/// The error a connection closed before its answer's first byte gives.
const CLOSED: &str = "the connection closed";

/// Reads the header and body of a response whose status line was read, into `body`, and
/// whether the server closes the connection after it.
fn read_rest(
    reader: &mut BufReader<TcpStream>,
    status: u16,
    body: &mut Vec<u8>,
) -> std::io::Result<bool> {
    let ended = || std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
    let mut line = String::new();
    let mut length = None;
    let mut chunked = false;
    let mut close = false;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(ended());
        }
        let field = line.trim_end();
        if field.is_empty() {
            break;
        }
        let Some((name, value)) = field.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = value.parse::<usize>().ok();
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        } else if name.eq_ignore_ascii_case("connection") {
            close = value.eq_ignore_ascii_case("close");
        }
    }
    if status == 204 || status == 304 {
        return Ok(close);
    }
    if chunked {
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                return Err(ended());
            }
            let size = line.trim_end().split(';').next().unwrap_or_default();
            let size = usize::from_str_radix(size, 16)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "chunk size"))?;
            if size == 0 {
                loop {
                    line.clear();
                    if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
                        return Ok(close);
                    }
                }
            }
            let start = body.len();
            body.resize(start + size + 2, 0);
            reader.read_exact(&mut body[start..])?;
            body.truncate(start + size);
        }
    }
    if let Some(length) = length {
        body.resize(length, 0);
        reader.read_exact(body)?;
        return Ok(close);
    }
    reader.read_to_end(body)?;
    Ok(true)
}

/// What the rounds found that they should not have.
#[derive(Default)]
struct Found {
    mismatches: usize,
    shown: Vec<String>,
}

impl Found {
    fn add(&mut self, what: String) {
        self.mismatches += 1;
        if self.shown.len() < SHOWN {
            self.shown.push(what);
        }
    }
}

#[test]
#[expect(
    clippy::print_stderr,
    reason = "the soak prints its corpus, its boot time and each round's time, so a slow CI leg shows where it spent the time"
)]
#[ignore = "a release-allocator soak; the cost-guards job runs it on its release build"]
fn the_release_allocator_serves_the_corpus_while_cores_rest() {
    let tree = nvs_repo::scratch("soak");
    write(
        &tree.join("nvs.toml"),
        &format!(
            "[server]\nworkers = {CORES}\nroot = \".\"\n\n\
             [[server.mount]]\nscan = \"*/index.nvs\"\nprefix = \"/{{1}}\"\n\
             origin = \"http://localhost\"\n"
        ),
    );
    let (corpus, left_out) = corpus(tree.path());
    assert!(
        corpus.len() > 1000 || std::env::var_os("SOAK_ONLY").is_some(),
        "the corpus has {} programs a server can run",
        corpus.len()
    );
    let started = Instant::now();
    let mut server = Server::start(tree.path());
    eprintln!(
        "the soak serves {} programs and leaves {left_out} out; the server booted in {:?}",
        corpus.len(),
        started.elapsed()
    );

    // The first pair of answers, with every connection taking its share of the corpus.
    let corpus = Arc::new(corpus);
    let pairs: Vec<JoinHandle<Vec<Pair>>> = (0..CONNECTIONS)
        .map(|k| {
            let corpus = Arc::clone(&corpus);
            let addr = server.addr;
            thread::spawn(move || {
                let mut client = Client::new(addr);
                let mut pass = || -> Vec<(usize, Answer, Duration)> {
                    (k..corpus.len())
                        .step_by(CONNECTIONS)
                        .map(|i| {
                            let sent = Instant::now();
                            let answer = client.send(&corpus, i).unwrap_or_else(|error| {
                                panic!("`{}` got no answer: {error}", corpus[i].case.display())
                            });
                            (i, answer, sent.elapsed())
                        })
                        .collect()
                };
                let first = pass();
                // The passing of time is the condition itself here, and nothing is judged by it.
                thread::sleep(CLOCK_STEP);
                let second = pass();
                first
                    .into_iter()
                    .zip(second)
                    .map(|((i, one, took), (_, two, again))| (i, one, two, took + again))
                    .collect()
            })
        })
        .collect();
    let mut first: Vec<Option<Answer>> = vec![None; corpus.len()];
    let mut changing = HashSet::new();
    let mut slowest = Vec::new();
    for pair in pairs {
        for (i, one, two, took) in pair.join().expect("no connection panicked") {
            slowest.push((took, i));
            if one == two {
                first[i] = Some(one);
            } else {
                changing.insert(i);
            }
        }
    }
    let kept: Arc<Vec<(usize, Answer)>> = Arc::new(
        first
            .into_iter()
            .enumerate()
            .filter_map(|(i, answer)| answer.map(|answer| (i, answer)))
            .collect(),
    );
    eprintln!(
        "{} programs answer the same twice and {} change on their own, after {:?}",
        kept.len(),
        changing.len(),
        started.elapsed()
    );
    slowest.sort_unstable_by(|a, b| b.cmp(a));
    for (took, i) in slowest.iter().take(5) {
        eprintln!("{took:?} for the pair of `{}`", corpus[*i].case.display());
    }
    let mut rests = server.rest();

    // The rounds. The connections share the kept requests: in round `r`, connection `k` sends
    // every request whose place is `k + r` modulo [`CONNECTIONS`]. So each request is sent once
    // per round, and by every connection in turn. Each connection says when it is half done, so
    // the middle rest runs while every connection still has work.
    let start = Arc::new(Barrier::new(CONNECTIONS + 1));
    let end = Arc::new(Barrier::new(CONNECTIONS + 1));
    let (halfway, halves) = crossbeam_channel::unbounded::<()>();
    let found = Arc::new(Mutex::new(Found::default()));
    // The slowest request of the round, so a slow round names what it waited on.
    let slowest = Arc::new(Mutex::new((Duration::ZERO, 0)));
    let answered = Arc::new(AtomicUsize::new(0));
    let connections: Vec<JoinHandle<()>> = (0..CONNECTIONS)
        .map(|k| {
            let corpus = Arc::clone(&corpus);
            let kept = Arc::clone(&kept);
            let start = Arc::clone(&start);
            let end = Arc::clone(&end);
            let halfway = halfway.clone();
            let found = Arc::clone(&found);
            let answered = Arc::clone(&answered);
            let slowest = Arc::clone(&slowest);
            let addr = server.addr;
            thread::spawn(move || {
                let mut client = Client::new(addr);
                for round in 1..=ROUNDS {
                    start.wait();
                    let share: Vec<&(usize, Answer)> = kept
                        .iter()
                        .skip((k + round) % CONNECTIONS)
                        .step_by(CONNECTIONS)
                        .collect();
                    for (step, (i, want)) in share.iter().enumerate() {
                        if step == share.len() / 2 {
                            let _ = halfway.send(());
                        }
                        let sent = Instant::now();
                        let got = client.send(&corpus, *i);
                        let took = sent.elapsed();
                        {
                            let mut slowest = slowest.lock();
                            if took > slowest.0 {
                                *slowest = (took, *i);
                            }
                        }
                        answered.fetch_add(1, Ordering::Relaxed);
                        let what = match got {
                            Ok(got) if got == *want => continue,
                            Ok(got) => format!("{} now {}", want.show(), got.show()),
                            Err(error) => format!("no answer: {error}"),
                        };
                        found.lock().add(format!(
                            "round {round}, connection {k}, `{}`: {what}",
                            corpus[*i].case.display()
                        ));
                    }
                    end.wait();
                }
            })
        })
        .collect();
    drop(halfway);
    for round in 1..=ROUNDS {
        start.wait();
        for _ in 0..CONNECTIONS {
            halves
                .recv_timeout(BOUND * 4)
                .expect("every connection reaches the middle of its round");
        }
        let middle = Instant::now();
        let (_, resting) = server.skip();
        let middle = middle.elapsed();
        rests += resting;
        end.wait();
        let rested = Instant::now();
        rests += server.rest();
        let rested = rested.elapsed();
        let (took, i) = std::mem::take(&mut *slowest.lock());
        eprintln!(
            "round {round} ended after {:?}, {rests} rests so far; the middle rest took {middle:?}, \
             the end rest {rested:?}, and the slowest request {took:?}, `{}`",
            started.elapsed(),
            corpus[i].case.display()
        );
    }
    for connection in connections {
        connection.join().expect("no connection panicked");
    }
    let status = server.stop();

    let found = found.lock();
    let said = server.said.lock();
    assert!(
        said.corrupted.is_empty(),
        "the server wrote {} heap corruption lines: {:?}",
        said.corrupted.len(),
        said.corrupted
    );
    assert_eq!(
        found.mismatches,
        0,
        "{} of {} responses differ from the first answer:\n{}",
        found.mismatches,
        answered.load(Ordering::Relaxed),
        found.shown.join("\n")
    );
    assert!(
        rests >= ROUNDS as u64,
        "the cores rested {rests} times in {ROUNDS} rounds"
    );
    assert!(
        status.success(),
        "`nvs serve` exited with {status}: {}",
        said.show()
    );
}
