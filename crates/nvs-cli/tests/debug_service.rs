//! A development `nvs serve` with `[debug] store` on starts `nvs debug`, and its requests reach the
//! index (`rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`,
//! `rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`).
//!
//! Each case serves one program from a directory and a data folder of its own. The program dumps a
//! value before it answers, and a dump with `store` on is written to the spool as it is made, so
//! the spool folder exists before the answer is sent. That is what makes "nothing was written"
//! something a case can check once its answer has arrived. The server says on standard error that
//! it started the service, before it binds a socket, so a case reads the whole of standard error
//! once the server and its child have ended.
//!
//! A server runs no probe (`rule:testing/debug-mode-directive`), and `[debug] store` sets no probe
//! bit: `Ctx::records_spans` is the one place a run reads it. So with `store` off, what a served
//! case can compare with a run that writes no `[debug]` block is its answer and its data folder.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};

/// Dumps a value, then answers with the path it was asked for.
const PROGRAM: &str = "<?nvs\nCore\\Debug::dump(['order' => 1042]);\n\
                       echo Core\\Request::path();\n";

const DEVELOPMENT: &str = "[mode]\ndefault = \"development\"\n";

/// What the server printed when it started the service.
const STARTED: &str = "`nvs debug` reads this server's recorded requests into";

/// How long a case waits for something the server or the service does.
const PATIENCE: Duration = Duration::from_secs(60);

/// A running `nvs serve app.nvs` in a directory named for the case.
struct Served {
    child: Child,
    addr: SocketAddr,
    dir: PathBuf,
    data: nvs_repo::Scratch,
    /// Everything the server and its child write to standard error, once both have closed it.
    stderr: crossbeam_channel::Receiver<String>,
    /// Each link the service prints to its viewer.
    viewer: crossbeam_channel::Receiver<String>,
}

impl Served {
    /// Starts [`PROGRAM`] on a free loopback port, with `config` as the directory's `nvs.toml`.
    fn start(case: &str, config: &str) -> Self {
        Self::start_over(case, config, nvs_repo::scratch_private("nvsdata"))
    }

    /// [`Served::start`] over a data folder the case has already prepared.
    fn start_over(case: &str, config: &str, data: nvs_repo::Scratch) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("debug-service-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        std::fs::write(dir.join("app.nvs"), PROGRAM).expect("the program is written");
        std::fs::write(dir.join("nvs.toml"), config).expect("the configuration is written");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .envs(developer_env(&data.join(".home")))
            .arg("--data")
            .arg(&*data)
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let out = child.stdout.take().expect("standard output is piped");
        let (sent, bound) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix("listening on http://") {
                    let addr = rest.split_whitespace().next().unwrap_or_default();
                    let _ = sent.send(addr.to_owned());
                }
            }
        });
        let err = child.stderr.take().expect("standard error is piped");
        let (said, stderr) = crossbeam_channel::unbounded();
        let (linked, viewer) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            let mut text = String::new();
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Some(link) = line.strip_prefix("the debug viewer is at ") {
                    let _ = linked.send(link.to_owned());
                }
                text.push_str(&line);
                text.push('\n');
            }
            let _ = said.send(text);
        });
        let Ok(addr) = bound.recv_timeout(PATIENCE) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`nvs serve` did not start listening");
        };
        Self {
            child,
            addr: addr.parse().expect("the server printed an address"),
            dir,
            data,
            stderr,
            viewer,
        }
    }

    /// The whole answer to `GET path`, which closes the connection.
    fn get(&self, path: &str) -> String {
        exchange(
            self.addr,
            &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
    }

    /// The address of the viewer the server's service printed, and the `Cookie` header line that
    /// carries the link's token.
    fn viewer(&self) -> (SocketAddr, String) {
        let link = self
            .viewer
            .recv_timeout(PATIENCE)
            .expect("the service prints its viewer's link");
        let addr = link
            .trim_start_matches("http://")
            .split_once('/')
            .expect("the line names an address")
            .0;
        let addr: SocketAddr = addr.parse().expect("the line names an address");
        let token = viewer_token(&self.data.join(".home"));
        (
            addr,
            format!(
                "Cookie: {}={token}\r\n",
                nvs_config::viewer::loopback_cookie(&token)
            ),
        )
    }

    fn debug(&self) -> PathBuf {
        self.data.join("debug")
    }

    /// Kills the server, and returns its standard error once every process holding it has ended.
    fn stop(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stderr
            .recv_timeout(PATIENCE)
            .expect("standard error closes once the server and its child have ended")
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.stderr.recv_timeout(PATIENCE);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The whole answer to `request`, sent as written to `addr`, which closes the connection.
fn exchange(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).expect("the address answers");
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("a read timeout is set");
    stream
        .write_all(request.as_bytes())
        .expect("the request is sent");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("an answer arrives");
    String::from_utf8_lossy(&answer).into_owned()
}

/// Whether any file under `dir` has `needle` in its bytes.
fn found_under(dir: &Path, needle: &[u8]) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let hit = if path.is_dir() {
            found_under(&path, needle)
        } else {
            std::fs::read(&path)
                .ok()
                .filter(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
                .map(|_| path)
        };
        if hit.is_some() {
            return hit;
        }
    }
    None
}

