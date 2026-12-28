//! `nvs debug` serves the viewer to its own page and to nothing else
//! (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! Each case starts one service on a data folder of its own and a port the OS picks, then speaks
//! HTTP/1.1 to it by hand, so every header the attack sends is the one written here. The service
//! prints its address on standard error once it listens, and a case waits for that line. On
//! loopback the line has no token, and a case reads it from the file the service's entry names.
//!
//! The attack: a page that rebinds its own name to the service sends a `Host` the service does not
//! answer to; a page on another origin sends a changing request; a service bound off loopback is
//! asked in plain HTTP and without its token; and on loopback, another local account or page asks
//! any path without the token the printed link carries.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};

/// How long a case waits for something the service does.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the service prints before its link.
const LINK: &str = "the debug viewer is at ";

/// A running `nvs debug` on its own data folder.
struct Service {
    child: Child,
    data: nvs_repo::Scratch,
    /// The folder the user's folders are under ([`home_env`]).
    home: std::path::PathBuf,
    /// The link with the token, as `nvs debug link` prints it.
    link: String,
    /// The address it listens on.
    addr: SocketAddr,
    /// The token the link carries.
    token: String,
}

impl Service {
    /// Starts `nvs debug --listen <listen>` and waits for its link. The user's folders are under
    /// the data folder's `.home`, so no case reaches the folders of the user who runs the tests.
    fn start(listen: &str) -> Self {
        let data = nvs_repo::scratch_private("nvsdata");
        let home = data.join(".home");
        Self::started(data, listen, &home)
    }

    /// Starts `nvs debug --listen <listen>` with the user's folders under `home`, which several
    /// services share, and waits for its link.
    fn start_in(listen: &str, home: &std::path::Path) -> Self {
        Self::started(nvs_repo::scratch_private("nvsdata"), listen, home)
    }

    /// Starts `nvs debug --listen <listen>` on `data` and waits for its link.
    fn started(data: nvs_repo::Scratch, listen: &str, home: &std::path::Path) -> Self {
        let child = spawn(&data, listen, home, true);
        Self::linked(child, data, listen, home)
    }

    /// Waits for the address `child` prints, and reads its token: from the line off loopback,
    /// and on loopback from the file the service's entry names, or the data folder's own file
    /// where no entry is written.
    fn linked(
        mut child: Child,
        data: nvs_repo::Scratch,
        listen: &str,
        home: &std::path::Path,
    ) -> Self {
        let Some(printed) = link_of(&mut child) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`nvs debug --listen {listen}` printed no link");
        };
        // A link at `[debug] url` may have no port. [`Service::start_with`] then reads the bound
        // address from the service's entry.
        let port = printed
            .rsplit_once(':')
            .and_then(|(_, rest)| rest.split('/').next()?.parse::<u16>().ok())
            .unwrap_or_default();
        let token = match printed.split_once("?token=") {
            Some((_, token)) => token.to_owned(),
            None => {
                let canonical = canonical(&data);
                let file = nvs_config::viewer::live(&services_in(home))
                    .into_iter()
                    .find(|entry| entry.data.to_string_lossy() == canonical)
                    .map_or_else(
                        || data.join("debug").join("viewer.token"),
                        |entry| entry.token_file,
                    );
                read(&file)
            }
        };
        let bare = printed
            .split_once("?token=")
            .map_or(printed.as_str(), |(bare, _)| bare);
        Self {
            child,
            link: format!("{bare}?token={token}"),
            data,
            home: home.to_owned(),
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            token,
        }
    }

    /// The `Cookie` header line a loopback service's link sets, with its token.
    fn cookie(&self) -> String {
        format!(
            "Cookie: {}={}\r\n",
            nvs_config::viewer::loopback_cookie(&self.token),
            self.token
        )
    }

    /// `request` over plain HTTP, as written, and the whole response.
    fn plain(&self, request: &str) -> Answer {
        let mut stream = TcpStream::connect(self.addr).expect("the service accepts");
        stream
            .set_read_timeout(Some(PATIENCE))
            .expect("a timeout is set");
        stream
            .write_all(request.as_bytes())
            .expect("the request is sent");
        // The end of the request is the end of what is sent. A TLS listener reads plain text as
        // the head of a long record, and without this it would wait for the rest.
        stream
            .shutdown(std::net::Shutdown::Write)
            .expect("the sending half closes");
        Answer::read(&mut stream)
    }

    /// `request` over TLS, trusting the certificate the service generated, and the whole response.
    fn tls(&self, request: &str) -> Answer {
        let cert = CertificateDer::from_pem_file(self.data.join("debug").join("viewer.crt"))
            .expect("the service wrote its certificate");
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert).expect("the certificate is a root");
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            nvs_host::tls::classical_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("the provider has versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        let name = ServerName::try_from("localhost").expect("a valid name");
        let conn = rustls::ClientConnection::new(Arc::new(config), name).expect("a client");
        let stream = TcpStream::connect(self.addr).expect("the service accepts");
        stream
            .set_read_timeout(Some(PATIENCE))
            .expect("a timeout is set");
        let mut tls = rustls::StreamOwned::new(conn, stream);
        tls.write_all(request.as_bytes())
            .expect("the request is sent");
        Answer::read(&mut tls)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `nvs debug --listen <listen>` on `data`, with the user's folders under `home` ([`home_env`]).
/// Without `developer`, the environment names no developer folder, as for a service account.
fn spawn(data: &std::path::Path, listen: &str, home: &std::path::Path, developer: bool) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command.current_dir(data).envs(home_env(home));
    if !developer {
        for name in ["APPDATA", "XDG_CONFIG_HOME", "HOME"] {
            command.env_remove(name);
        }
    }
    command
        .arg("--data")
        .arg(data)
        .arg("--no-init")
        .args(["debug", "--listen", listen])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the `nvs` binary this test was built beside starts")
}

/// The environment that puts the user's cache folder and the developer's folder under `home` on
/// every platform: `%LOCALAPPDATA%`, `%APPDATA%`, `$XDG_CACHE_HOME`, `$XDG_CONFIG_HOME` and
/// `$HOME`. No case reaches the folders of the user who runs the tests.
fn home_env(home: &std::path::Path) -> [(&'static str, &std::path::Path); 5] {
    [
        ("LOCALAPPDATA", home),
        ("APPDATA", home),
        ("XDG_CACHE_HOME", home),
        ("XDG_CONFIG_HOME", home),
        ("HOME", home),
    ]
}

/// The token file every service started with [`home_env`] of `home` reads.
fn token_file_in(home: &std::path::Path) -> std::path::PathBuf {
    let env = home_env(home);
    nvs_config::data::developer_for(std::env::consts::OS, |name| {
        env.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_os_str().to_owned())
    })
    .expect("the environment names a developer folder")
    .join(nvs_config::data::DEVELOPER_TOKEN)
}

/// The token in `file`.
fn read(file: &std::path::Path) -> String {
    std::fs::read_to_string(file)
        .unwrap_or_else(|err| panic!("`{}` is readable: {err}", file.display()))
        .trim()
        .to_owned()
}

/// The folder the services started with [`home_env`] of `home` write their entries into.
fn services_in(home: &std::path::Path) -> std::path::PathBuf {
    let env = home_env(home);
    nvs_config::data::user_cache_for(std::env::consts::OS, |name| {
        env.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_os_str().to_owned())
    })
    .expect("the environment names a cache folder")
    .join("debug")
    .join("services")
}

