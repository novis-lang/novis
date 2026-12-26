//! `nvs run --request <file>`: the program answers the request that file
//! describes, and refuses to invent one where no file was named.
//!
//! Through the built binary rather than against `inbound_from` directly, for
//! the reason the `bundle` suite already writes down — `nvs-cli` has no
//! library target — and because what is asserted here is the whole crossing
//! and not one link of it: `nvs_test::request`'s file is read into an
//! `Inbound`, the `Ctx` carries it, and `Core\Request` answers off it. A test
//! that stopped at the carrier would pass while the program still saw
//! nothing.
//!
//! The format itself is `nvs_test::request`'s and is asserted there;
//! `rule:security/request-state-throws-in-an-isolate` is what the second test
//! pins.
//!
//! The cases from `Served` on run `nvs serve` itself, because the `Host` a
//! request arrives with and the size of its body are checked at the door,
//! before a request file could describe them, and because the debug spool's
//! `request` line is written there too.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

/// The directory every fixture in this file lives in.
fn fixtures() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", "request"]
        .iter()
        .collect()
}

/// Runs the fixture program, answering the named request file where there is
/// one, and hands back the whole result: one test wants the output and the
/// other wants the refusal.
fn run(request: Option<&str>) -> Output {
    let data = nvs_repo::scratch_private("nvsdata");
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("run");
    if let Some(file) = request {
        command.arg("--request").arg(fixtures().join(file));
    }
    command
        .arg(fixtures().join("reads-the-request.nvs"))
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

#[test]
fn a_request_file_becomes_the_inbound_the_program_answers() {
    let out = run(Some("reads-the-request.nvsr"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the program answers it: {stderr}");
    // Every line is a section of the file: the verb, the path, one field of
    // the query, one header, one cookie off the `cookie` field, and the body
    // verbatim to its trailing newline.
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "method: POST\npath: /users\nquery: novis\nheader: 7\ncookie: abc123\nbody: name=ada\n"
    );
}

#[test]
fn a_run_without_a_request_file_answers_no_request() {
    let out = run(None);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "there is no request to answer");
    // Refused rather than answered empty, and refused as the program's own
    // mistake: "no request arrived" and "the request sent nothing" are
    // different facts, and a peer must never be able to raise this.
    assert!(
        stderr.contains("LogicError"),
        "the program's mistake: {stderr}"
    );
    assert!(
        stderr.contains("there is no request here"),
        "it says which of the two states this is: {stderr}"
    );
    assert!(
        out.stdout.is_empty(),
        "nothing is answered before the refusal"
    );
}

/// `rule:security/csrf-is-on-by-default`: a write read off a request file
/// crosses the door `Core\Test::request` crosses, so a token this server never
/// issued reaches the gate as a CSRF refusal and the handler does not run.
#[test]
fn a_request_file_with_a_forged_token_is_refused_before_its_handler() {
    let data = nvs_repo::scratch_private("nvsdata");
    let csrf = fixtures().join("csrf");
    // Run from the fixture's folder, which is where its `nvs.toml` with the
    // key is found.
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(&csrf)
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("run")
        .arg("--request")
        .arg(csrf.join("forged-write.nvsr"))
        .arg(csrf.join("forged-write.nvs"))
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the gate answers it: {stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "refused");
}

/// Runs the event-stream fixture as the answer to the fixture request, with
/// the events file beside it where `events` says so.
fn stream(events: bool) -> Output {
    let data = nvs_repo::scratch_private("nvsdata");
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("run")
        .arg("--request")
        .arg(fixtures().join("reads-the-request.nvsr"));
    if events {
        command
            .arg("--events")
            .arg(fixtures().join("opens-an-event-stream.nvse"));
    }
    command
        .arg(fixtures().join("opens-an-event-stream.nvs"))
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

/// `rule:concurrency/two-doors-one-isolate`: every request is offered the SSE
/// cell, so the stream its `Core\Sse::upgrade` prepared starts once it has
/// ended, and `--events` feeds that stream rather than the request. Only the
/// topic the stream subscribed to reaches it, and the connection's own `echo`
/// follows the stream.
// covers: Core\Sse::upgrade
#[test]
fn a_request_that_upgrades_to_an_event_stream_runs_it_fed_from_the_events_file() {
    let out = stream(true);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the request ended normally: {stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "data: hello ada\n\nevent: news\ndata: first\n\nevent: news\ndata: second\n\nclient left\n"
    );
}

/// With no `--events` the feed is empty, so the stream's first wait ends it
/// as a client that left does, and the run still ends.
// covers: Core\Sse::upgrade
#[test]
fn an_upgraded_event_stream_with_no_events_file_ends_at_its_first_wait() {
    let out = stream(false);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the request ended normally: {stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "data: hello ada\n\nclient left\n"
    );
}

/// A running `nvs serve app.nvs` in a directory named for the case. Dropping it
/// stops the process and removes the directory.
///
/// It holds the data folder's `debug/service.lock`, so the `nvs debug` a
/// development server with `[debug] store` on starts exits at once. These cases
/// read the spool files themselves, and that service would read and delete them.
struct Served {
    child: Child,
    addr: SocketAddr,
    dir: PathBuf,
    /// Dropped before `data`, which removes the folder the lock file is in.
    _service: std::fs::File,
    data: nvs_repo::Scratch,
}

impl Served {
    /// Starts a program that prints `ran` on a free loopback port.
    fn start(case: &str) -> Self {
        Self::serving(case, "<?nvs\necho \"ran\";\n", None)
    }

    /// Starts `program` on a free loopback port, with `config` as the
    /// directory's `nvs.toml` where there is one.
    ///
    /// # Panics
    ///
    /// When it does not print its `listening on` line within a minute.
    fn serving(case: &str, program: &str, config: Option<&str>) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("request-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        std::fs::write(dir.join("app.nvs"), program).expect("the program is written");
        if let Some(config) = config {
            std::fs::write(dir.join("nvs.toml"), config).expect("the configuration is written");
        }
        let data = nvs_repo::scratch_private("nvsdata");
        nvs_config::data::create_private_dir(&data.join("debug"))
            .expect("the data folder's `debug` folder is created");
        let service = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data.join("debug").join("service.lock"))
            .expect("the service lock opens");
        service
            .lock()
            .expect("no service runs for a fresh data folder");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(&*data)
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let out = child.stdout.take().expect("standard output is piped");
        let (sent, bound) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix("listening on http://") {
                    let _ = sent.send(
                        rest.split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                    );
                }
            }
        });
        let Ok(addr) = bound.recv_timeout(Duration::from_secs(60)) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`nvs serve` did not start listening");
        };
        Self {
            child,
            addr: addr.parse().expect("the server printed an address"),
            dir,
            _service: service,
            data,
        }
    }

    /// The status line the server answers `raw` with.
    fn status_of(&self, raw: &[u8]) -> String {
        let mut stream = TcpStream::connect(self.addr).expect("the server answers");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("a read timeout is set");
        stream.write_all(raw).expect("the request is sent");
        let mut line = String::new();
        BufReader::new(stream)
            .read_line(&mut line)
            .expect("an answer arrives");
        line.trim_end().to_owned()
    }

    /// The whole answer the server writes to `raw`, which closes the connection.
    fn answer_to(&self, raw: &[u8]) -> String {
        let mut stream = TcpStream::connect(self.addr).expect("the server answers");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("a read timeout is set");
        stream.write_all(raw).expect("the request is sent");
        let mut answer = Vec::new();
        std::io::Read::read_to_end(&mut stream, &mut answer).expect("an answer arrives");
        String::from_utf8_lossy(&answer).into_owned()
    }

    /// The raw bytes of every sealed spool file in the data folder, once those files hold
    /// `requests` `request` lines between them, and those lines.
    ///
    /// # Panics
    ///
    /// When the files do not hold that many within a minute. The server seals a file a quarter
    /// of a second after its first line.
    fn spooled(&self, requests: usize) -> (Vec<u8>, Vec<nvs_runtime::spool::Request>) {
        self.spooled_as(requests, "request", |record| match record {
            nvs_runtime::spool::Record::Request(request) => Some(*request),
            _ => None,
        })
    }

    /// The `query` of every `query` event in the sealed spool files, once there are `queries`.
    ///
    /// # Panics
    ///
    /// As [`Self::spooled`] does.
    fn spooled_queries(&self, queries: usize) -> Vec<nvs_runtime::spool::Query> {
        self.spooled_as(queries, "query", |record| match record {
            nvs_runtime::spool::Record::Event(event) => event.query,
            _ => None,
        })
        .1
    }

    /// The raw bytes of every sealed spool file, once `pick` takes `count` of their lines.
    fn spooled_as<T>(
        &self,
        count: usize,
        what: &str,
        pick: impl Fn(nvs_runtime::spool::Record) -> Option<T>,
    ) -> (Vec<u8>, Vec<T>) {
        let spool = self.data.join("debug").join("spool");
        let until = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let mut raw = Vec::new();
            for entry in std::fs::read_dir(&spool).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "spool") {
                    raw.extend(std::fs::read(&path).unwrap_or_default());
                }
            }
            let found: Vec<T> = String::from_utf8_lossy(&raw)
                .lines()
                .filter_map(|line| nvs_runtime::spool::Line::parse(line).ok())
                .filter_map(|line| pick(line.record))
                .collect();
            if found.len() >= count {
                return (raw, found);
            }
            assert!(
                std::time::Instant::now() < until,
                "the spool holds {} of {count} {what} lines",
                found.len()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `rule:http-server/host-matching-is-on-the-host-part-only`: HTTP/1.1 requires
/// a `Host` line, so the door answers `400` before any mount is chosen. HTTP/1.0
/// does not, and reaches the mount that declares no host.
#[test]
fn an_http_1_1_request_with_no_host_is_a_400() {
    let served = Served::start("no-host");
    assert_eq!(
        served.status_of(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n"),
        "HTTP/1.1 400 Bad Request"
    );
    assert_eq!(
        served.status_of(b"GET / HTTP/1.1\r\nHost: \r\nConnection: close\r\n\r\n"),
        "HTTP/1.1 400 Bad Request",
        "an empty line names no host either"
    );
    assert_eq!(
        served.status_of(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        "HTTP/1.1 200 OK"
    );
    assert!(
        served
            .status_of(b"GET / HTTP/1.0\r\n\r\n")
            .ends_with(" 200 OK"),
        "HTTP/1.0 may leave the line out"
    );
}

/// A `Host` with a byte that is not ASCII is refused at the door. It does not
/// reach the mount that declares no host, as it did when it was read as no
/// host at all. Two `Host` lines are refused the same way.
#[test]
fn a_request_with_a_non_ascii_host_is_a_400() {
    let served = Served::start("non-ascii-host");
    for raw in [
        &b"GET / HTTP/1.1\r\nHost: bl\xc3\xb6g.example.com\r\nConnection: close\r\n\r\n"[..],
        b"GET / HTTP/1.1\r\nHost: bl\xf6g.example.com\r\nConnection: close\r\n\r\n",
        b"GET / HTTP/1.0\r\nHost: bl\xc3\xb6g.example.com\r\n\r\n",
        b"GET / HTTP/1.1\r\nHost: a.example.com\r\nHost: b.example.com\r\nConnection: close\r\n\r\n",
    ] {
        assert!(
            served.status_of(raw).ends_with(" 400 Bad Request"),
            "for {}",
            String::from_utf8_lossy(raw)
        );
    }
    assert_eq!(
        served.status_of(
            b"GET / HTTP/1.1\r\nHost: xn--blg-una.example.com\r\nConnection: close\r\n\r\n"
        ),
        "HTTP/1.1 200 OK",
        "punycode is ASCII"
    );
}

/// `rule:http-server/a-development-server-answers-the-hosts-it-knows`: a
/// development server answers a request from this machine whose `Host` it does
/// not know with `421`, and its body and its log name the host and the key. A host the key
/// lists is answered, and so is `localhost`.
#[test]
fn a_development_server_answers_an_unknown_host_from_this_machine_with_a_logged_421() {
    let served = Served::serving(
        "development-hosts",
        "<?nvs\necho \"ran\";\n",
        Some(
            "[mode]\ndefault = \"development\"\n\n\
             [server]\ndevelopment_hosts = [\"proxy.test\"]\n\n\
             [log]\ntarget = \"file:server.log\"\nformat = \"json\"\n",
        ),
    );
    let answer = served.answer_to(
        b"GET /blog/ HTTP/1.1\r\nHost: app.example.com:8080\r\nConnection: close\r\n\r\n",
    );
    assert!(
        answer.starts_with("HTTP/1.1 421 Misdirected Request\r\n"),
        "an unknown host: {answer}"
    );
    assert!(
        answer.contains("development_hosts") && answer.contains("\"app.example.com\""),
        "the 421's body names the key and the host: {answer}"
    );
    for host in ["proxy.test", "PROXY.test:8080", "localhost"] {
        assert_eq!(
            served.status_of(
                format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()
            ),
            "HTTP/1.1 200 OK",
            "for {host}"
        );
    }

    let log = served.dir.join("server.log");
    let until = std::time::Instant::now() + Duration::from_secs(60);
    let line = loop {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if let Some(line) = text.lines().find(|line| line.contains("\"status\":421")) {
            break line.to_owned();
        }
        assert!(
            std::time::Instant::now() < until,
            "no line for the 421 in the log: {text}"
        );
        thread::sleep(Duration::from_millis(20));
    };
    for wanted in [
        "\"host\":\"app.example.com\"",
        "\"path\":\"/blog/\"",
        "development_hosts",
    ] {
        assert!(line.contains(wanted), "the line has no {wanted}: {line}");
    }
    assert!(
        line.to_ascii_lowercase().contains("\"level\":\"warn\""),
        "a 421 is a `Warn`: {line}"
    );
}

/// A `POST` of `body` with its length declared.
fn post_of(body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw
}

/// A `POST` of `body` in one chunk, with no length declared.
fn chunked_post_of(body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\
         Connection: close\r\n\r\n{:x}\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw.extend_from_slice(b"\r\n0\r\n\r\n");
    raw
}

/// `rule:http-server/request-body-and-upload-total-are-two-caps`: `body()` reads
/// at most the configured `[limits] request_body`. A body of exactly that size
/// is read, and one byte more throws, which the server answers `500`. The
/// door's `upload_total` is far above both, so the refusal is the reader's.
#[test]
fn a_configured_request_body_bounds_a_parsed_body() {
    let served = Served::serving(
        "request-body",
        "<?nvs\nCore\\Request::body();\necho \"read\";\n",
        Some("[limits]\nrequest_body = \"1K\"\n"),
    );
    assert_eq!(
        served.status_of(&post_of(&[b'x'; 1024])),
        "HTTP/1.1 200 OK",
        "a body of exactly `request_body` is read"
    );
    assert_eq!(
        served.status_of(&post_of(&[b'x'; 1025])),
        "HTTP/1.1 500 Internal Server Error",
        "one byte past `request_body` throws"
    );
}

/// `rule:http-server/request-body-and-upload-total-are-two-caps`: the configured
/// `[limits] upload_total` bounds a streamed body. A declared length past it is
/// refused at the door with `413`. A chunked body that crosses it mid-stream
/// ends the walk with an error, which the server answers `500`.
#[test]
fn a_configured_upload_total_bounds_a_streamed_body() {
    let served = Served::serving(
        "upload-total",
        "<?nvs\nforeach (Core\\Request::bodyStream() as var $chunk) {\n}\necho \"read\";\n",
        Some("[limits]\nupload_total = \"1K\"\n"),
    );
    assert_eq!(
        served.status_of(&post_of(&[b'x'; 1024])),
        "HTTP/1.1 200 OK",
        "a body of exactly `upload_total` is streamed"
    );
    assert_eq!(
        served.status_of(&post_of(&[b'x'; 1025])),
        "HTTP/1.1 413 Payload Too Large",
        "a declared length past `upload_total` is refused at the door"
    );
    assert_eq!(
        served.status_of(&chunked_post_of(&[b'x'; 1024])),
        "HTTP/1.1 200 OK",
        "a chunked body of exactly `upload_total` is streamed"
    );
    assert_eq!(
        served.status_of(&chunked_post_of(&[b'x'; 1025])),
        "HTTP/1.1 500 Internal Server Error",
        "a chunked body past `upload_total` ends with an error"
    );
}

/// A program that catches `post()`'s body error and calls `post()` again. The
/// second call throws too, uncaught, so a refused body answers `500`. Were the
/// wire left mid-body, the second call would parse the rest and answer `200`.
const POST_TWICE: &str = "<?nvs\ntry {\n    Core\\Request::formField('x');\n} catch (Throwable) {\n}\n\
                          Core\\Request::formField('x');\necho \"read\";\n";

/// A urlencoded form of exactly `len` bytes, sent in one chunk with no length
/// declared, so its size is learnt only as it is read.
fn chunked_form_of(len: usize) -> Vec<u8> {
    let mut form = b"x=".to_vec();
    form.resize(len, b'a');
    let mut raw = format!(
        "POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nConnection: close\r\n\r\n{len:x}\r\n"
    )
    .into_bytes();
    raw.extend_from_slice(&form);
    raw.extend_from_slice(b"\r\n0\r\n\r\n");
    raw
}

/// `rule:http-server/the-body-is-read-on-demand-under-two-caps`: a chunked form
/// that crosses `[limits] request_body` mid-stream fails `post()`, and every
/// later `post()` fails the same way instead of parsing what the wire has left.
#[test]
fn a_chunked_form_past_request_body_fails_every_post() {
    let served = Served::serving(
        "post-request-body",
        POST_TWICE,
        Some("[limits]\nrequest_body = \"1K\"\n"),
    );
    assert_eq!(
        served.status_of(&chunked_form_of(1024)),
        "HTTP/1.1 200 OK",
        "a chunked form of exactly `request_body` is parsed"
    );
    assert_eq!(
        served.status_of(&chunked_form_of(1025)),
        "HTTP/1.1 500 Internal Server Error",
        "a chunked form past `request_body` fails the caught read and the next one"
    );
}

/// `rule:http-server/request-body-and-upload-total-are-two-caps`: a chunked form
/// that crosses `[limits] upload_total` mid-stream, under a larger
/// `request_body`, fails `post()` at the wire, and the next `post()` fails too.
#[test]
fn a_chunked_form_past_upload_total_fails_every_post() {
    let served = Served::serving(
        "post-upload-total",
        POST_TWICE,
        Some("[limits]\nrequest_body = \"4K\"\nupload_total = \"1K\"\n"),
    );
    assert_eq!(
        served.status_of(&chunked_form_of(1024)),
        "HTTP/1.1 200 OK",
        "a chunked form of exactly `upload_total` is parsed"
    );
    assert_eq!(
        served.status_of(&chunked_form_of(1025)),
        "HTTP/1.1 500 Internal Server Error",
        "a chunked form past `upload_total` fails the caught read and the next one"
    );
}

/// A login handler whose class has a `secret` property, which `jsonAs` and `postAs` fill.
const LOGIN: &str = "<?nvs\n\
    #[Core\\Json\\Derive]\n\
    class Login\n{\n    public tainted string $user;\n\n    \
    public secret tainted string $password;\n\n    \
    public function constructor(tainted string $user, secret tainted string $password)\n    {\n        \
    $this->user = $user;\n        $this->password = $password;\n    }\n}\n\n\
    if (Core\\Request::path() == '/login/form') {\n    \
    var $form = Core\\Request::formFieldsAs<Login>();\n} else {\n    \
    var $json = Core\\Request::jsonAs<Login>();\n}\n\
    echo 'signed in';\n";

/// A `POST` to `path` of `body` as `content_type`, with its length declared.
fn post_to(path: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    raw.extend_from_slice(body);
    raw
}

/// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`: a served
/// `jsonAs<X>()` and `postAs<X>()`, where `X` reaches a `secret` property, under `[debug] store`
/// in `development`. A JSON document and a urlencoded form the decoder reads whole are recorded
/// with the password replaced. A body whose values it cannot find, a document cut short or a
/// multipart form, is recorded as withheld. No byte of any password reaches a spool file.
#[test]
fn a_served_body_read_into_a_class_with_a_secret_is_recorded_or_withheld() {
    let served = Served::serving(
        "spool-login",
        LOGIN,
        Some("[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n"),
    );
    let sent = br#"{"user":"ada@example.com","password":"json-secret-5"}"#;
    let answer = served.answer_to(&post_to("/login/json", "application/json", sent));
    assert!(answer.ends_with("signed in"), "{answer}");
    let urlencoded = b"user=ada%40example.com&password=form-secret-6";
    let answer = served.answer_to(&post_to(
        "/login/form",
        "application/x-www-form-urlencoded",
        urlencoded,
    ));
    assert!(answer.ends_with("signed in"), "{answer}");
    let cut = served.answer_to(&post_to(
        "/login/json",
        "application/json",
        br#"{"user":"cut-user-1","password":"cut-secret-2""#,
    ));
    assert!(cut.starts_with("HTTP/1.1 500"), "{cut}");
    let multipart = b"--b\r\nContent-Disposition: form-data; name=\"user\"\r\n\r\n\
                      form-user-3\r\n--b\r\nContent-Disposition: form-data; name=\"password\"\
                      \r\n\r\nform-secret-4\r\n--b--\r\n";
    let form = served.answer_to(&post_to(
        "/login/form",
        "multipart/form-data; boundary=b",
        multipart,
    ));
    assert!(form.ends_with("signed in"), "{form}");

    let (raw, requests) = served.spooled(4);
    let body_of = |path: &str, withheld: bool| {
        requests
            .iter()
            .filter(|request| request.path == path)
            .map(|request| {
                request
                    .input
                    .as_ref()
                    .expect("development records the input")
                    .body
                    .clone()
            })
            .find(|body| body.withheld == withheld)
            .unwrap_or_else(|| panic!("no request line for {path}: {requests:?}"))
    };
    let recorded = body_of("/login/json", false);
    assert!(recorded.read && !recorded.withheld, "{recorded:?}");
    assert_eq!(
        recorded.bytes().as_deref(),
        Some(&br#"{"user":"ada@example.com","password":"[redacted]"}"#[..])
    );
    let recorded = body_of("/login/form", false);
    assert_eq!(
        recorded.bytes().as_deref(),
        Some(&b"user=ada%40example.com&password=[redacted]"[..])
    );
    for path in ["/login/json", "/login/form"] {
        let withheld = body_of(path, true);
        assert!(withheld.read, "a body the program read is recorded as read");
        assert!(
            withheld.text.is_none() && withheld.base64.is_none(),
            "a withheld body has bytes: {withheld:?}"
        );
    }
    for value in [
        "cut-user-1",
        "cut-secret-2",
        "form-user-3",
        "form-secret-4",
        "json-secret-5",
        "form-secret-6",
    ] {
        assert!(
            !raw.windows(value.len())
                .any(|window| window == value.as_bytes()),
            "`{value}` reached a spool file"
        );
    }
}

/// A page for each way a request can end after `queryParametersAs` read a `secret` property. The
/// property is `pin`, which is not a name the record replaces on its own.
const QUERY_LOGIN: &str = r"<?nvs
#[Core\Json\Derive]
class Login
{
    public tainted string $user;

    public secret tainted string $pin;

    public function constructor(tainted string $user, secret tainted string $pin)
    {
        $this->user = $user;
        $this->pin = $pin;
    }
}

if (Core\Request::path() == '/streamed') {
    var $body = Core\Response::startStream('text/plain');
    $body->write('sign');
    var $late = Core\Request::queryParametersAs<Login>();
    $body->write('ed in');
} elseif (Core\Request::path() == '/named') {
    var $named = Core\Request::queryParametersAs<Login>({ name: 'login' });
    echo 'signed in';
} elseif (Core\Request::path() == '/plain') {
    echo 'signed in';
} else {
    var $whole = Core\Request::queryParametersAs<Login>();
    echo 'signed in';
}
";

/// `rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`: a served
/// `queryParametersAs<X>()`, where `X` has a `secret` property, under `[debug] store` in
/// `development`. The recorded query string has `[redacted]` for that value: after a normal end,
/// under a bracket name, where the decode throws, and where the head of the answer went out
/// first. A parameter named as a credential is replaced with no such call.
#[test]
fn a_served_query_read_into_a_class_with_a_secret_is_recorded_without_it() {
    let served = Served::serving(
        "spool-query-login",
        QUERY_LOGIN,
        Some("[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n"),
    );
    let get = |target: &str| {
        served.answer_to(
            format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
    };
    let whole = get("/whole?user=ada&p%69n=query-secret-1&pin=query-secret-2");
    assert!(whole.ends_with("signed in"), "{whole}");
    let named = get("/named?login[user]=ada&login[pin]=query-secret-3&pin=other");
    assert!(named.ends_with("signed in"), "{named}");
    let thrown = get("/thrown?pin=query-secret-4");
    assert!(thrown.starts_with("HTTP/1.1 500"), "{thrown}");
    let streamed = get("/streamed?user=ada&pin=query-secret-5");
    assert!(streamed.starts_with("HTTP/1.1 200"), "{streamed}");
    let plain = get("/plain?tab=keys&Token=query-secret-6");
    assert!(plain.ends_with("signed in"), "{plain}");

    let (raw, requests) = served.spooled(5);
    let query_of = |path: &str| {
        requests
            .iter()
            .find(|request| request.path == path)
            .and_then(|request| request.input.as_ref())
            .map_or_else(
                || panic!("no request line for {path}: {requests:?}"),
                |input| input.query.as_str(),
            )
    };
    assert_eq!(
        query_of("/whole"),
        "user=ada&p%69n=[redacted]&pin=[redacted]"
    );
    assert_eq!(
        query_of("/named"),
        "login[user]=ada&login[pin]=[redacted]&pin=other"
    );
    assert_eq!(query_of("/thrown"), "pin=[redacted]");
    assert_eq!(query_of("/streamed"), "user=ada&pin=[redacted]");
    assert_eq!(query_of("/plain"), "tab=keys&Token=[redacted]");
    let sent = b"query-secret-";
    assert!(
        !raw.windows(sent.len()).any(|window| window == sent),
        "a secret value of a query string reached a spool file"
    );
}

/// A served program whose statements go out through `execute` on lines 3 and 4, `stream` on
/// line 5 and `query` on line 8.
const QUERIES: &str = "<?nvs
var $db = Core\\Db::open({ driver: Core\\Db\\Driver::Sqlite, path: ':memory:' });
$db->execute('create table t (id integer primary key)', []);
$db->execute('create table t2 (id integer primary key)', []);
foreach ($db->queryEach('select 1 as id', []) as Core\\Db\\Row $row) {
    echo $row->int('id') ?? 0;
}
echo $db->query('select 2 as id', [])->first()?->int('id') ?? 0;
$db->close();
";

/// `rule:observability/a-query-span-names-its-call-site`: each recorded `query` event of a served
/// request names the file and line of the call that sent it, and the hash of that file's text.
/// Two `execute` calls on two lines are two sites, and `stream` and `query` are sites too.
#[test]
fn a_served_query_event_names_the_line_of_its_call() {
    let served = Served::serving(
        "spool-query-site",
        QUERIES,
        Some("[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n"),
    );
    let answer =
        served.answer_to(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(answer.ends_with("12"), "{answer}");

    let queries = served.spooled_queries(4);
    let hash = blake3::hash(QUERIES.as_bytes()).to_hex().to_string();
    let mut sites: Vec<(String, u32)> = queries
        .iter()
        .map(|query| {
            let site = query
                .site
                .as_ref()
                .unwrap_or_else(|| panic!("a traced query names its site: {query:?}"));
            assert!(site.file.ends_with("app.nvs"), "{site:?}");
            assert_eq!(site.hash, hash, "the hash is the file's text: {site:?}");
            (query.sql.clone(), site.line)
        })
        .collect();
    sites.sort_by_key(|(_, line)| *line);
    assert_eq!(
        sites,
        [
            ("create table t (id integer primary key)".to_owned(), 3),
            ("create table t2 (id integer primary key)".to_owned(), 4),
            ("select 1 as id".to_owned(), 5),
            ("select 2 as id".to_owned(), 8),
        ]
    );
}

/// `rule:observability/trace-events-carry-a-kind`: a recorded `cache` event carries its outcome.
/// A plain `get` before the key is written is a miss, the same `get` after a `put` is a hit, and
/// all three calls name the memory tier.
#[test]
fn a_served_cache_get_is_recorded_as_a_miss_and_then_a_hit() {
    let served = Served::serving(
        "spool-cache-outcome",
        "<?nvs\nvar $cache = Core\\Cache::memory();\n\
         echo $cache->get('k') ?? 'none';\n\
         $cache->put('k', 'one');\n\
         echo $cache->get('k') ?? 'none';\n",
        Some("[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n"),
    );
    let answer =
        served.answer_to(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(answer.ends_with("noneone"), "{answer}");

    let (_, mut calls) = served.spooled_as(3, "cache", |record| match record {
        nvs_runtime::spool::Record::Event(event)
            if event.event == nvs_runtime::spool::EventKind::Cache =>
        {
            Some(*event)
        }
        _ => None,
    });
    calls.sort_by_key(|event| event.start_us);
    let seen: Vec<(&str, Option<bool>, Option<nvs_runtime::spool::CacheTier>)> = calls
        .iter()
        .map(|event| (event.label.as_str(), event.outcome.hit, event.outcome.tier))
        .collect();
    let memory = Some(nvs_runtime::spool::CacheTier::Memory);
    assert_eq!(
        seen,
        [
            ("Core\\Cache\\Store::get", Some(false), memory),
            ("Core\\Cache\\Store::put", None, memory),
            ("Core\\Cache\\Store::get", Some(true), memory),
        ]
    );
}

/// A page that seals one secret in the cache, reads it back, and gets another one from a `fill`.
const SEALS_SECRETS: &str = "<?nvs
array<secret bytes> $keys = [Core\\Crypto::generateKey()];
var $cache = Core\\Cache::memory();
secret string $token = 'cache-value-1';
$cache->putSecret('cache-key-1', $token, 1h, $keys);
var $fill = fn (): Core\\Cache\\SecretEntry => Core\\Cache\\SecretEntry::of('cache-value-2', 1h);
var $held = $cache->getSecret('cache-key-1', $keys);
var $filled = $cache->getSecret('cache-key-2', $keys, {fill: $fill});
echo ($held ?? '') == $token && ($filled ?? '') == 'cache-value-2' ? 'sealed' : 'lost';
";

/// `rule:security/secret-sinks-refuse`: the debug record of a request that keeps a secret in the
/// cache has each call, and neither the value nor the key it is stored under.
#[test]
fn a_served_cache_secret_is_recorded_without_its_value_or_its_key() {
    let served = Served::serving(
        "spool-cache-secret",
        SEALS_SECRETS,
        Some("[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n"),
    );
    let answer =
        served.answer_to(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(answer.ends_with("sealed"), "{answer}");

    let (raw, mut calls) = served.spooled_as(3, "cache", |record| match record {
        nvs_runtime::spool::Record::Event(event)
            if event.event == nvs_runtime::spool::EventKind::Cache =>
        {
            Some(event.label)
        }
        _ => None,
    });
    calls.sort();
    assert_eq!(
        calls,
        [
            "Core\\Cache\\Store::getSecret",
            "Core\\Cache\\Store::getSecret",
            "Core\\Cache\\Store::putSecret",
        ]
    );
    for sent in ["cache-value-", "cache-key-"] {
        assert!(
            !raw.windows(sent.len())
                .any(|window| window == sent.as_bytes()),
            "`{sent}` reached a spool file"
        );
    }
}

/// A page that dumps one value, for the inline block's cases.
const DUMPS_ONE: &str = "<?nvs\necho \"page\";\nCore\\Debug::dump(\"one\");\n";

/// The body of `answer`, after its head.
fn body_of(answer: &str) -> &str {
    answer.split_once("\r\n\r\n").map_or("", |(_, body)| body)
}

/// `rule:errors/debug-dump`: in development with `[debug] store` on, the inline block of an HTML
/// body starts with the request's query count and a link to the request in the viewer. The link
/// names the trace id and span id the response's `traceresponse` gives, on `[debug] listen`, and
/// carries no token.
// covers: directive:debug.inline
#[test]
fn a_stored_inline_block_links_to_its_request_in_the_viewer() {
    let served = Served::serving(
        "inline-link-stored",
        DUMPS_ONE,
        Some(
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\nlisten = \"127.0.0.1:8141\"\n",
        ),
    );
    let answer =
        served.answer_to(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    let traceresponse = answer
        .lines()
        .find_map(|line| line.strip_prefix("traceresponse: "))
        .unwrap_or_else(|| panic!("a development answer names its trace: {answer}"));
    let mut parts = traceresponse.trim().split('-').skip(1);
    let (trace, span) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let link = format!(
        "<div class=\"nvs-record\">This request ran 0 queries. \
         <a href=\"http://127.0.0.1:8141/requests/{trace}/{span}\">Open it in the debug viewer</a></div>"
    );
    let body = body_of(&answer);
    assert!(body.starts_with("page<style nonce="), "{body}");
    let after_style = body.split_once("</style>").map_or("", |(_, rest)| rest);
    assert!(after_style.starts_with(&link), "{body}");
    assert!(
        after_style.contains("nvs-nodes"),
        "the dump follows the link: {body}"
    );
    assert!(!body.contains("token"), "{body}");
}

/// `rule:errors/debug-dump`: with `[debug] store` off the inline block has no line about the
/// viewer, and in production an HTML body has no inline block at all, with `store` on or off.
// covers: directive:debug.inline
#[test]
fn an_inline_block_has_no_viewer_link_unstored_and_production_has_no_block() {
    let request = b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    let unstored = Served::serving(
        "inline-link-unstored",
        DUMPS_ONE,
        Some("[mode]\ndefault = \"development\"\n\n[debug]\nstore = false\n"),
    );
    let answer = unstored.answer_to(request);
    let body = body_of(&answer);
    assert!(
        body.contains("nvs-nodes"),
        "development has the block: {body}"
    );
    assert!(!body.contains("debug viewer"), "{body}");
    assert!(!body.contains("/requests/"), "{body}");
    drop(unstored);

    let production = Served::serving(
        "inline-link-production",
        DUMPS_ONE,
        Some("[mode]\ndefault = \"production\"\n\n[debug]\nstore = true\n"),
    );
    let answer = production.answer_to(request);
    assert_eq!(body_of(&answer), "page", "{answer}");
}

/// A program that sends one mail to three addresses through an endpoint nothing listens on, and
/// pushes one job with arguments and a due time.
const MAIL_AND_QUEUE: &str = "<?nvs
try {
    Core\\Mail::send(\"site\", [\"ada@example.com\", \"bob@example.com\"], \"Welcome\", \"Hello\", {bcc: [\"log@example.com\"]});
} catch (Throwable $e) {
    echo \"not sent;\";
}
var $id = Core\\Queue::push(\"jobs/job.nvs\", {queue: \"low\", arguments: [\"token\" => \"queue-arg-secret\"], runAt: Core\\Time::now()->plus(5m)});
echo \"pushed\";
";

/// `rule:observability/trace-events-carry-a-kind`: a `mail` event records how many addresses the
/// send had and whether it succeeded, and never an address or the subject. A `queue` event
/// records the queue, the job's script and its delay, and never the job's arguments.
#[test]
fn a_served_send_and_push_record_counts_and_names_and_no_data() {
    let served = Served::serving(
        "spool-mail-queue",
        MAIL_AND_QUEUE,
        Some(
            "[mode]\ndefault = \"development\"\n\n[debug]\nstore = true\n\n\
             [mail.site]\nhost = \"127.0.0.1\"\nport = 1\nfrom = \"hello@example.com\"\ntimeout = \"1s\"\n\n\
             [capabilities.mail]\nsend = [\"site\"]\n\n\
             [capabilities.script]\nspawn = [\"jobs/\"]\n\n\
             [db.jobs]\ndriver = \"sqlite\"\npath = \"jobs.db\"\n\n\
             [queue]\nconnection = \"jobs\"\nworkers = 0\n",
        ),
    );
    std::fs::create_dir_all(served.dir.join("jobs")).expect("the jobs folder is created");
    std::fs::write(served.dir.join("jobs").join("job.nvs"), "<?nvs\n").expect("the job is written");
    let migrated = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .args(["queue", "migrate"])
        .current_dir(&served.dir)
        .output()
        .expect("`nvs queue migrate` runs");
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let answer =
        served.answer_to(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(answer.ends_with("not sent;pushed"), "{answer}");

    let (raw, events) = served.spooled_as(2, "mail and queue", |record| match record {
        nvs_runtime::spool::Record::Event(event)
            if matches!(
                event.event,
                nvs_runtime::spool::EventKind::Mail | nvs_runtime::spool::EventKind::Queue
            ) =>
        {
            Some(*event)
        }
        _ => None,
    });
    let mail = events
        .iter()
        .find(|event| event.event == nvs_runtime::spool::EventKind::Mail)
        .expect("a mail event");
    assert_eq!(mail.label, "Core\\Mail::send failed");
    assert_eq!(mail.outcome.recipients, Some(3));
    assert_eq!(mail.outcome.ok, Some(false));
    let queue = events
        .iter()
        .find(|event| event.event == nvs_runtime::spool::EventKind::Queue)
        .expect("a queue event");
    assert_eq!(queue.label, "Core\\Queue::push");
    assert_eq!(queue.outcome.queue.as_deref(), Some("low"));
    assert!(
        queue
            .outcome
            .job
            .as_deref()
            .is_some_and(|job| job.ends_with("job.nvs")),
        "{queue:?}"
    );
    let delay = queue
        .outcome
        .delay_ms
        .expect("a pushed job with a due time has a delay");
    assert!((240_000..=300_000).contains(&delay), "{delay}");

    let text = String::from_utf8_lossy(&raw);
    for private in ["example.com", "Welcome", "queue-arg-secret"] {
        assert!(
            !text.contains(private),
            "the spool names `{private}`: {text}"
        );
    }
}
