//! A developer's `nvs debug` as a client to the servers its project lists
//! (`rule:testing/the-project-lists-its-debug-servers`).
//!
//! Each case makes a developer key with `nvs debug key` in a folder of its own, starts built
//! `nvs serve` processes whose `[debug.remote]` lists that key, and starts a local `nvs debug`
//! whose `[[debug.server]]` entries pin each server's fingerprint, as `nvs debug fingerprint`
//! prints it. The case reads the local service's API under the embed prefix, so no cookie is
//! needed. Nothing waits on time: each wait polls until [`BOUND`] runs out.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::{BOOT, POLL};
use parking_lot::Mutex;

/// How long one change has to arrive before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// What the service prints once the remote listener is bound.
const LISTENS: &str = "the remote debug service listens on `";

/// What the local service prints once the viewer's listener is bound.
const VIEWER: &str = "the debug viewer is at http://";

/// The program every server serves.
const APP: &str = "<?nvs\necho \"ok\";\n";

/// The developer's own folder, and the public key `nvs debug key` made in it.
struct Developer {
    folder: nvs_repo::Scratch,
    public: String,
}

impl Developer {
    fn new() -> Self {
        let folder = nvs_repo::scratch_private("remote-debug-client-dev");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command.args(["debug", "key"]);
        let output = with_developer(&mut command, folder.path())
            .output()
            .expect("`nvs debug key` runs");
        assert!(output.status.success(), "{}", said(&output));
        let public = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        assert!(public.starts_with("ed25519:"), "{}", said(&output));
        Self { folder, public }
    }
}

/// `command` with the environment that names `folder` as the developer's own folder on every
/// platform.
fn with_developer<'c>(command: &'c mut Command, folder: &Path) -> &'c mut Command {
    command
        .env("APPDATA", folder)
        .env("HOME", folder)
        .env("XDG_CONFIG_HOME", folder)
}

fn said(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A free port on loopback, which the case frees for the process that binds it.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("a free port")
        .port()
}

/// A running process whose standard error and output are collected, with the first line after
/// each of `prefixes`.
struct Running {
    child: Child,
    dir: PathBuf,
    _data: nvs_repo::Scratch,
    stderr: Arc<Mutex<String>>,
}