/// `nvs debug list --json` with the user's folders under `home`, as one JSON array.
fn list_in(home: &std::path::Path) -> Vec<serde_json::Value> {
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(home)
        .envs(home_env(home))
        .arg("--data")
        .arg(home.join("lister"))
        .arg("--no-init")
        .args(["debug", "list", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside starts");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("`--json` prints one JSON value");
    json.as_array().expect("`--json` prints an array").clone()
}

/// The canonical path of `path`, as `nvs debug list` names a data folder.
fn canonical(path: &std::path::Path) -> String {
    nvs_config::trust::canonical(path)
        .expect("the folder exists")
        .to_string_lossy()
        .into_owned()
}

/// The link `child` prints on standard error, or `None` when it ends first.
fn link_of(child: &mut Child) -> Option<String> {
    let err = child.stderr.take().expect("standard error is piped");
    let (sent, link) = crossbeam_channel::unbounded();
    thread::spawn(move || {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            if let Some(rest) = line.strip_prefix(LINK) {
                let _ = sent.send(rest.to_owned());
            }
        }
    });
    link.recv_timeout(PATIENCE).ok()
}

/// A response: its status, its head as text, and its body.
struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    /// Reads a `Connection: close` response to its end.
    fn read(stream: &mut impl Read) -> Self {
        let mut bytes = Vec::new();
        // A connection the peer resets still has what it sent before.
        let _ = stream.read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3)?.parse().ok())
            .unwrap_or(0);
        Self {
            status,
            head: head.to_ascii_lowercase(),
            body: body.to_owned(),
        }
    }

    fn has(&self, header: &str) -> bool {
        self.head.contains(&header.to_ascii_lowercase())
    }
}

fn get(path: &str, host: &str, extra: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n")
}

fn post(host: &str, extra: &str) -> String {
    format!(
        "POST /api/replay HTTP/1.1\r\nHost: {host}\r\n{extra}Content-Length: 2\r\n\
         Connection: close\r\n\r\n{{}}"
    )
}

#[test]
fn every_view_path_is_the_page_with_the_rules_headers() {
    let service = Service::start("127.0.0.1:0");
    assert!(
        service.link.starts_with("http://127.0.0.1:") && service.link.contains("/?token="),
        "{}",
        service.link
    );
    let host = service.addr.to_string();
    for path in [
        "/",
        "/requests/4bf92f3577b34da6a3ce929d0e0e4736/00f067aa0ba902b7",
    ] {
        let page = service.plain(&get(path, &host, &service.cookie()));
        assert_eq!(page.status, 200, "{path}");
        assert!(page.body.contains("<div id=\"app\"></div>"), "{path}");
        assert!(page.has("content-security-policy: default-src 'none'; script-src 'self'"));
        assert!(page.has("x-content-type-options: nosniff"));
        assert!(page.has("referrer-policy: no-referrer"));
    }
    let script = service.plain(&get(
        "/viewer.js",
        &format!("localhost:{}", service.addr.port()),
        &service.cookie(),
    ));
    assert_eq!(script.status, 200);
    assert!(script.has("content-type: text/javascript"));
}

/// A connection answers one request and closes. So a request that a proxy in front did not see as one
/// gets no answer, and no answer can reach the wrong client.
// covers: tools:cli/the-debug-viewer
#[test]
fn a_connection_answers_one_request() {
    let service = Service::start("127.0.0.1:0");
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {}\r\n{}\r\n",
        service.addr,
        service.cookie()
    );
    let page = service.plain(&request.repeat(2));
    assert_eq!(page.status, 200, "{}", page.head);
    assert!(page.has("connection: close"), "{}", page.head);
    assert!(
        !page.body.contains("HTTP/1.1 "),
        "a second request was answered: {}",
        page.body
    );
}

/// `rule:testing/the-viewer-is-framed-only-by-the-editor-under-a-token-path`: a token that sets
/// the cookie is a sign-in, logged with its time, address and user agent, and never the token.
/// `GET /api/sign-ins` lists it once the service has read its own line.
#[test]
fn production_record_keeps_no_secret_a_viewer_sign_in_is_logged() {
    let service = Service::start("127.0.0.1:0");
    let host = service.addr.to_string();
    let mut stream = TcpStream::connect(service.addr).expect("the service accepts");
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("a timeout is set");
    stream
        .write_all(get("/api/events", &host, &service.cookie()).as_bytes())
        .expect("the request is sent");
    let mut events = BufReader::new(stream);
    let mut next = || {
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                events.read_line(&mut line).expect("the stream is open") > 0,
                "the stream ended"
            );
            if let Some(batch) = line.trim_end().strip_prefix("data: ") {
                return batch.parse::<i64>().expect("the event is a number");
            }
        }
    };
    assert_eq!(next(), 0, "a new index has committed nothing");

    let agent = "User-Agent: SignInProbe/1.0\r\n";
    let signed = service.plain(&get(&format!("/?token={}", service.token), &host, agent));
    assert_eq!(
        signed.status, 303,
        "the token sets the cookie: {}",
        signed.head
    );
    assert!(next() >= 1, "the batch that read the sign-in is pushed");

    let listed = service.plain(&get("/api/sign-ins", &host, &service.cookie()));
    assert_eq!(listed.status, 200, "{}", listed.body);
    let rows: serde_json::Value = serde_json::from_str(&listed.body).expect("a JSON list");
    let rows = rows.as_array().expect("a list");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["address"], "127.0.0.1");
    assert_eq!(rows[0]["user_agent"], "SignInProbe/1.0");
    assert!(rows[0]["at_us"].as_i64().is_some_and(|at| at > 0));
    assert!(
        !listed.body.contains(&service.token),
        "the token is not in the log"
    );
}

#[test]
fn a_rebinding_host_is_refused() {
    let service = Service::start("127.0.0.1:0");
    let port = service.addr.port();
    for host in [
        format!("attacker.example:{port}"),
        format!("127.0.0.1.attacker.example:{port}"),
        format!("127.0.0.1:{}", port.wrapping_add(1)),
        "localhost".to_owned(),
    ] {
        let answer = service.plain(&get("/api/events", &host, ""));
        assert_eq!(answer.status, 421, "{host}");
        assert!(answer.has("content-security-policy"), "{host}");
    }
}