/// What the program echoed, before the dump `development` renders into the page.
fn echoed(answer: &str) -> &str {
    let (_, body) = answer.split_once("\r\n\r\n").expect("an answer has a head");
    body.split('<').next().unwrap_or_default()
}

/// The trace id in an answer's `traceresponse` header.
fn trace_of(answer: &str) -> String {
    traced(answer).0
}

/// The trace id and span id in an answer's `traceresponse` header.
fn traced(answer: &str) -> (String, String) {
    answer
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if !name.eq_ignore_ascii_case("traceresponse") {
                return None;
            }
            let mut parts = value.trim().split('-');
            Some((parts.nth(1)?.to_owned(), parts.next()?.to_owned()))
        })
        .unwrap_or_else(|| panic!("no traceresponse header: {answer}"))
}

/// The lock on `path`, once nothing else holds it.
fn locked(path: &Path) -> File {
    let until = Instant::now() + PATIENCE;
    loop {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .expect("the lock file opens");
        if file.try_lock().is_ok() {
            return file;
        }
        assert!(Instant::now() < until, "`{}` is still held", path.display());
        thread::sleep(Duration::from_millis(20));
    }
}

/// `query` over the index, once it answers `want`.
fn index_answers(index: &Path, query: &str, want: i64) {
    let until = Instant::now() + PATIENCE;
    loop {
        let read = Connection::open_with_flags(index, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| db.query_row(query, [], |row| row.get::<_, i64>(0)));
        if read.as_ref().is_ok_and(|got| *got == want) {
            return;
        }
        assert!(
            Instant::now() < until,
            "`{query}` answers {read:?}, not {want}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// The `.spool` files in `spool`, which are the sealed ones.
fn sealed(spool: &Path) -> usize {
    std::fs::read_dir(spool)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "spool"))
        .count()
}

/// A development server with `store` on starts the service. Each request reaches the index under
/// the trace id its answer carried, with its input and its dump, and every sealed spool file is
/// read and deleted. Once the server is killed, the service ends and frees its lock.
// covers: tools:cli/nvs-debug
#[test]
fn a_development_server_starts_the_service_and_its_requests_reach_the_index() {
    let mut served = Served::start(
        "development",
        &format!("{DEVELOPMENT}\n[debug]\nstore = true\n"),
    );
    let traces: Vec<String> = ["/first", "/second"]
        .iter()
        .map(|path| {
            let answer = served.get(path);
            assert_eq!(echoed(&answer), *path, "{answer}");
            trace_of(&answer)
        })
        .collect();
    let index = served.debug().join("index.sqlite");
    for (trace, path) in traces.iter().zip(["/first", "/second"]) {
        index_answers(
            &index,
            &format!(
                "SELECT count(*) FROM requests r JOIN inputs i ON i.request = r.id \
                 WHERE r.trace = '{trace}' AND i.trace = '{trace}' AND r.path = '{path}' \
                 AND r.status = 200 AND r.dumps = 1"
            ),
            1,
        );
        index_answers(
            &index,
            &format!("SELECT count(*) FROM dumps WHERE trace = '{trace}'"),
            1,
        );
    }
    let spool = served.debug().join("spool");
    let until = Instant::now() + PATIENCE;
    while sealed(&spool) > 0 {
        assert!(Instant::now() < until, "a sealed spool file was never read");
        thread::sleep(Duration::from_millis(50));
    }

    let stderr = served.stop();
    assert!(stderr.contains(STARTED), "{stderr}");
    drop(locked(&served.debug().join("service.lock")));
}

/// A replay from the viewer reaches the server that started the service, as a request of its own
/// trace, and the value typed for a redacted header is in no file of the data folder or the
/// program's directory once that request is in the index
/// (`rule:testing/two-requests-compare-and-a-replay-asks-first`).
#[test]
fn a_replay_reaches_the_server_and_its_typed_header_is_written_nowhere() {
    const TYPED: &str = "typed-only-in-the-dialog";
    let served = Served::start(
        "replay",
        &format!("{DEVELOPMENT}\n[debug]\nstore = true\nlisten = \"127.0.0.1:0\"\n"),
    );
    let (viewer, cookie) = served.viewer();
    let answer = exchange(
        served.addr,
        "GET /orders?page=2 HTTP/1.1\r\nHost: localhost\r\n\
         Authorization: Bearer recorded-value\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(echoed(&answer), "/orders", "{answer}");
    let (trace, span) = traced(&answer);
    let index = served.debug().join("index.sqlite");
    index_answers(
        &index,
        &format!(
            "SELECT count(*) FROM requests r JOIN inputs i ON i.request = r.id \
             WHERE r.trace = '{trace}' AND r.span = '{span}'"
        ),
        1,
    );

    let target = exchange(
        viewer,
        &format!("GET /api/replay HTTP/1.1\r\nHost: {viewer}\r\n{cookie}Connection: close\r\n\r\n"),
    );
    assert!(
        target.contains("{\"target\":\"127.0.0.1:"),
        "the service names the server that started it: {target}"
    );

    let body = format!(
        "{{\"trace\":\"{trace}\",\"span\":\"{span}\",\
         \"headers\":{{\"Authorization\":\"Bearer {TYPED}\"}}}}"
    );
    let replayed = exchange(
        viewer,
        &format!(
            "POST /api/replay HTTP/1.1\r\nHost: {viewer}\r\nOrigin: http://{viewer}\r\n\
             {cookie}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n\
             {body}",
            body.len()
        ),
    );
    let (head, json) = replayed
        .split_once("\r\n\r\n")
        .expect("an answer has a head");
    assert!(head.starts_with("HTTP/1.1 200"), "{replayed}");
    let json: serde_json::Value = serde_json::from_str(json).expect("the answer is JSON");
    assert_eq!(json["status"], 200, "{json}");
    let again = json["trace"].as_str().expect("the replay names its trace");
    assert_ne!(again, trace, "a replay has a trace id of its own");
    index_answers(
        &index,
        &format!(
            "SELECT count(*) FROM requests r JOIN inputs i ON i.request = r.id \
             WHERE r.trace = '{again}' AND r.path = '/orders' AND i.query = 'page=2' \
             AND i.headers LIKE '%[redacted]%'"
        ),
        1,
    );
    for dir in [&*served.data, served.dir.as_path()] {
        assert_eq!(found_under(dir, TYPED.as_bytes()), None);
    }
}

/// A production server never starts the service, though `store` on records its requests.
#[test]
fn a_production_server_records_and_starts_no_service() {
    let mut served = Served::start(
        "production",
        "[mode]\ndefault = \"production\"\n\n[debug]\nstore = true\n",
    );
    let answer = served.get("/order");
    assert_eq!(echoed(&answer), "/order", "{answer}");
    assert!(
        served.debug().join("spool").is_dir(),
        "the dump reached the spool"
    );
    let stderr = served.stop();
    assert!(!stderr.contains(STARTED), "{stderr}");
    assert!(!served.debug().join("index.sqlite").exists());
    assert!(!served.debug().join("service.lock").exists());
}

/// A server and a command run can share one `nvs.toml` with `store` on, and the command run still
/// records nothing: a later `--config` with `store = false` turns recording off for that run.
/// The run with the shared file alone records, so the second run's empty data folder is the
/// later file's doing.
#[test]
fn a_later_config_with_store_off_keeps_a_command_run_from_recording() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("debug-service-command-off-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the case directory is created");
    std::fs::write(
        dir.join("job.nvs"),
        "<?nvs\nCore\\Debug::dump(['order' => 1042]);\n",
    )
    .expect("the program is written");
    std::fs::write(dir.join("nvs.toml"), "[debug]\nstore = true\n").expect("the config is written");
    std::fs::write(dir.join("off.toml"), "[debug]\nstore = false\n")
        .expect("the config is written");
    let run = |configs: &[&str]| {
        let data = nvs_repo::scratch_private("nvsdata");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command
            .current_dir(&dir)
            .arg("--data")
            .arg(&*data)
            .arg("--no-init");
        for config in configs {
            command.arg("--config").arg(dir.join(config));
        }
        let out = command
            .args(["run", "job.nvs"])
            .stdin(Stdio::null())
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        data.join("debug").join("spool").is_dir()
    };
    assert!(run(&["nvs.toml"]), "the shared file alone records the run");
    assert!(
        !run(&["nvs.toml", "off.toml"]),
        "the later file turns recording off"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server that records and cannot use its spool says so once, in its log, as it starts: the
/// line is there before any request, and a request adds no second one.
#[test]
fn a_server_whose_spool_is_unusable_logs_it_once_at_start() {
    const UNRECORDED: &str = "Novis cannot record requests for `nvs debug`";
    let data = nvs_repo::scratch_private("nvsdata");
    // A file where `debug/` belongs, so the spool cannot be created on any platform.
    std::fs::write(data.join("debug"), "").expect("the blocking file is written");
    let mut served = Served::start_over(
        "unusable-spool",
        "[mode]\ndefault = \"production\"\n\n[debug]\nstore = true\n",
        data,
    );
    let answer = served.get("/order");
    assert_eq!(echoed(&answer), "/order", "{answer}");
    let stderr = served.stop();
    assert_eq!(stderr.matches(UNRECORDED).count(), 1, "{stderr}");
    let logged = stderr
        .lines()
        .find(|line| line.contains(UNRECORDED))
        .expect("the line is there");
    assert!(logged.contains("\"level\":\"error\""), "{logged}");
}

/// The server's own lines reach the index as log rows of no request, each with the part of the
/// server that wrote it: a warning about the configuration printed at the start, before the spool
/// opened, then a reload's outcome and the key that reload could not apply.
// covers: tools:cli/nvs-debug
#[test]
fn server_log_reaches_the_spool_from_the_start_and_a_reload() {
    let config = format!("{DEVELOPMENT}\n[debug]\nstore = true\n\n[nothing_here]\n");
    let served = Served::start("server-log", &config);
    let index = served.debug().join("index.sqlite");
    index_answers(
        &index,
        "SELECT count(*) FROM logs WHERE origin = 'start' AND trace IS NULL AND level = 'warn' \
         AND message LIKE '%nothing_here%'",
        1,
    );

    std::fs::write(
        served.dir.join("nvs.toml"),
        format!("{config}\n[server]\nworkers = 1\n"),
    )
    .expect("the configuration is written again");
    index_answers(
        &index,
        "SELECT count(*) FROM logs WHERE origin = 'reload' AND trace IS NULL \
         AND message = 'configuration reloaded'",
        1,
    );
    index_answers(
        &index,
        "SELECT count(*) FROM logs WHERE origin = 'reload' AND trace IS NULL AND level = 'warn' \
         AND message = 'configuration restart pending' AND fields LIKE '%server.workers%'",
        1,
    );
}

/// With `store` off, a development server writes nothing to the data folder's `debug` folder, and
/// answers as a server whose configuration has no `[debug]` block.
#[test]
fn with_store_off_nothing_is_written_and_the_answer_is_a_run_without_debug() {
    // The status line, each header's name and what the program echoed. A header's value and the
    // page's nonce differ on every run.
    let body_of = |answer: &str| {
        let (head, _) = answer.split_once("\r\n\r\n").expect("an answer has a head");
        let mut lines = head.lines();
        let status = lines.next().unwrap_or_default().to_owned();
        let names: Vec<String> = lines
            .filter_map(|line| line.split_once(':').map(|(name, _)| name.to_owned()))
            .collect();
        (status, names, echoed(answer).to_owned())
    };
    let mut answers = Vec::new();
    for (case, config) in [
        (
            "store-off",
            format!("{DEVELOPMENT}\n[debug]\nstore = false\n"),
        ),
        ("no-debug", DEVELOPMENT.to_owned()),
    ] {
        let mut served = Served::start(case, &config);
        let answer = served.get("/order");
        assert!(
            !served.debug().exists(),
            "{case}: the `debug` folder was created"
        );
        let stderr = served.stop();
        assert!(!stderr.contains(STARTED), "{case}: {stderr}");
        answers.push(body_of(&answer));
    }
    assert_eq!(answers[0], answers[1]);
}

/// The environment that names `home` as the developer's folder on every platform, so the service
/// reads its token there and no case reaches the folder of the user who runs the tests.
fn developer_env(home: &std::path::Path) -> [(&'static str, &std::path::Path); 3] {
    [("APPDATA", home), ("XDG_CONFIG_HOME", home), ("HOME", home)]
}

/// The debug viewer's token of a service started with [`developer_env`] of `home`. On loopback the
/// line `nvs debug` prints has no token.
fn viewer_token(home: &std::path::Path) -> String {
    let env = developer_env(home);
    let file = nvs_config::data::developer_for(std::env::consts::OS, |name| {
        env.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_os_str().to_owned())
    })
    .expect("the environment names a developer folder")
    .join(nvs_config::data::DEVELOPER_TOKEN);
    std::fs::read_to_string(&file)
        .unwrap_or_else(|err| panic!("`{}` is readable: {err}", file.display()))
        .trim()
        .to_owned()
}
