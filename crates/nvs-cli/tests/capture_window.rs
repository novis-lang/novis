//! An armed capture on a running production `nvs serve`, from outside the process
//! (`rule:testing/a-capture-is-armed-for-a-window`).
//!
//! Each case starts the built server with `[debug.remote]` and no `[debug] store`, so nothing is
//! recorded until a capture is armed. It arms one with the endpoint's `capture 1` line, as the
//! server's own `nvs debug` does, or through the service's `/api/captures` routes with the listed
//! key, sends requests on one connection, and reads the server's index through the remote
//! listener with that key. One connection keeps every request on one
//! core's spool writer, in order, so once a later request is in the index every earlier one that
//! was recorded is too. Nothing waits on time: each wait polls until [`BOUND`] runs out.

use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::{BOOT, POLL};
use parking_lot::Mutex;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};

/// How long one change has to arrive before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// What the service prints once the remote listener is bound.
const LISTENS: &str = "the remote debug service listens on `";

/// The program every case serves: one route with a pattern, a point at `/point`, and `ok`.
const APP: &str = "<?nvs
class Pages {
    #[Core\\Route(path: \"/users/{id}\", method: Core\\Http\\Method::Get)]
    #[Core\\Access(allow: Core\\Audience::Public)]
    public function show(int $id): string { return \"user\"; }
}

if (Core\\Request::path() == \"/point\") {
    echo Core\\Debug::recordIfArmed(\"checkout\") ? \"armed\" : \"not armed\";
} else {
    echo \"ok\";
}
";

/// A private data folder, named so the reload endpoint fits a socket path on every runner.
fn data_folder() -> nvs_repo::Scratch {
    nvs_repo::scratch_private_for_socket("c", "run/serve-99999-1700000000000.new")
}

/// A running `nvs serve app.nvs` whose `[debug.remote]` lists one key as `ana`.
struct Served {
    child: Child,
    dir: PathBuf,
    data: nvs_repo::Scratch,
    addr: SocketAddr,
    remote: SocketAddr,
    key: rcgen::KeyPair,
    stderr: Arc<Mutex<String>>,
}

impl Served {
    fn start(case: &str) -> Self {
        let data = data_folder();
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).expect("an Ed25519 key");
        let public: [u8; 32] = key
            .public_key_raw()
            .try_into()
            .expect("an Ed25519 public key");
        // The listener has no default port and refuses port 0, so the test takes a port the OS
        // gives and frees it for the service.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|socket| socket.local_addr())
            .expect("a free port")
            .port();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("capture-window-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        std::fs::write(dir.join("app.nvs"), APP).expect("the program is written");
        std::fs::write(
            dir.join("nvs.toml"),
            format!(
                "[server]\ndrain_timeout = \"5s\"\n\n[debug]\nlisten = \"127.0.0.1:0\"\n\n\
                 [debug.remote]\nlisten = \"127.0.0.1:{port}\"\n\
                 keys = [{{ name = \"ana\", key = \"{}\" }}]\nmax_window = \"1m\"\n",
                nvs_config::debug_remote::spell_key(&public)
            ),
        )
        .expect("the configuration is written");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data.path())
            // `--probe` makes the endpoint answer the `idle 1` line.
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0", "--probe"])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let stderr = Arc::new(Mutex::new(String::new()));
        let (sent_remote, remote) = crossbeam_channel::unbounded();
        let err_pipe = child.stderr.take().expect("standard error is piped");
        let collected = Arc::clone(&stderr);
        thread::spawn(move || {
            for line in BufReader::new(err_pipe).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix(LISTENS) {
                    let _ = sent_remote.send(rest.split('`').next().unwrap_or("").to_owned());
                }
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
        let said = |stderr: &Arc<Mutex<String>>| stderr.lock().clone();
        let Ok(addr) = bound.recv_timeout(BOOT) else {
            let _ = child.kill();
            panic!(
                "`nvs serve` did not listen within {BOOT:?}: {}",
                said(&stderr)
            );
        };
        let Ok(remote) = remote.recv_timeout(BOUND) else {
            let _ = child.kill();
            panic!("the remote listener was not bound: {}", said(&stderr));
        };
        Self {
            child,
            dir,
            data,
            addr: addr.parse().expect("the printed address"),
            remote: remote.parse().expect("the printed remote address"),
            key,
            stderr,
        }
    }

    fn said(&self) -> String {
        self.stderr.lock().clone()
    }

    /// This server's reload endpoint in `run/`, once it is open.
    fn endpoint(&self) -> PathBuf {
        let prefix = format!("serve-{}-", self.child.id());
        let run = self.data.join("run");
        let mut found = None;
        wait(
            "the reload endpoint",
            || {
                found = std::fs::read_dir(&run).ok().and_then(|entries| {
                    entries
                        .filter_map(Result::ok)
                        .map(|entry| entry.path())
                        .find(|path| {
                            path.file_name()
                                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
                                && path.extension().is_none_or(|ext| ext != "new")
                        })
                });
                found.is_some()
            },
            || self.said(),
        );
        found.expect("the wait ended on an endpoint")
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

    /// Arms `scope` for `seconds`, recording `records`, and returns the capture's id.
    fn arm(&self, scope: &serde_json::Value, seconds: u64) -> u64 {
        let arm = serde_json::json!({
            "key": "ana",
            "scope": scope,
            "records": ["requests"],
            "seconds": seconds,
        });
        let reply = self.line(&format!("capture 1 {arm}"));
        reply["id"]
            .as_u64()
            .unwrap_or_else(|| panic!("the arm was refused: {reply}"))
    }

    /// A keep-alive connection to the application.
    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(self.addr).expect("the server takes a connection");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        stream
    }

    /// Sends one request to the remote listener with the listed key, and returns the status code
    /// and the body. `body` is a JSON body sent with `content_type`.
    fn remote(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &str)>,
    ) -> (u16, serde_json::Value) {
        let pinned = CertificateDer::from_pem_file(self.data.join("debug").join("remote.crt"))
            .expect("the service wrote its certificate");
        let provider = Arc::new(nvs_host::tls::classical_provider());
        let cert = rcgen::CertificateParams::new(Vec::<String>::new())
            .and_then(|params| params.self_signed(&self.key))
            .expect("a client certificate");
        let private = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(self.key.serialize_der()));
        let config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("the provider has TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                cert: pinned,
                algorithms: provider.signature_verification_algorithms,
            }))
            .with_client_auth_cert(vec![cert.der().clone()], private)
            .expect("the client certificate and its key");
        let name = ServerName::try_from("debug.example.com").expect("a valid name");
        let conn = rustls::ClientConnection::new(Arc::new(config), name).expect("a client");
        let stream = TcpStream::connect(self.remote).expect("the remote listener accepts");
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a timeout is set");
        let mut tls = rustls::StreamOwned::new(conn, stream);
        let sent = body.map_or(String::new(), |(content_type, body)| {
            format!(
                "Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        });
        let sent = if sent.is_empty() { "\r\n" } else { &sent };
        write!(
            tls,
            "{method} {path} HTTP/1.1\r\nHost: debug.example.com\r\nConnection: close\r\n{sent}"
        )
        .expect("the request is sent");
        let mut bytes = Vec::new();
        let _ = tls.read_to_end(&mut bytes);
        let answer = String::from_utf8_lossy(&bytes).into_owned();
        let status = answer
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3))
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no status line: {answer}"));
        let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        let value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
        (status, value)
    }