#[test]
fn a_changing_request_needs_the_own_origin_and_a_json_body() {
    let service = Service::start("127.0.0.1:0");
    let host = service.addr.to_string();
    let own = format!("Origin: http://{host}\r\n");
    let json = "Content-Type: application/json\r\n";
    let forged = service.plain(&post(
        &host,
        &format!("Origin: http://attacker.example\r\n{json}"),
    ));
    assert_eq!(forged.status, 403);
    let absent = service.plain(&post(&host, json));
    assert_eq!(absent.status, 403);
    let form = service.plain(&post(
        &host,
        &format!("{own}Content-Type: application/x-www-form-urlencoded\r\n"),
    ));
    assert_eq!(form.status, 415);
    let cookie = service.cookie();
    let allowed = service.plain(&post(&host, &format!("{own}{json}{cookie}")));
    assert_eq!(
        allowed.status, 409,
        "every check passed, and a service started by hand has no replay target"
    );
    assert!(allowed.body.contains("started by hand"), "{}", allowed.body);
    let target = service.plain(&get("/api/replay", &host, &cookie));
    assert_eq!(
        (target.status, target.body.as_str()),
        (200, r#"{"target":null}"#),
        "the dialog learns there is no target before it opens"
    );
    let read = service.plain(&get("/", &host, "Origin: http://attacker.example\r\n"));
    assert_eq!(
        read.status, 403,
        "a read from another origin is refused too"
    );
}

#[test]
fn the_watermark_is_pushed_after_a_batch_is_committed() {
    let service = Service::start("127.0.0.1:0");
    let mut stream = TcpStream::connect(service.addr).expect("the service accepts");
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("a timeout is set");
    let request = get("/api/events", &service.addr.to_string(), &service.cookie());
    stream
        .write_all(request.as_bytes())
        .expect("the request is sent");
    let mut events = BufReader::new(stream);
    let mut next = || {
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                events.read_line(&mut line).expect("the stream is open") > 0,
                "the stream ended"
            );
            if let Some(batch) = line.trim_end().strip_prefix("data: ") {
                return batch.parse::<i64>().expect("the event is a number");
            }
        }
    };
    assert_eq!(next(), 0, "a new index has committed nothing");
    let spool = service.data.join("debug").join("spool");
    let sample = nvs_repo::path("crates/nvs-cli/tests/fixtures/debug/one-of-each.spool");
    // Copied beside the spool and then renamed into it, so the service never sees half a file.
    let staged = service.data.join("debug").join("staged.spool");
    std::fs::copy(sample, &staged).expect("the debug folder is writable");
    std::fs::rename(&staged, spool.join("1-1-0.0.spool")).expect("the spool is writable");
    assert_eq!(next(), 1, "the batch that read the file is pushed");
}

#[test]
fn a_taken_port_stops_the_service_with_the_keys_that_move_it() {
    let first = Service::start("127.0.0.1:0");
    let data = nvs_repo::scratch_private("nvsdata");
    let out = spawn(&data, &first.addr.to_string(), &data.join(".home"), true)
        .wait_with_output()
        .expect("the second service ends");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("`[debug] listen`") && err.contains("`--listen`"),
        "{err}"
    );
}

#[test]
fn off_loopback_it_serves_tls_and_admits_only_the_token() {
    let service = Service::start("0.0.0.0:0");
    let (_, token) = service
        .link
        .split_once("?token=")
        .expect("the link carries the token");
    assert!(
        service.link.starts_with("https://localhost:"),
        "{}",
        service.link
    );
    let host = format!("localhost:{}", service.addr.port());

    let clear = service.plain(&get("/", &host, ""));
    assert_eq!(
        clear.status, 400,
        "plain HTTP gets the 400 that names the https address: {}",
        clear.head
    );
    assert!(!clear.body.contains("<div id=\"app\">"));

    let without = service.tls(&get("/", &host, ""));
    assert_eq!(without.status, 401);
    assert!(!without.body.contains("<div id=\"app\">"));
    let wrong = service.tls(&get("/?token=0123456789abcdef", &host, ""));
    assert_eq!(wrong.status, 401);
    let forged = service.tls(&get(
        "/",
        &host,
        "Cookie: __Host-nvs-debug=0123456789abcdef\r\n",
    ));
    assert_eq!(forged.status, 401);

    let admitted = service.tls(&get(&format!("/requests?token={token}"), &host, ""));
    assert_eq!(admitted.status, 303);
    assert!(admitted.has("location: /requests"));
    assert!(admitted.has(&format!(
        "set-cookie: __Host-nvs-debug={token}; Path=/; Secure; HttpOnly; SameSite=Strict"
    )));
    let page = service.tls(&get(
        "/requests",
        &host,
        &format!("Cookie: __Host-nvs-debug={token}\r\n"),
    ));
    assert_eq!(page.status, 200);
    assert!(page.body.contains("<div id=\"app\"></div>"));
}

#[test]
fn tls_on_the_wrong_port_plain_http_to_the_viewer_gets_its_https_address() {
    let service = Service::start("0.0.0.0:0");
    let host = format!("localhost:{}", service.addr.port());
    let clear = service.plain(&get("/requests", &host, ""));
    assert_eq!(clear.status, 400, "{}", clear.head);
    assert!(
        clear.has("content-type: text/plain; charset=utf-8"),
        "{}",
        clear.head
    );
    assert!(clear.has("connection: close"), "{}", clear.head);
    assert!(
        clear
            .body
            .contains(&format!("https://localhost:{}/", service.addr.port())),
        "{}",
        clear.body
    );
    assert!(!clear.body.contains(&service.token), "{}", clear.body);

    // The TLS port still serves TLS after the plain request.
    let after = service.tls(&get("/", &host, ""));
    assert_eq!(after.status, 401);
}

#[test]
fn on_loopback_every_path_needs_the_token() {
    let service = Service::start("127.0.0.1:0");
    let host = service.addr.to_string();
    let name = nvs_config::viewer::loopback_cookie(&service.token);
    let wrong = format!("Cookie: {name}=0123456789abcdef0123456789abcdef\r\n");
    // Another token's name: a cookie a service with another token set is not this one's.
    let other = format!(
        "Cookie: {}={}\r\n",
        nvs_config::viewer::loopback_cookie("0123456789abcdef0123456789abcdef"),
        service.token
    );
    for path in [
        "/",
        "/requests/4bf92f3577b34da6a3ce929d0e0e4736/00f067aa0ba902b7",
        "/viewer.js",
        "/viewer.css",
        "/api/events",
        "/api/requests",
        "/api/request",
        "/api/profile",
        "/api/coverage",
        "/api/source",
        "/api/stream",
        "/api/quarantine",
        "/api/search",
        "/api/exceptions",
        "/api/settings",
        "/api/replay",
        "/api/to-test",
        "/api/no-such-path",
        "/?token=0123456789abcdef0123456789abcdef",
    ] {
        for extra in ["", wrong.as_str(), other.as_str()] {
            let answer = service.plain(&get(path, &host, extra));
            assert_eq!(answer.status, 401, "{path} {extra}");
            assert!(!answer.body.contains("<div id=\"app\">"), "{path}");
            assert!(answer.has("content-security-policy"), "{path}");
        }
    }
    let own = format!("Origin: http://{host}\r\nContent-Type: application/json\r\n");
    for path in ["/api/replay", "/api/index/discard"] {
        for extra in ["", wrong.as_str()] {
            let request = format!(
                "POST {path} HTTP/1.1\r\nHost: {host}\r\n{own}{extra}Content-Length: 2\r\n\
                 Connection: close\r\n\r\n{{}}"
            );
            assert_eq!(service.plain(&request).status, 401, "POST {path} {extra}");
        }
    }
    let put = format!(
        "PUT /api/settings HTTP/1.1\r\nHost: {host}\r\n{own}Content-Length: 2\r\n\
         Connection: close\r\n\r\n{{}}"
    );
    assert_eq!(service.plain(&put).status, 401, "PUT /api/settings");
}