impl Running {
    /// Starts `nvs --data <scratch> <args>` in a new directory with `nvs.toml`, and waits for a
    /// line of standard error that starts with each of `prefixes`, whose rest it returns.
    fn start(
        case: &str,
        toml: &str,
        args: &[&str],
        developer: &Path,
        prefixes: &[&'static str],
    ) -> (Self, Vec<String>) {
        let data = nvs_repo::scratch_private_for_socket("r", "run/serve-99999-1700000000000.new");
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("remote-debug-client-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        std::fs::write(dir.join("app.nvs"), APP).expect("the program is written");
        std::fs::write(dir.join("nvs.toml"), toml).expect("the configuration is written");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command
            .arg("--data")
            .arg(data.path())
            .args(args)
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = with_developer(&mut command, developer)
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let stderr = Arc::new(Mutex::new(String::new()));
        let (sent, found) = crossbeam_channel::unbounded();
        let pipes: [Box<dyn std::io::Read + Send>; 2] = [
            Box::new(child.stderr.take().expect("standard error is piped")),
            Box::new(child.stdout.take().expect("standard output is piped")),
        ];
        for pipe in pipes {
            let collected = Arc::clone(&stderr);
            let wanted = prefixes.to_vec();
            let sent = sent.clone();
            thread::spawn(move || {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    for (at, prefix) in wanted.iter().enumerate() {
                        if let Some(rest) = line.strip_prefix(prefix) {
                            let _ = sent.send((at, rest.to_owned()));
                        }
                    }
                    let mut all = collected.lock();
                    all.push_str(&line);
                    all.push('\n');
                }
            });
        }
        let running = Self {
            child,
            dir,
            _data: data,
            stderr,
        };
        let mut rests = vec![String::new(); prefixes.len()];
        for _ in prefixes {
            let Ok((at, rest)) = found.recv_timeout(BOOT) else {
                panic!("`nvs {}` did not start: {}", args.join(" "), running.said());
            };
            rests[at] = rest;
        }
        (running, rests)
    }

    fn said(&self) -> String {
        self.stderr.lock().clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A running `nvs serve` whose `[debug.remote]` lists the developer's key as `ana`.
struct Server {
    running: Running,
    app: SocketAddr,
    remote: SocketAddr,
    fingerprint: String,
}

impl Server {
    fn start(case: &str, developer: &Developer) -> Self {
        let toml = format!(
            "[server]\ndrain_timeout = \"5s\"\n\n[debug]\nlisten = \"127.0.0.1:0\"\n\n\
             [debug.remote]\nlisten = \"127.0.0.1:{}\"\n\
             keys = [{{ name = \"ana\", key = \"{}\" }}]\n",
            free_port(),
            developer.public
        );
        let (running, rests) = Running::start(
            case,
            &toml,
            &["serve", "app.nvs", "--listen", "127.0.0.1:0"],
            developer.folder.path(),
            &[LISTENS],
        );
        let remote = rests[0].split('`').next().unwrap_or("").to_owned();
        let fingerprint = rests[0]
            .split("fingerprint = \"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("no fingerprint line: {}", running.said()))
            .to_owned();
        let mut app = None;
        wait(
            "the application's address",
            || {
                app = running
                    .said()
                    .lines()
                    .find_map(|line| line.split("listening on http://").nth(1))
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|addr| addr.parse().ok());
                app.is_some()
            },
            || running.said(),
        );
        Self {
            app: app.expect("the wait ended on an address"),
            remote: remote.parse().expect("the printed remote address"),
            fingerprint,
            running,
        }
    }

    /// Sends `GET path` to the application and reads its answer.
    fn get(&self, path: &str) {
        let mut stream = TcpStream::connect(self.app).expect("the server takes a connection");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a timeout is set");
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .expect("the request is sent");
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert!(
            answer.starts_with("HTTP/1.1 200"),
            "`{path}` answered {answer}\n{}",
            self.running.said()
        );
    }
}

/// The developer's local `nvs debug`, with `[[debug.server]]` entries.
struct Local {
    running: Running,
    addr: SocketAddr,
    token: String,
}

impl Local {
    fn start(case: &str, developer: &Developer, servers: &str) -> Self {
        let toml = format!("[debug]\nlisten = \"127.0.0.1:0\"\n\n{servers}");
        let (running, rests) =
            Running::start(case, &toml, &["debug"], developer.folder.path(), &[VIEWER]);
        let addr = rests[0]
            .split_once('/')
            .unwrap_or_else(|| panic!("no address: {}", running.said()))
            .0;
        Self {
            addr: addr.parse().expect("the printed address"),
            token: viewer_token(developer.folder.path()),
            running,
        }
    }

    fn config(&self) -> PathBuf {
        self.running.dir.join("nvs.toml")
    }

    /// Sends `method path` with `body` to the local service under the embed prefix, and returns
    /// the status and the JSON body.
    fn call(&self, method: &str, path: &str, body: Option<&str>) -> (u16, serde_json::Value) {
        let mut stream = TcpStream::connect(self.addr).expect("the service takes a connection");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a timeout is set");
        let origin = format!("http://{}", self.addr);
        let sent = body.map_or_else(String::new, |body| {
            format!(
                "Origin: {origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            )
        });
        write!(
            stream,
            "{method} /embed/{}{path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n{sent}\r\n{}",
            self.token,
            self.addr,
            body.unwrap_or("")
        )
        .expect("the request is sent");
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        let answer = String::from_utf8_lossy(&bytes).into_owned();
        let status = answer
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3))
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no status line: {answer}"));
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
        let body = if head
            .to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
        {
            dechunk(body)
        } else {
            body.to_owned()
        };
        let value = serde_json::from_str(&body)
            .unwrap_or_else(|_| panic!("{status} with no JSON: {body}\n{}", self.running.said()));
        (status, value)
    }

    /// The `(server, path)` of each request row a `GET` of `query` lists, in its order.
    fn rows(&self, query: &str) -> Vec<(String, String)> {
        let (status, page) = self.call("GET", &format!("/api/requests?{query}"), None);
        assert_eq!(status, 200, "{page}\n{}", self.running.said());
        page["requests"]
            .as_array()
            .expect("a list of requests")
            .iter()
            .map(|row| {
                (
                    row["server"].as_str().unwrap_or("").to_owned(),
                    row["path"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect()
    }
}

/// The body of a chunked answer.
fn dechunk(mut rest: &str) -> String {
    let mut body = String::new();
    while let Some((size, after)) = rest.split_once("\r\n") {
        let size = usize::from_str_radix(size.trim(), 16).expect("a chunk size in hex");
        if size == 0 {
            break;
        }
        body.push_str(&after[..size]);
        rest = &after[size + 2..];
    }
    body
}

/// Polls `done` until it is true.
///
/// # Panics
///
/// When [`BOUND`] runs out first. The message names `what` and carries `said()`.
fn wait(what: &str, mut done: impl FnMut() -> bool, said: impl Fn() -> String) {
    let started = Instant::now();
    while !done() {
        assert!(
            started.elapsed() < BOUND,
            "{what} did not arrive within {BOUND:?}: {}",
            said()
        );
        thread::sleep(POLL);
    }
}

/// One `[[debug.server]]` entry.
fn entry(name: &str, address: &str, group: Option<&str>, fingerprint: &str) -> String {
    let group = group.map_or_else(String::new, |group| format!("group = \"{group}\"\n"));
    format!(
        "[[debug.server]]\nname = \"{name}\"\naddress = \"{address}\"\n{group}\
         fingerprint = \"{fingerprint}\"\n\n"
    )
}

/// The local service reads a server through the fingerprint its entry pins, and a server whose
/// fingerprint changed gets no request: the error names the fingerprint it presented and the line
/// that pins the old one.
// covers: directive:debug.server
#[test]
fn remote_debug_client_reads_a_pinned_server_and_refuses_one_whose_fingerprint_changed() {
    let developer = Developer::new();
    let server = Server::start("pinned-one", &developer);
    let changed = nvs_config::debug_remote::spell_fingerprint(&[7; 32]);
    let address = server.remote.to_string();
    let local = Local::start(
        "pinned-local",
        &developer,
        &format!(
            "{}{}",
            entry("one", &address, None, &server.fingerprint),
            entry("moved", &address, None, &changed)
        ),
    );
    let (status, listed) = local.call("GET", "/api/servers", None);
    assert_eq!(status, 200, "{listed}");
    let names: Vec<&str> = listed["servers"]
        .as_array()
        .expect("a list of servers")
        .iter()
        .filter_map(|server| server["name"].as_str())
        .collect();
    assert_eq!(names, ["one", "moved"]);
    assert_eq!(listed["servers"][1]["from"], "project");
    assert_eq!(listed["servers"][1]["line"], 12, "{listed}");
    assert_eq!(listed["key"], developer.public.as_str());

    let body = r#"{"scope":{"kind":"everything"},"records":["requests"],"seconds":60}"#;
    let (status, armed) = local.call("POST", "/api/captures?remote=one", Some(body));
    assert_eq!(status, 200, "{armed}\n{}", server.running.said());
    server.get("/first");
    wait(
        "the request in the server's index",
        || {
            local
                .rows("remote=one")
                .iter()
                .any(|(_, path)| path == "/first")
        },
        || server.running.said(),
    );

    let (status, refused) = local.call("GET", "/api/requests?remote=moved", None);
    assert_eq!(status, 502, "{refused}");
    let message = refused["error"].as_str().expect("an error");
    assert!(message.contains(&server.fingerprint), "{message}");
    assert!(message.contains(&changed), "{message}");
    assert!(
        message.contains(&format!("line 12 of `{}`", local.config().display())),
        "{message}"
    );
}

/// A group's servers are armed together, and their lists merge newest first, each row naming its
/// server. A server of the group that does not answer is named as missing, and the rest are shown.
// covers: directive:debug.server
#[test]
fn remote_debug_client_merges_a_groups_lists_in_time_order() {
    let developer = Developer::new();
    let one = Server::start("group-one", &developer);
    let two = Server::start("group-two", &developer);
    let gone = format!("127.0.0.1:{}", free_port());
    let local = Local::start(
        "group-local",
        &developer,
        &format!(
            "{}{}{}",
            entry(
                "one",
                &one.remote.to_string(),
                Some("shop"),
                &one.fingerprint
            ),
            entry(
                "two",
                &two.remote.to_string(),
                Some("shop"),
                &two.fingerprint
            ),
            entry("gone", &gone, Some("shop"), &one.fingerprint),
        ),
    );
    let body = r#"{"scope":{"kind":"everything"},"records":["requests"],"seconds":60}"#;
    let (status, armed) = local.call("POST", "/api/captures?group=shop", Some(body));
    assert_eq!(status, 200, "{armed}");
    assert!(
        armed["servers"]["one"]["servers"][0]["id"].is_string(),
        "{armed}"
    );
    assert!(
        armed["servers"]["two"]["servers"][0]["id"].is_string(),
        "{armed}"
    );
    assert!(armed["servers"]["gone"]["missing"].is_string(), "{armed}");

    let said = || format!("{}\n{}", one.running.said(), two.running.said());
    one.get("/older");
    wait(
        "the first request",
        || {
            local
                .rows("remote=one")
                .iter()
                .any(|(_, path)| path == "/older")
        },
        said,
    );
    two.get("/newer");
    let mut rows = Vec::new();
    wait(
        "both requests in the group's list",
        || {
            rows = local.rows("group=shop");
            rows.iter().any(|(_, path)| path == "/newer")
        },
        said,
    );
    assert_eq!(
        rows,
        [
            ("two".to_owned(), "/newer".to_owned()),
            ("one".to_owned(), "/older".to_owned())
        ]
    );
    let (_, page) = local.call("GET", "/api/requests?group=shop", None);
    assert!(page["servers"]["gone"]["missing"].is_string(), "{page}");
    assert!(page["servers"]["one"]["watermark"].is_i64(), "{page}");

    // The capture list names the ceiling the server's `[debug.remote]` writes, at its defaults.
    let (status, mut captures) = local.call("GET", "/api/captures?remote=one", None);
    assert_eq!(status, 200, "{captures}");
    assert_eq!(
        captures["ceiling"],
        serde_json::json!({ "allow": ["requests", "queries"], "max_window_seconds": 900 }),
        "{captures}"
    );
    let (_, mut servers) = local.call("GET", "/api/servers", None);
    let written: Vec<String> = [
        ("servers.json", viewer_servers(&mut servers)),
        ("captures.json", viewer_captures(&mut captures)),
    ]
    .into_iter()
    .filter_map(|(name, value)| fixture(name, value))
    .collect();
    assert!(
        written.is_empty(),
        "the viewer's fixtures changed; commit them with the API change: {written:?}"
    );
}

/// `servers` with what differs on each run replaced: each address, fingerprint and file, and
/// the developer's key.
fn viewer_servers(servers: &mut serde_json::Value) -> &serde_json::Value {
    for server in servers["servers"].as_array_mut().expect("a list") {
        let name = server["name"].as_str().expect("a name").to_owned();
        server["address"] = format!("debug-{name}.example.com:9443").into();
        server["fingerprint"] = "sha256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=".into();
        server["file"] = "nvs.toml".into();
    }
    servers["key"] = "ed25519:11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=".into();
    servers
}

/// `captures` with what differs on each run replaced: each id and the seconds left.
fn viewer_captures(captures: &mut serde_json::Value) -> &serde_json::Value {
    for (n, row) in captures["armed"]
        .as_array_mut()
        .expect("a list")
        .iter_mut()
        .enumerate()
    {
        row["id"] = format!("4242-{}", n + 1).into();
        row["seconds_left"] = 59.into();
    }
    captures["ended"] = serde_json::json!([]);
    captures
}

/// A proxy on one shared port, set up the way a proxy on a host's port 443 routes by ALPN: it reads
/// each ClientHello, sends one that offers `nvs-debug/1` to `debug` and every other one to `other`,
/// and copies the bytes both ways without ending TLS. `routed` has one entry per connection, `true`
/// for each that went to `debug`.
struct Router {
    addr: SocketAddr,
    routed: Arc<Mutex<Vec<bool>>>,
}

impl Router {
    fn start(debug: SocketAddr, other: SocketAddr) -> Self {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("the router binds");
        let addr = socket.local_addr().expect("the router's address");
        let routed = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&routed);
        thread::spawn(move || {
            for client in socket.incoming().map_while(Result::ok) {
                let log = Arc::clone(&log);
                thread::spawn(move || Self::route(client, debug, other, &log));
            }
        });
        Self { addr, routed }
    }

    /// Reads `client` until its ClientHello is whole, picks the target by its ALPN list, sends it
    /// the bytes read so far, and copies both ways until either side closes.
    fn route(
        mut client: TcpStream,
        debug: SocketAddr,
        other: SocketAddr,
        routed: &Mutex<Vec<bool>>,
    ) {
        let _ = client.set_read_timeout(Some(BOUND));
        let mut acceptor = rustls::server::Acceptor::default();
        let mut read = Vec::new();
        let to_debug = loop {
            let mut chunk = [0_u8; 4096];
            let Ok(n @ 1..) = client.read(&mut chunk) else {
                return;
            };
            read.extend_from_slice(&chunk[..n]);
            if acceptor.read_tls(&mut &chunk[..n]).is_err() {
                return;
            }
            match acceptor.accept() {
                Ok(Some(accepted)) => {
                    break accepted.client_hello().alpn().is_some_and(|mut offered| {
                        offered.any(|protocol| protocol == nvs_config::debug_remote::ALPN)
                    });
                }
                Ok(None) => {}
                Err(_) => return,
            }
        };
        routed.lock().push(to_debug);
        let Ok(mut target) = TcpStream::connect(if to_debug { debug } else { other }) else {
            return;
        };
        if target.write_all(&read).is_err() {
            return;
        }
        let (Ok(mut back), Ok(mut out)) = (target.try_clone(), client.try_clone()) else {
            return;
        };
        let up = thread::spawn(move || {
            let _ = std::io::copy(&mut client, &mut target);
            let _ = target.shutdown(std::net::Shutdown::Write);
        });
        let _ = std::io::copy(&mut back, &mut out);
        let _ = out.shutdown(std::net::Shutdown::Write);
        let _ = up.join();
    }

    fn routed(&self) -> Vec<bool> {
        self.routed.lock().clone()
    }
}

/// The application's side of the shared port in [`Router`]: it takes each connection, counts it
/// and closes it.
fn other_side() -> (SocketAddr, Arc<Mutex<usize>>) {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("the other side binds");
    let addr = socket.local_addr().expect("the other side's address");
    let taken = Arc::new(Mutex::new(0));
    let count = Arc::clone(&taken);
    thread::spawn(move || {
        for stream in socket.incoming().map_while(Result::ok) {
            *count.lock() += 1;
            drop(stream);
        }
    });
    (addr, taken)
}

/// Sends a ClientHello that offers `h2` and `http/1.1` to `addr`, as a browser does, and waits
/// until the far side closes.
fn browser_hello(addr: SocketAddr) {
    let provider = Arc::new(nvs_host::tls::classical_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the default versions")
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let name = rustls::pki_types::ServerName::try_from("shop.example.com").expect("a name");
    let session = rustls::ClientConnection::new(Arc::new(config), name).expect("a session");
    let tcp = TcpStream::connect(addr).expect("the router takes a connection");
    tcp.set_read_timeout(Some(BOUND)).expect("a timeout is set");
    let mut stream = rustls::StreamOwned::new(session, tcp);
    assert!(
        stream.write_all(b"GET / HTTP/1.1\r\n\r\n").is_err(),
        "the other side ends every connection, so no handshake completes"
    );
}

/// A server reached through a proxy that shares its port by ALPN: the developer's client offers
/// `nvs-debug/1`, the proxy sends it to the remote listener without ending TLS, and the pinned
/// fingerprint and the listed key still meet end to end. A developer whose key is not listed ends
/// in the handshake through the same route, and a browser's hello goes to the other side.
// covers: directive:debug.remote
// covers: directive:debug.server
#[test]
fn debug_alpn_route_a_proxy_on_a_shared_port_reaches_the_service_only_with_a_listed_key() {
    let developer = Developer::new();
    let stranger = Developer::new();
    let server = Server::start("alpn-server", &developer);
    let (other, taken) = other_side();
    let router = Router::start(server.remote, other);
    let servers = entry("one", &router.addr.to_string(), None, &server.fingerprint);

    let local = Local::start("alpn-local", &developer, &servers);
    let (status, page) = local.call("GET", "/api/requests?remote=one", None);
    assert_eq!(status, 200, "{page}\n{}", server.running.said());
    assert_eq!(router.routed(), [true], "the client offers `nvs-debug/1`");

    let refused = Local::start("alpn-stranger", &stranger, &servers);
    let (status, page) = refused.call("GET", "/api/requests?remote=one", None);
    assert_eq!(status, 502, "{page}");
    assert_eq!(router.routed(), [true, true]);

    browser_hello(router.addr);
    assert_eq!(router.routed(), [true, true, false]);
    wait(
        "the other side's connection",
        || *taken.lock() == 1,
        || server.running.said(),
    );
}

/// Writes `value` to `viewer/test/fixtures/<name>` when the committed file differs, and gives the
/// path it wrote. `viewer/test/api.test.ts` checks the file against the viewer's types.
fn fixture(name: &str, value: &serde_json::Value) -> Option<String> {
    let fixture = nvs_repo::path(&format!("viewer/test/fixtures/{name}"));
    let written = serde_json::to_string_pretty(value).expect("JSON") + "\n";
    let committed = std::fs::read_to_string(&fixture).unwrap_or_default();
    if committed.replace("\r\n", "\n") == written {
        return None;
    }
    std::fs::write(&fixture, &written).expect("the fixture is writable");
    Some(fixture.display().to_string())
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