    /// The paths of the requests in the server's index, read with the listed key.
    fn recorded(&self) -> Vec<String> {
        let (status, page) = self.remote("GET", "/api/requests", None);
        assert_eq!(status, 200, "{page}");
        page["requests"]
            .as_array()
            .expect("a list of requests")
            .iter()
            .filter_map(|row| row["path"].as_str().map(str::to_owned))
            .collect()
    }

    /// Waits until the index has a request for `path`, and returns every recorded path.
    fn recorded_once(&self, path: &str) -> Vec<String> {
        let mut paths = Vec::new();
        wait(
            &format!("a recorded request for `{path}`"),
            || {
                paths = self.recorded();
                paths.iter().any(|recorded| recorded == path)
            },
            || self.said(),
        );
        paths
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Sends `GET path` on `stream` with `header`, and returns the body.
fn get(stream: &mut TcpStream, path: &str, header: Option<(&str, &str)>) -> String {
    let extra = header.map_or(String::new(), |(name, value)| {
        format!("{name}: {value}\r\n")
    });
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\n{extra}\r\n"
    )
    .expect("the request is sent");
    let mut reader = BufReader::new(stream.try_clone().expect("the stream is cloned"));
    let mut length = None;
    let mut chunked = false;
    let mut line = String::new();
    reader.read_line(&mut line).expect("the status line");
    assert!(line.starts_with("HTTP/1.1 200"), "`{path}` answered {line}");
    loop {
        line.clear();
        reader.read_line(&mut line).expect("a header");
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let lower = header.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().ok();
        }
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            line.clear();
            reader.read_line(&mut line).expect("a chunk size");
            let size = usize::from_str_radix(line.trim(), 16).expect("a chunk size in hex");
            let mut chunk = vec![0; size + 2];
            reader.read_exact(&mut chunk).expect("a chunk");
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    } else {
        let mut whole = vec![0; length.expect("a length or chunks")];
        reader.read_exact(&mut whole).expect("the body");
        body = whole;
    }
    String::from_utf8_lossy(&body).into_owned()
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

/// A server certificate verifier that passes the one certificate the service wrote.
#[derive(Debug)]
struct Pinned {
    cert: CertificateDer<'static>,
    algorithms: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.cert.as_ref() {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("another certificate".to_owned()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// A route capture records the requests whose route has its pattern, and a header capture the
/// requests with its header. Nothing else is recorded, and an arm past the ceiling is refused.
// covers: directive:debug.remote
#[test]
fn capture_window_records_the_requests_it_matches_and_no_other() {
    let served = Served::start("matches");
    let past = serde_json::json!({
        "key": "ana",
        "scope": { "kind": "everything" },
        "records": ["bodies"],
        "seconds": 10,
    });
    let refused = served.line(&format!("capture 1 {past}"));
    assert_eq!(refused["limit"], "allow", "{refused}");
    let long = serde_json::json!({
        "key": "ana",
        "scope": { "kind": "everything" },
        "records": ["requests"],
        "seconds": 3600,
    });
    let refused = served.line(&format!("capture 1 {long}"));
    assert_eq!(refused["limit"], "max_window", "{refused}");

    served.arm(
        &serde_json::json!({ "kind": "route", "pattern": "/users/{id}" }),
        60,
    );
    served.arm(
        &serde_json::json!({ "kind": "header", "name": "x-marker", "value": "1" }),
        60,
    );
    let mut stream = served.connect();
    assert_eq!(get(&mut stream, "/other", None), "ok");
    assert_eq!(get(&mut stream, "/users/7", None), "ok");
    assert_eq!(get(&mut stream, "/another", None), "ok");
    assert_eq!(get(&mut stream, "/marked", Some(("X-Marker", "1"))), "ok");
    let paths = served.recorded_once("/marked");
    assert!(paths.iter().any(|path| path == "/users/7"), "{paths:?}");
    assert!(
        !paths
            .iter()
            .any(|path| path == "/other" || path == "/another"),
        "a request no capture matches is not recorded: {paths:?}"
    );
}

/// The endpoint's `heap 1` line reads the process's live heap. Two readings of a server with no
/// work between them are the same to the byte.
///
/// The server first reaches the long idle, and the test waits until the compile check's pass
/// that unloaded the program ended its collect. A server that has just started still runs its
/// start work, which read 89 KB between two readings under load. Then the test moves the clock
/// past the short idle until every core rests. A core whose last turn of work landed as the
/// clock moved does not rest at that move, and two readings then differed by 24 bytes. A rest
/// ends its core's blocking threads, and a thread frees its last blocks after the move is
/// answered. So the test reads until two readings in a row are equal, and fails if they never
/// are.
#[test]
fn the_heap_line_reads_the_same_live_heap_twice_at_rest() {
    let served = Served::start("heap");
    let rests = || {
        served.line("heap 1")["rests"]
            .as_u64()
            .unwrap_or_else(|| panic!("the reply has the rests: {}", served.said()))
    };
    let before = rests();
    let mut moved = served.line("idle 1 630");
    // The reply comes after a bound even when a core has not read the moved clock yet, and a
    // loaded host can start its cores slower than that bound. A move by 0 seconds waits for the
    // same clock again, so the test asks until every core has read it.
    wait(
        "every core reads the moved clock",
        || {
            if moved["answered"] != moved["cores"] {
                moved = served.line("idle 1 0");
            }
            moved["answered"] == moved["cores"]
        },
        || served.said(),
    );
    wait(
        "the long idle's pass",
        || rests() != before,
        || served.said(),
    );
    let mut resting = moved["resting"].clone();
    for _ in 0..2 {
        if resting == moved["cores"] {
            break;
        }
        resting = served.line("idle 1 30")["resting"].clone();
    }
    assert_eq!(
        resting,
        moved["cores"],
        "every core rests: {}",
        served.said()
    );
    // A reading beside a pass of the compile check counts bytes the pass frees, so it is no
    // reading at rest.
    let live = || {
        let reply = served.line("heap 1");
        (reply["passing"] == false).then(|| {
            reply["live"]
                .as_i64()
                .expect("the reply has the live bytes")
        })
    };
    let mut last = live();
    wait(
        "two equal readings of the resting heap",
        || {
            let now = live();
            std::mem::replace(&mut last, now) == now && now.is_some()
        },
        || served.said(),
    );
    assert!(last > Some(0), "a served program holds memory: {last:?}");
}

/// A capture records nothing once its window passed, and a point records only while armed.
// covers: directive:debug.remote, Core\Debug::recordIfArmed
#[test]
fn capture_window_ends_at_its_window_and_a_point_records_only_while_armed() {
    let served = Served::start("window");
    let mut stream = served.connect();
    assert_eq!(get(&mut stream, "/point", None), "not armed");

    let late = served.arm(
        &serde_json::json!({ "kind": "header", "name": "x-late", "value": "1" }),
        1,
    );
    let mut ended = false;
    wait(
        "the window's end",
        || {
            let listed = served.line("captures 1");
            ended |= listed["ended"].as_array().is_some_and(|all| {
                all.iter()
                    .any(|one| one["id"] == late && one["end"] == "window")
            });
            ended
        },
        || served.said(),
    );
    assert_eq!(get(&mut stream, "/late", Some(("X-Late", "1"))), "ok");

    served.arm(
        &serde_json::json!({ "kind": "point", "name": "checkout" }),
        60,
    );
    assert_eq!(get(&mut stream, "/point", None), "armed");
    let paths = served.recorded_once("/point");
    assert_eq!(
        paths.iter().filter(|path| *path == "/point").count(),
        1,
        "only the request that reached the armed point is recorded: {paths:?}"
    );
    assert!(
        !paths.iter().any(|path| path == "/late"),
        "a request after the window is not recorded: {paths:?}"
    );
}

/// A remote developer arms a capture with `POST /api/captures`, and it records under the name of
/// the key they connected with. `DELETE` ends it, and the server's index has a `remote` record of
/// the arm and of the end, each with the key's name. A body that names a key and a body that is
/// not JSON are refused.
// covers: directive:debug.remote
#[test]
fn capture_window_is_armed_and_ended_through_the_service_routes() {
    let served = Served::start("routes");
    let arm = serde_json::json!({
        "scope": { "kind": "header", "name": "x-remote", "value": "1" },
        "records": ["requests"],
        "seconds": 60,
    })
    .to_string();
    let (status, _) = served.remote("POST", "/api/captures", Some(("text/plain", &arm)));
    assert_eq!(status, 415, "a remote arm without a JSON body is refused");
    let named = serde_json::json!({
        "key": "bo",
        "scope": { "kind": "everything" },
        "records": ["requests"],
        "seconds": 60,
    })
    .to_string();
    let (status, reply) =
        served.remote("POST", "/api/captures", Some(("application/json", &named)));
    assert_eq!(status, 400, "a body that names a key is refused: {reply}");

    let (status, reply) = served.remote("POST", "/api/captures", Some(("application/json", &arm)));
    assert_eq!(status, 200, "{reply}\n{}", served.said());
    let id = reply["servers"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("the server armed no capture: {reply}"))
        .to_owned();
    assert_eq!(
        id.split_once('-').map(|(pid, _)| pid),
        Some(served.child.id().to_string().as_str()),
        "a capture's id starts with its server's process id: {id}"
    );
    let (status, listed) = served.remote("GET", "/api/captures", None);
    assert_eq!(status, 200, "{listed}");
    let armed = listed["armed"]
        .as_array()
        .expect("a list of armed captures");
    assert!(
        armed
            .iter()
            .any(|one| one["id"] == id.as_str() && one["key"] == "ana"),
        "the capture is armed under the connected key's name: {listed}"
    );

    let mut stream = served.connect();
    assert_eq!(get(&mut stream, "/before", None), "ok");
    assert_eq!(get(&mut stream, "/remote", Some(("X-Remote", "1"))), "ok");
    let paths = served.recorded_once("/remote");
    assert!(!paths.iter().any(|path| path == "/before"), "{paths:?}");

    let (status, reply) = served.remote("DELETE", &format!("/api/captures/{id}"), None);
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["ended"], true, "{reply}");
    let (status, _) = served.remote("DELETE", &format!("/api/captures/{id}"), None);
    assert_eq!(status, 404, "a capture ends once");
    assert_eq!(get(&mut stream, "/after", Some(("X-Remote", "1"))), "ok");
    served.arm(
        &serde_json::json!({ "kind": "header", "name": "x-marker", "value": "1" }),
        60,
    );
    assert_eq!(get(&mut stream, "/marked", Some(("X-Marker", "1"))), "ok");
    let paths = served.recorded_once("/marked");
    assert!(
        !paths.iter().any(|path| path == "/after"),
        "a request after the capture ended is not recorded: {paths:?}"
    );

    let armed = format!("`ana` armed the capture `{id}`.");
    let ended = format!("The capture `{id}` of `ana` ended: disarm.");
    wait(
        "the arm's and the end's log records",
        || {
            let (_, rows) = served.remote("GET", "/api/stream?kind=log&server=remote", None);
            let rows = rows.to_string();
            rows.contains(&armed) && rows.contains(&ended)
        },
        || served.said(),
    );
}