#[test]
fn an_editor_frames_the_page_under_the_token_path_and_nothing_else() {
    let service = Service::start("127.0.0.1:0");
    let host = service.addr.to_string();
    let token = &service.token;
    let framed = "content-security-policy: default-src 'none'; script-src 'self'; style-src 'self'; \
                  img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; \
                  form-action 'none'; frame-ancestors vscode-webview: vscode-file://vscode-app";
    let unframed = "form-action 'none'; frame-ancestors 'none'";

    // A wrong token, a missing one, and the right one with a character changed or added.
    let mut changed = token.clone().into_bytes();
    changed[0] = if changed[0] == b'0' { b'1' } else { b'0' };
    let changed = String::from_utf8(changed).expect("the token is text");
    for path in [
        "/embed/".to_owned(),
        "/embed/0123456789abcdef0123456789abcdef/".to_owned(),
        format!("/embed/{changed}/"),
        format!("/embed/{changed}/api/requests"),
        format!("/embed/{token}x/api/requests"),
        format!("/embed/{token}x/?token={token}"),
    ] {
        // The cookie of the printed link does not open the prefix either.
        for extra in ["", service.cookie().as_str()] {
            let answer = service.plain(&get(&path, &host, extra));
            assert_eq!(answer.status, 401, "{path} {extra}");
            assert!(!answer.body.contains("<div id=\"app\">"), "{path}");
            assert!(answer.has(unframed), "{path}: {}", answer.head);
            assert!(!answer.has("set-cookie"), "{path}");
        }
    }

    for path in [
        format!("/embed/{token}"),
        format!("/embed/{token}/"),
        format!("/embed/{token}/requests/4bf92f3577b34da6a3ce929d0e0e4736/00f067aa0ba902b7"),
        format!("/embed/{token}/?token={token}"),
    ] {
        let page = service.plain(&get(&path, &host, ""));
        assert_eq!(page.status, 200, "{path}: {}", page.head);
        assert!(
            page.body
                .contains(&format!("src=\"/embed/{token}/viewer.js\""))
                && page
                    .body
                    .contains(&format!("href=\"/embed/{token}/viewer.css\"")),
            "the page names its files under the prefix: {}",
            page.body
        );
        assert!(page.has(framed), "{path}: {}", page.head);
        assert!(
            !page.has("set-cookie"),
            "{path}: no cookie is set under the prefix"
        );
    }
    let script = service.plain(&get(&format!("/embed/{token}/viewer.js"), &host, ""));
    assert_eq!(script.status, 200);
    assert!(script.has("content-type: text/javascript"));
    let own = format!("Origin: http://{host}\r\n");
    let requests = service.plain(&get(&format!("/embed/{token}/api/requests"), &host, &own));
    assert_eq!(requests.status, 200, "{}", requests.body);
    assert!(requests.has("content-type: application/json"));
    assert!(requests.has(framed));
    assert!(!requests.has("set-cookie"));
    let missing = service.plain(&get(&format!("/embed/{token}/api/no-such-path"), &host, ""));
    assert_eq!(missing.status, 404);
    let foreign = service.plain(&get(
        &format!("/embed/{token}/api/requests"),
        &host,
        "Origin: vscode-webview://attacker\r\n",
    ));
    assert_eq!(
        foreign.status, 403,
        "an `Origin` under the prefix is still the page's own"
    );

    // Outside the prefix every response keeps `frame-ancestors 'none'`.
    let page = service.plain(&get("/", &host, &service.cookie()));
    assert_eq!(page.status, 200);
    assert!(page.has(unframed), "{}", page.head);
    assert!(page.body.contains("src=\"/viewer.js\""));
}

/// `nvs debug link` in `data`, with the user's folders under `home` and `args` after it, and its
/// standard output and error.
fn link_command(data: &std::path::Path, home: &std::path::Path, args: &[&str]) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(data)
        .envs(home_env(home))
        .arg("--data")
        .arg(data)
        .arg("--no-init")
        .args(["debug", "link"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside starts");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

// covers: tools:cli/nvs-debug-link
#[test]
fn nvs_debug_link_prints_the_link_a_running_service_admits() {
    let service = Service::start("127.0.0.1:0");
    let addr = service.addr.to_string();
    let (out, err) = link_command(&service.data, &service.home, &["--json", "--listen", &addr]);
    let json: serde_json::Value = serde_json::from_str(out.trim()).expect("one JSON object");
    assert_eq!(json["url"], service.link.as_str());
    assert_eq!(
        json["embed"],
        format!("http://{addr}/embed/{}/", service.token).as_str()
    );
    assert_eq!(json["running"], true, "{err}");
    assert_eq!(json["recording"], false, "no `nvs.toml` turns recording on");
    assert!(err.contains("`[debug] store` is off"), "{err}");
    assert!(!err.contains("no `nvs debug` is running"), "{err}");
    let (plain, _) = link_command(&service.data, &service.home, &["--listen", &addr]);
    assert_eq!(plain.trim(), service.link);
}

/// The attack under `tests/hostile/tools/cli/nvs-debug-link/`: each line its program prints is the
/// text of a forged `[debug] token_file`. A token that would add to the link, end it or put markup
/// in it is an error, and the command prints no link. The one valid token is the link's whole token.
// covers: tools:cli/nvs-debug-link
#[test]
fn nvs_debug_link_refuses_a_token_file_that_would_change_the_link() {
    let program = nvs_repo::path("tests")
        .join("hostile")
        .join("tools")
        .join("cli")
        .join("nvs-debug-link")
        .join("01-token-files-that-try-to-change-the-link.nvs");
    let data = nvs_repo::scratch_private("nvsdata");
    let ran = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("run")
        .arg(&program)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let printed = String::from_utf8(ran.stdout).expect("the program prints UTF-8");
    let mut cases = 0;
    for line in printed.lines() {
        let (verdict, token) = line.split_once(' ').expect("`<verdict> <token>`");
        let file = data.join(format!("token-{cases}"));
        std::fs::write(&file, token).expect("the forged token file is written");
        let config = data.join(format!("nvs-{cases}.toml"));
        std::fs::write(
            &config,
            format!(
                "[debug]\ntoken_file = '{}'\nlisten = \"127.0.0.1:8137\"\n",
                file.display()
            ),
        )
        .expect("the configuration is written");
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .current_dir(&*data)
            .arg("--data")
            .arg(&*data)
            .arg("--no-init")
            .arg("--config")
            .arg(&config)
            .args(["debug", "link", "--json"])
            .stdin(Stdio::null())
            .output()
            .expect("`nvs` starts");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        match verdict {
            "refused" => {
                assert!(!out.status.success(), "`{token}` was accepted: {stdout}");
                assert!(stdout.trim().is_empty(), "no link is printed: {stdout}");
                assert!(stderr.contains("token must be"), "{stderr}");
            }
            "kept" => {
                assert!(out.status.success(), "{stderr}");
                let json: serde_json::Value =
                    serde_json::from_str(stdout.trim()).expect("one JSON object");
                assert_eq!(
                    json["url"],
                    format!("http://127.0.0.1:8137/?token={token}").as_str()
                );
            }
            other => panic!("unknown verdict `{other}` in `{line}`"),
        }
        cases += 1;
    }
    assert_eq!(cases, 6, "the program printed every step: {printed}");
}

// covers: tools:cli/nvs-debug-link
#[test]
fn nvs_debug_link_with_no_service_creates_the_token_the_service_will_use() {
    let data = nvs_repo::scratch_private("nvsdata");
    let home = data.join(".home");
    let (out, err) = link_command(&data, &home, &["--json", "--listen", "127.0.0.1:8137"]);
    let json: serde_json::Value = serde_json::from_str(out.trim()).expect("one JSON object");
    assert_eq!(json["running"], false);
    assert!(err.contains("no `nvs debug` is running"), "{err}");
    let token = std::fs::read_to_string(token_file_in(&home))
        .expect("the token file is created in the developer's folder");
    assert_eq!(
        json["url"],
        format!("http://127.0.0.1:8137/?token={}", token.trim()).as_str()
    );
    let (again, _) = link_command(&data, &home, &["--listen", "127.0.0.1:8137"]);
    assert_eq!(
        again.trim(),
        json["url"].as_str().expect("a string"),
        "the token is kept"
    );
    let dir: &std::path::Path = &data;
    let zero = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(dir)
        .arg("--data")
        .arg(dir)
        .arg("--no-init")
        .args(["debug", "link", "--listen", "127.0.0.1:0"])
        .output()
        .expect("`nvs` starts");
    assert!(
        !zero.status.success(),
        "port 0 has no link before the service picks one"
    );
}

#[test]
fn the_printed_loopback_link_opens_the_viewer() {
    let service = Service::start("127.0.0.1:0");
    let link = service
        .link
        .strip_prefix(&format!("http://{}", service.addr))
        .expect("the link names the bound address");
    assert_eq!(link, format!("/?token={}", service.token));
    let host = service.addr.to_string();
    let token = &service.token;
    let name = nvs_config::viewer::loopback_cookie(token);

    let admitted = service.plain(&get(link, &host, ""));
    assert_eq!(admitted.status, 303, "{}", admitted.head);
    assert!(admitted.has("location: /\r\n") || admitted.head.ends_with("location: /"));
    assert!(admitted.has(&format!(
        "set-cookie: {name}={token}; Path=/; Max-Age=34560000; HttpOnly; SameSite=Strict"
    )));
    assert!(
        !admitted.has("secure;"),
        "a loopback cookie has no `Secure` attribute"
    );

    let cookie = service.cookie();
    let page = service.plain(&get("/", &host, &cookie));
    assert_eq!(page.status, 200);
    assert!(page.body.contains("<div id=\"app\"></div>"));
    let settings = service.plain(&get("/api/settings", &host, &cookie));
    assert_eq!(settings.status, 200, "{}", settings.body);
    assert!(settings.has("content-type: application/json"));
}

/// `rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`: two services of
/// one user are each listed once, with the link the service printed, and that link opens the
/// viewer. `GET /api/service` answers the data folder behind the token alone.
// covers: tools:cli/nvs-debug-list
#[test]
fn nvs_debug_list_names_every_running_service_of_the_user() {
    let home = nvs_repo::scratch_private("debug-list-home");
    let first = Service::start_in("127.0.0.1:0", &home);
    let second = Service::start_in("127.0.0.1:0", &home);
    let listed = list_in(&home);
    assert_eq!(listed.len(), 2, "{listed:?}");
    for service in [&first, &second] {
        let data = canonical(&service.data);
        let row = listed
            .iter()
            .find(|row| row["data"] == data.as_str())
            .unwrap_or_else(|| panic!("`{data}` is listed: {listed:?}"));
        assert_eq!(row["url"], service.link.as_str());
        assert_eq!(
            row["embed"],
            format!("http://{}/embed/{}/", service.addr, service.token).as_str()
        );
        assert_eq!(row["source"], "entry");
        assert_eq!(row["checked"], true);
        let path = service
            .link
            .strip_prefix(&format!("http://{}", service.addr))
            .expect("the link names the bound address");
        let opened = service.plain(&get(path, &service.addr.to_string(), ""));
        assert_eq!(
            opened.status, 303,
            "the listed link signs in: {}",
            opened.head
        );
    }
    let host = first.addr.to_string();
    let named = first.plain(&get("/api/service", &host, &first.cookie()));
    assert_eq!(named.status, 200, "{}", named.body);
    let named: serde_json::Value = serde_json::from_str(&named.body).expect("a JSON object");
    assert_eq!(named["data"], canonical(&first.data).as_str());
    let refused = first.plain(&get("/api/service", &host, ""));
    assert_eq!(refused.status, 401, "the route needs the token");
}

/// A service that ends cleanly deletes its entry. A killed service leaves it, and the next
/// `nvs debug list` deletes it because no service holds the data folder's lock.
// covers: tools:cli/nvs-debug-list
#[test]
fn a_stopped_or_killed_service_is_not_listed() {
    let home = nvs_repo::scratch_private("debug-list-gone");
    let services = services_in(&home);
    let entries = || {
        std::fs::read_dir(&services)
            .map(|dir| dir.filter_map(Result::ok).count())
            .unwrap_or(0)
    };

    let mut killed = Service::start_in("127.0.0.1:0", &home);
    assert_eq!(entries(), 1, "the service wrote its entry");
    killed.child.kill().expect("the service is killed");
    killed.child.wait().expect("the service ends");
    assert_eq!(entries(), 1, "a killed service leaves its entry");
    assert!(list_in(&home).is_empty(), "a killed service is not listed");
    assert_eq!(
        entries(),
        0,
        "the list deleted the entry of the killed service"
    );

    // `--parent` stops the service once its standard input closes, which is a clean exit.
    let data = nvs_repo::scratch_private("nvsdata");
    let mut stopped = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(&*data)
        .envs(home_env(&home))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .args(["debug", "--parent", "--listen", "127.0.0.1:0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the `nvs` binary this test was built beside starts");
    let parent = stopped.stdin.take().expect("standard input is piped");
    assert!(
        link_of(&mut stopped).is_some(),
        "the service printed its link"
    );
    assert_eq!(list_in(&home).len(), 1, "the running service is listed");
    drop(parent);
    let status = stopped.wait().expect("the service ends");
    assert!(status.success(), "the service ended cleanly");
    assert_eq!(entries(), 0, "a clean exit deletes the entry");
    assert!(list_in(&home).is_empty());
}

/// A second service on the address a running one listens on stops with an error that names the
/// running one's project and data folder.
// covers: tools:cli/nvs-debug-list
#[test]
fn a_service_on_a_taken_port_names_the_service_that_runs() {
    let home = nvs_repo::scratch_private("debug-list-taken");
    let first = Service::start_in("127.0.0.1:0", &home);
    let data = nvs_repo::scratch_private("nvsdata");
    let out = spawn(&data, &first.addr.to_string(), &home, true)
        .wait_with_output()
        .expect("the second service ends");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("uses this address"), "{err}");
    assert!(err.contains(&canonical(&first.data)), "{err}");
    assert!(err.contains("`--listen`"), "{err}");
}

impl Service {
    /// Starts `nvs debug --listen 127.0.0.1:0` on a data folder whose `nvs.toml` is `config`, with
    /// the user's folders under `home`. The link names `[debug] url` when the configuration sets
    /// it, so the bound address is read from the service's entry.
    fn start_with(config: &str, home: &std::path::Path) -> Self {
        let data = nvs_repo::scratch_private("nvsdata");
        std::fs::write(data.join("nvs.toml"), config).expect("the configuration is written");
        let mut service = Self::started(data, "127.0.0.1:0", home);
        let data = canonical(&service.data);
        let entry = nvs_config::viewer::live(&services_in(home))
            .into_iter()
            .find(|entry| entry.data.to_string_lossy() == data)
            .expect("the service wrote its entry");
        service.addr = entry.listen;
        service
    }
}

/// `nvs debug list --json` with the user's folders under `home`, run in `project`, whose
/// `nvs.toml` it reads.
fn list_from(home: &std::path::Path, project: &std::path::Path) -> Vec<serde_json::Value> {
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(project)
        .envs(home_env(home))
        .arg("--data")
        .arg(home.join("lister"))
        .arg("--no-init")
        .args(["debug", "list", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside starts");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("`--json` prints one JSON value");
    json.as_array().expect("`--json` prints an array").clone()
}

/// Publishes `target` on `listener`: every connection is copied to `target` and back, as a
/// container's published port does. It runs until the test ends.
fn forward(listener: std::net::TcpListener, target: SocketAddr) {
    thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let Ok(server) = TcpStream::connect(target) else {
                continue;
            };
            let pipe = |mut from: TcpStream, mut to: TcpStream| {
                thread::spawn(move || {
                    let _ = std::io::copy(&mut from, &mut to);
                    let _ = to.shutdown(std::net::Shutdown::Write);
                });
            };
            if let (Ok(client_copy), Ok(server_copy)) = (client.try_clone(), server.try_clone()) {
                pipe(client_copy, server);
                pipe(server_copy, client);
            }
        }
    });
}

/// `[debug] url` names the address a browser opens: `nvs debug` prints its link with it,
/// `nvs debug link` does too, and `nvs debug list` lists the service at it.
// covers: tools:cli/nvs-debug-list
#[test]
fn the_link_names_debug_url_when_it_is_set() {
    let home = nvs_repo::scratch_private("debug-url-link");
    let service = Service::start_with(
        "[debug]\nurl = \"https://Debug.Example.com:9443/\"\n",
        &home,
    );
    let origin = "https://debug.example.com:9443";
    assert_eq!(service.link, format!("{origin}/?token={}", service.token));
    let addr = service.addr.to_string();
    let (out, _) = link_command(&service.data, &service.home, &["--json", "--listen", &addr]);
    let json: serde_json::Value = serde_json::from_str(out.trim()).expect("one JSON object");
    assert_eq!(json["url"], service.link.as_str());
    assert_eq!(
        json["embed"],
        format!("{origin}/embed/{}/", service.token).as_str()
    );
    let listed = list_in(&home);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["url"], service.link.as_str());
    assert_eq!(listed[0]["source"], "entry");
    assert_eq!(listed[0]["checked"], true);

    let bad = nvs_repo::scratch_private("nvsdata");
    std::fs::write(
        bad.join("nvs.toml"),
        "[debug]\nurl = \"https://debug.example.com/viewer\"\n",
    )
    .expect("the configuration is written");
    let refused = spawn(&bad, "127.0.0.1:0", &home, true)
        .wait_with_output()
        .expect("the service ends");
    assert!(
        !refused.status.success(),
        "a URL with a path stops the start"
    );
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(err.contains("`[debug] url`"), "{err}");
}

/// A proxy in front of a loopback service sends the `Host` of `[debug] url`, or rewrites it to
/// the bound address. Either way the browser sends the URL's `Origin`, and both are admitted.
/// Another origin and another port of the URL's host are refused.
#[test]
fn an_origin_of_debug_url_is_admitted() {
    let home = nvs_repo::scratch_private("debug-url-origin");
    let service = Service::start_with("[debug]\nurl = \"https://debug.example.com\"\n", &home);
    let bound = service.addr.to_string();
    let cookie = service.cookie();
    let json = "Content-Type: application/json\r\n";
    let own = "Origin: https://debug.example.com\r\n";
    for host in [bound.as_str(), "debug.example.com", "DEBUG.example.com:443"] {
        let allowed = service.plain(&post(host, &format!("{own}{json}{cookie}")));
        assert_eq!(
            allowed.status, 409,
            "`Host: {host}` with the URL's origin passes every check: {}",
            allowed.body
        );
    }
    let page = service.plain(&get("/", "debug.example.com", &cookie));
    assert_eq!(page.status, 200, "{}", page.head);
    let other = service.plain(&post(
        &bound,
        &format!("Origin: https://debug.example.com:8443\r\n{json}{cookie}"),
    ));
    assert_eq!(
        other.status, 403,
        "another port of the URL's host is another origin"
    );
    let plain = service.plain(&post(
        &bound,
        &format!("Origin: http://debug.example.com\r\n{json}{cookie}"),
    ));
    assert_eq!(plain.status, 403, "another scheme is another origin");
    let host = service.plain(&get("/", "debug.example.com:8443", &cookie));
    assert_eq!(
        host.status, 421,
        "another port of the URL's host is refused"
    );
}

/// A service in a container writes its entry inside the container, so the host's
/// `nvs debug list` finds it through the project's `[debug] url` and `token_file`. Without a
/// readable token file the URL is listed unchecked, with no token.
// covers: tools:cli/nvs-debug-list
#[test]
fn nvs_debug_list_checks_the_service_debug_url_names() {
    let project = nvs_repo::scratch_private("debug-url-project");
    let token = "abcdefghijklmnop0123";
    let token_file = project.join("debug.token");
    std::fs::write(&token_file, token).expect("the token is written");
    // The service runs with a home of its own, as a container does, so its entry is not in the
    // home the list reads. Its port is published on another port in front of it.
    let container = nvs_repo::scratch_private("debug-url-container");
    let published = std::net::TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let front = published.local_addr().expect("it has an address");
    let config = |token: Option<&std::path::Path>| {
        let mut text = format!("[debug]\nurl = \"http://{front}\"\n");
        if let Some(path) = token {
            text.push_str(&format!("token_file = '{}'\n", path.display()));
        }
        text
    };
    let service = Service::start_with(&config(Some(&token_file)), &container);
    assert_eq!(
        service.token, token,
        "the service reads the named token file"
    );
    forward(published, service.addr);
    std::fs::write(project.join("nvs.toml"), config(Some(&token_file)))
        .expect("the configuration is written");
    let host = nvs_repo::scratch_private("debug-url-host");
    let listed = list_from(&host, &project);
    assert_eq!(listed.len(), 1, "{listed:?}");
    let row = &listed[0];
    assert_eq!(row["source"], "config");
    assert_eq!(row["checked"], true);
    assert_eq!(
        row["url"],
        format!("http://127.0.0.1:{}/?token={token}", front.port()).as_str()
    );
    assert_eq!(row["data"], canonical(&service.data).as_str());

    let unchecked = nvs_repo::scratch_private("debug-url-unchecked");
    std::fs::write(unchecked.join("nvs.toml"), config(None)).expect("the configuration is written");
    let listed = list_from(&host, &unchecked);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["source"], "config");
    assert_eq!(listed[0]["checked"], false);
    assert_eq!(
        listed[0]["url"],
        format!("http://127.0.0.1:{}/", front.port()).as_str()
    );
    assert!(
        listed[0]["embed"].is_null(),
        "an unchecked row has no token"
    );
}

/// The `Set-Cookie` line `service` answers its link with, and the `Cookie` header line that
/// sends it back.
fn sign_in(service: &Service) -> (String, String) {
    let host = service.addr.to_string();
    let path = format!("/?token={}", service.token);
    let admitted = service.plain(&get(&path, &host, ""));
    assert_eq!(admitted.status, 303, "{}", admitted.head);
    let set = admitted
        .head
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .expect("the link sets the cookie")
        .to_owned();
    let pair = set
        .split(';')
        .next()
        .expect("a name and a value")
        .to_owned();
    (set, format!("Cookie: {pair}\r\n"))
}

/// Two services of one person read one token from the developer's folder, so the cookie one of
/// them set opens the other on its own port.
// covers: tools:cli/the-debug-viewer
#[test]
fn one_token_signs_in_every_local_service_of_the_person() {
    let home = nvs_repo::scratch_private("debug-one-token");
    let first = Service::start_in("127.0.0.1:0", &home);
    let second = Service::start_in("127.0.0.1:0", &home);
    assert_ne!(first.addr.port(), second.addr.port());
    assert_eq!(first.token, second.token, "both read one token");
    assert_eq!(first.token, read(&token_file_in(&home)));
    assert!(
        !first.data.join("debug").join("viewer.token").exists(),
        "the data folder has no token of its own"
    );
    let (_, cookie) = sign_in(&first);
    for service in [&first, &second] {
        let page = service.plain(&get("/", &service.addr.to_string(), &cookie));
        assert_eq!(page.status, 200, "one sign-in opens {}", service.addr);
    }
}

/// On loopback the cookie is named by its token, lasts 400 days and is set again on each page,
/// and only on a page.
// covers: tools:cli/the-debug-viewer
#[test]
fn the_loopback_cookie_lasts_and_is_named_by_its_token() {
    let service = Service::start("127.0.0.1:0");
    let host = service.addr.to_string();
    let (set, cookie) = sign_in(&service);
    let name = nvs_config::viewer::loopback_cookie(&service.token);
    assert!(name.starts_with("nvs-debug-") && name.len() == "nvs-debug-".len() + 16);
    assert!(
        set.starts_with(&format!("{name}=")),
        "the cookie is named by its token: {set}"
    );
    assert!(set.contains("max-age=34560000"), "{set}");
    assert!(!set.contains("secure"), "a loopback cookie is not `Secure`");
    let page = service.plain(&get("/requests", &host, &cookie));
    assert_eq!(page.status, 200);
    assert!(
        page.has(&format!("set-cookie: {name}={}; ", service.token)),
        "a page renews the cookie: {}",
        page.head
    );
    for path in ["/viewer.js", "/api/settings"] {
        let answer = service.plain(&get(path, &host, &cookie));
        assert_eq!(answer.status, 200, "{path}");
        assert!(!answer.has("set-cookie"), "{path} renews nothing");
    }
}

/// A service with another token on loopback, such as a server's viewer reached through a tunnel,
/// sets a cookie of its own name, and neither cookie opens the other service.
// covers: tools:cli/the-debug-viewer
#[test]
fn a_service_with_another_token_on_loopback_keeps_its_own_cookie() {
    let mine = Service::start_in("127.0.0.1:0", &nvs_repo::scratch_private("debug-mine"));
    let theirs = Service::start_in("127.0.0.1:0", &nvs_repo::scratch_private("debug-theirs"));
    assert_ne!(mine.token, theirs.token);
    let (set_mine, cookie_mine) = sign_in(&mine);
    let (set_theirs, cookie_theirs) = sign_in(&theirs);
    let name = |set: &str| set.split('=').next().unwrap_or_default().to_owned();
    assert_ne!(
        name(&set_mine),
        name(&set_theirs),
        "each token has its own name"
    );
    let both = format!(
        "Cookie: {}; {}\r\n",
        cookie_mine.trim_start_matches("Cookie: ").trim_end(),
        cookie_theirs.trim_start_matches("Cookie: ").trim_end()
    );
    for (service, other) in [(&mine, &cookie_theirs), (&theirs, &cookie_mine)] {
        let host = service.addr.to_string();
        assert_eq!(service.plain(&get("/", &host, other)).status, 401);
        assert_eq!(service.plain(&get("/", &host, &both)).status, 200);
    }
}

/// On loopback the line `nvs debug` prints has the address and no token, and the next line names
/// `nvs debug open`. A request without the token is told to run it.
// covers: tools:cli/nvs-debug
#[test]
fn the_loopback_ready_line_has_no_token() {
    let data = nvs_repo::scratch_private("nvsdata");
    let home = data.join(".home");
    let mut child = spawn(&data, "127.0.0.1:0", &home, true);
    let err = child.stderr.take().expect("standard error is piped");
    let (sent, lines) = crossbeam_channel::unbounded();
    thread::spawn(move || {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            let _ = sent.send(line);
        }
    });
    let mut said = Vec::new();
    let printed = loop {
        let Ok(line) = lines.recv_timeout(PATIENCE) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("no address was printed: {said:?}");
        };
        if let Some(rest) = line.strip_prefix(LINK) {
            break rest.to_owned();
        }
        said.push(line);
    };
    let next = lines.recv_timeout(PATIENCE).unwrap_or_default();
    let _ = child.kill();
    let _ = child.wait();
    assert!(!printed.contains("token"), "{printed}");
    assert!(
        printed.starts_with("http://127.0.0.1:") && printed.ends_with('/'),
        "{printed}"
    );
    assert!(next.contains("`nvs debug open`"), "{next}");
    let token = read(&token_file_in(&home));
    assert!(!next.contains(&token) && !said.iter().any(|line| line.contains(&token)));

    let service = Service::start("127.0.0.1:0");
    let refused = service.plain(&get("/", &service.addr.to_string(), ""));
    assert_eq!(refused.status, 401);
    assert!(
        refused.body.contains("`nvs debug open`"),
        "{}",
        refused.body
    );
}

/// `nvs debug open --new-token` writes a new token and names each running service to restart.
/// A restarted service admits only the new one, so the old cookie opens nothing.
// covers: tools:cli/nvs-debug-open
#[test]
fn a_new_token_signs_every_browser_out() {
    let home = nvs_repo::scratch_private("debug-new-token");
    let mut service = Service::start_in("127.0.0.1:0", &home);
    let (_, old) = sign_in(&service);
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(&home)
        .envs(home_env(&home))
        .arg("--data")
        .arg(home.join("opener"))
        .arg("--no-init")
        .args(["debug", "open", "--new-token"])
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside starts");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("Restart each running `nvs debug`"), "{err}");
    assert!(
        err.contains(&canonical(&service.data)),
        "the running service is named: {err}"
    );
    let new = read(&token_file_in(&home));
    assert_ne!(new, service.token, "the token is new");

    let data = std::mem::replace(&mut service.data, nvs_repo::scratch_private("nvsdata"));
    drop(service);
    let restarted = Service::started(data, "127.0.0.1:0", &home);
    assert_eq!(restarted.token, new);
    let host = restarted.addr.to_string();
    assert_eq!(
        restarted.plain(&get("/", &host, &old)).status,
        401,
        "the old cookie is out"
    );
    assert_eq!(
        restarted
            .plain(&get("/", &host, &restarted.cookie()))
            .status,
        200
    );
}

/// An account whose environment names no developer folder, such as a service account, keeps the
/// data folder's own token.
// covers: tools:cli/nvs-debug
#[test]
fn an_account_with_no_developer_folder_uses_the_data_folder_token() {
    let data = nvs_repo::scratch_private("nvsdata");
    let home = data.join(".home");
    let child = spawn(&data, "127.0.0.1:0", &home, false);
    let service = Service::linked(child, data, "127.0.0.1:0", &home);
    let own = service.data.join("debug").join("viewer.token");
    assert_eq!(service.token, read(&own), "the data folder's token is used");
    let developer = token_file_in(&home);
    assert!(
        !developer.exists(),
        "`{}` is not written",
        developer.display()
    );
    let (_, cookie) = sign_in(&service);
    let page = service.plain(&get("/", &service.addr.to_string(), &cookie));
    assert_eq!(page.status, 200);
}

/// The lines the attack program at `tests/hostile/tools/cli/<feature>/<file>` prints.
fn attack_lines(feature: &str, file: &str) -> Vec<String> {
    let program = nvs_repo::path("tests")
        .join("hostile")
        .join("tools")
        .join("cli")
        .join(feature)
        .join(file);
    let data = nvs_repo::scratch_private("nvsdata");
    let ran = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .arg("run")
        .arg(&program)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    String::from_utf8(ran.stdout)
        .expect("the program prints UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A project whose `nvs.toml` sets `[debug] url` to `url` and `token_file` to the developer's
/// token file under `home`, which holds `token`. Answers the project folder.
fn planted_project(home: &std::path::Path, url: &str, token: &str) -> nvs_repo::Scratch {
    let token_file = token_file_in(home);
    std::fs::create_dir_all(token_file.parent().expect("the file has a folder"))
        .expect("the developer folder is created");
    std::fs::write(&token_file, token).expect("the token is written");
    let project = nvs_repo::scratch_private("debug-planted-project");
    std::fs::write(
        project.join("nvs.toml"),
        format!(
            "[debug]\nurl = '{url}'\ntoken_file = '{}'\n",
            token_file.display()
        ),
    )
    .expect("the configuration is written");
    project
}

/// The attack under `tests/hostile/tools/cli/nvs-debug-list/`: a cloned project's `[debug] url`
/// names another computer over `http`, an address where nothing answers, or no address at all.
/// No row carries the developer's token: an `http` address off loopback is listed untested, and
/// the rest are left out.
// covers: tools:cli/nvs-debug-list
#[test]
fn nvs_debug_list_sends_no_token_to_an_address_a_project_names() {
    let token = "attack0123456789abcdef";
    let lines = attack_lines(
        "nvs-debug-list",
        "01-a-project-that-tries-to-get-your-token.nvs",
    );
    assert!(lines.len() >= 8, "{lines:?}");
    for line in &lines {
        let (verdict, url) = line.split_once(' ').expect("`<verdict> <url>`");
        let home = nvs_repo::scratch_private("debug-planted-home");
        let project = planted_project(&home, url, token);
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .current_dir(&*project)
            .envs(home_env(&home))
            .arg("--data")
            .arg(home.join("lister"))
            .arg("--no-init")
            .args(["debug", "list", "--json"])
            .stdin(Stdio::null())
            .output()
            .expect("the `nvs` binary this test was built beside starts");
        let printed = String::from_utf8_lossy(&out.stdout);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{url}: {err}");
        assert!(!printed.contains(token), "{url}: {printed}");
        assert!(!err.contains(token), "{url}: {err}");
        let rows: serde_json::Value = serde_json::from_str(&printed).expect("one JSON array");
        let rows = rows.as_array().expect("an array");
        match verdict {
            "untested" => {
                assert_eq!(rows.len(), 1, "{url}: {rows:?}");
                assert_eq!(rows[0]["checked"], false, "{url}");
                assert!(rows[0]["embed"].is_null(), "{url}");
            }
            "absent" => assert!(rows.is_empty(), "{url}: {rows:?}"),
            other => panic!("unknown verdict `{other}`"),
        }
    }
}

/// The attack under `tests/hostile/tools/cli/nvs-debug-open/`: a cloned project's `[debug] url`
/// names an address nobody tested. `nvs debug open` starts no browser, exits `1` and prints no
/// token.
// covers: tools:cli/nvs-debug-open
#[test]
fn nvs_debug_open_opens_no_address_a_project_names() {
    let token = "attack0123456789abcdef";
    let lines = attack_lines(
        "nvs-debug-open",
        "01-a-project-that-tries-to-open-another-site.nvs",
    );
    assert!(lines.len() >= 5, "{lines:?}");
    for url in &lines {
        let home = nvs_repo::scratch_private("debug-planted-home");
        let project = planted_project(&home, url, token);
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .current_dir(&*project)
            .envs(home_env(&home))
            .arg("--data")
            .arg(home.join("opener"))
            .arg("--no-init")
            .args(["debug", "open"])
            .stdin(Stdio::null())
            .output()
            .expect("the `nvs` binary this test was built beside starts");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{url}: {err}");
        assert!(out.stdout.is_empty(), "{url}: no link is printed");
        assert!(!err.contains(token), "{url}: {err}");
        assert!(!err.contains("opened the debug viewer"), "{url}: {err}");
    }
}

/// The attack: another account of the computer reads the arguments of the program that opens the
/// browser, as `ps` shows them. They have no token. The code in them signs in once.
// covers: tools:cli/nvs-debug-open
#[cfg(target_os = "linux")]
#[test]
fn the_arguments_of_the_browser_have_no_token() {
    use std::os::unix::fs::PermissionsExt as _;

    let service = Service::start("127.0.0.1:0");
    let bin = nvs_repo::scratch_private("debug-open-bin");
    let seen = bin.join("arguments");
    let opener = bin.join("xdg-open");
    std::fs::write(
        &opener,
        format!("#!/bin/sh\nprintf '%s' \"$*\" > '{}'\n", seen.display()),
    )
    .expect("the program is written");
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o700))
        .expect("the program may run");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(&*bin)
        .envs(home_env(&service.home))
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .arg("--data")
        .arg(service.home.join("opener"))
        .arg("--no-init")
        .args(["debug", "open"])
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside starts");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    let link = read(&seen);
    assert!(!link.contains(&service.token), "{link}");
    assert!(!err.contains(&service.token), "{err}");

    let host = service.addr.to_string();
    let path = link
        .strip_prefix(&format!("http://{host}"))
        .unwrap_or_else(|| panic!("the link names the service: {link}"));
    // The sending half stays open, as a browser leaves it: the service reads the account of an
    // established connection alone.
    let open = || {
        let mut stream = TcpStream::connect(service.addr).expect("the service accepts");
        stream
            .set_read_timeout(Some(PATIENCE))
            .expect("a timeout is set");
        stream
            .write_all(get(path, &host, "").as_bytes())
            .expect("the request is sent");
        Answer::read(&mut stream)
    };
    let first = open();
    assert_eq!(first.status, 303, "{}", first.head);
    assert!(
        first.has(&format!("={};", service.token)),
        "the cookie has the token: {}",
        first.head
    );
    let again = open();
    assert_eq!(again.status, 401, "a link works once: {}", again.head);
    assert!(!again.has("set-cookie"), "{}", again.head);
}
