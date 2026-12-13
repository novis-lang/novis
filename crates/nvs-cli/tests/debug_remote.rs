//! `nvs debug key` and `nvs debug fingerprint`, the two halves a team commits for a remote debug
//! connection, and the remote listener that admits only a listed key
//! (`rule:testing/a-server-is-reached-by-listed-keys-only`).
//!
//! Each test runs the built binary with its own developer folder and data folder, and names every
//! environment variable the folder is read from, so no test reads the account it runs under. The
//! listener's tests speak TLS 1.3 to it over real sockets, with the developer's key, another key
//! and none, and pin the certificate the service wrote.

use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};

/// `nvs` with the developer folder under `home` on every platform, and the data folder `data`.
fn nvs(home: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(data)
        .env("APPDATA", home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .arg("--data")
        .arg(data)
        .arg("--no-init")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

/// The file `nvs debug key` writes when [`nvs`] runs with `home`: the program's own developer
/// folder for this platform, read from the environment [`nvs`] sets, so each platform's layout is
/// the program's and never this test's.
fn developer_key_file(home: &Path) -> std::path::PathBuf {
    nvs_config::data::developer_for(std::env::consts::OS, |name| {
        matches!(name, "APPDATA" | "HOME" | "XDG_CONFIG_HOME").then(|| home.as_os_str().to_owned())
    })
    .expect("the environment names a developer folder")
    .join(nvs_config::data::DEVELOPER_KEY)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The 32 bytes after `prefix` in `spelled`, which must be standard base64.
fn decoded(spelled: &str, prefix: &str) -> Vec<u8> {
    let encoded = spelled
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("`{spelled}` starts with `{prefix}`"));
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("standard base64")
}

// covers: directive:debug.remote
#[test]
fn debug_remote_config_key_prints_the_same_public_key_on_every_run() {
    let home = nvs_repo::scratch_private("debug-key-home");
    let data = nvs_repo::scratch_private("debug-key-data");
    let first = nvs(&home, &data, &["debug", "key"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let key = text(&first.stdout).trim().to_owned();
    assert_eq!(decoded(&key, "ed25519:").len(), 32, "{key}");
    assert!(
        text(&first.stderr).contains("[debug.remote] keys"),
        "{}",
        text(&first.stderr)
    );
    let second = nvs(&home, &data, &["debug", "key"]);
    assert!(second.status.success(), "{}", text(&second.stderr));
    assert_eq!(
        text(&second.stdout).trim(),
        key,
        "a second run prints the same key"
    );
    assert!(
        second.stderr.is_empty(),
        "a second run creates nothing: {}",
        text(&second.stderr)
    );
    let file = developer_key_file(&home);
    assert!(file.is_file(), "the key is in the developer's folder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&file)
            .expect("the key file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "only the account reads the key: {mode:o}");
    }
}

// covers: directive:debug.server
#[test]
fn debug_remote_config_fingerprint_prints_the_same_line_on_every_run() {
    let home = nvs_repo::scratch_private("debug-fingerprint-home");
    let data = nvs_repo::scratch_private("debug-fingerprint-data");
    let first = nvs(&home, &data, &["debug", "fingerprint"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let line = text(&first.stdout).trim().to_owned();
    let value = line
        .strip_prefix("fingerprint = \"")
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("`{line}` is a fingerprint line"));
    assert_eq!(decoded(value, "sha256:").len(), 32, "{line}");
    let again = nvs(&home, &data, &["debug", "fingerprint"]);
    assert_eq!(text(&again.stdout).trim(), line, "the certificate is kept");
    let cert = data.join("debug").join("remote.crt");
    let named = nvs(
        &home,
        &data,
        &["debug", "fingerprint", "--cert", &cert.to_string_lossy()],
    );
    assert!(named.status.success(), "{}", text(&named.stderr));
    assert_eq!(
        text(&named.stdout).trim(),
        line,
        "`--cert` reads the same certificate"
    );
}

// covers: directive:debug.remote
#[test]
fn debug_remote_config_stops_a_command_at_a_malformed_key_and_at_listen_app() {
    let home = nvs_repo::scratch_private("debug-remote-home");
    let data = nvs_repo::scratch_private("debug-remote-data");
    let config = data.join("bad.toml");
    std::fs::write(
        &config,
        "[debug.remote]\nlisten = \"0.0.0.0:7443\"\nkeys = [{ name = \"ana\", key = \"ed25519:AAAA\" }]\n",
    )
    .expect("the configuration is written");
    let config = config.to_string_lossy().into_owned();
    let bad = nvs(&home, &data, &["--config", &config, "debug", "fingerprint"]);
    assert!(!bad.status.success(), "a malformed key stops the command");
    let err = text(&bad.stderr);
    assert!(
        err.contains("the key `ana`") && err.contains("bad.toml"),
        "{err}"
    );

    let app = data.join("app.toml");
    std::fs::write(
        &app,
        "[debug.remote]\nlisten = \"app\"\nkeys = [{ name = \"ana\", key = \"ed25519:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\" }]\n",
    )
    .expect("the configuration is written");
    let app = app.to_string_lossy().into_owned();
    let out = nvs(&home, &data, &["--config", &app, "debug", "fingerprint"]);
    assert!(!out.status.success(), "`app` is not an address");
    let err = text(&out.stderr);
    assert!(
        err.contains("not an address with a port") && err.contains("nvs-debug/1"),
        "{err}"
    );
}

/// How long a test waits for something the service does.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the service prints once the remote listener is bound.
const LISTENS: &str = "the remote debug service listens on `";

/// A running `nvs debug` whose `[debug.remote]` lists the developer key under `home` as `ana`.
struct Remote {
    child: Child,
    data: nvs_repo::Scratch,
    _home: nvs_repo::Scratch,
    /// The developer's key pair, the one listed.
    listed: rcgen::KeyPair,
    /// Where the remote listener answers.
    addr: SocketAddr,
}

impl Remote {
    fn start() -> Self {
        let home = nvs_repo::scratch_private("remote-listen-home");
        let data = nvs_repo::scratch_private("remote-listen-data");
        let key = nvs(&home, &data, &["debug", "key"]);
        assert!(key.status.success(), "{}", text(&key.stderr));
        let public = text(&key.stdout).trim().to_owned();
        let pem = std::fs::read_to_string(developer_key_file(&home))
            .expect("`nvs debug key` wrote the key pair");
        let listed = rcgen::KeyPair::from_pem(&pem).expect("an Ed25519 key pair");
        // The listener has no default port and refuses port 0, so the test takes a port the OS
        // gives and frees it for the service.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|socket| socket.local_addr())
            .expect("a free port")
            .port();
        let config = data.join("remote.toml");
        std::fs::write(
            &config,
            format!(
                "[debug.remote]\nlisten = \"127.0.0.1:{port}\"\n\
                 keys = [{{ name = \"ana\", key = \"{public}\" }}]\n"
            ),
        )
        .expect("the configuration is written");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .current_dir(&data)
            .env("APPDATA", &*home)
            .env("HOME", &*home)
            .env("XDG_CONFIG_HOME", &*home)
            .arg("--data")
            .arg(&*data)
            .arg("--no-init")
            .arg("--config")
            .arg(&config)
            .args(["debug", "--listen", "127.0.0.1:0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let err = child.stderr.take().expect("standard error is piped");
        let (sent, bound) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix(LISTENS) {
                    let _ = sent.send(rest.split('`').next().unwrap_or("").to_owned());
                }
            }
        });
        let Ok(addr) = bound.recv_timeout(PATIENCE) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`nvs debug` with `[debug.remote]` printed no remote address");
        };
        Self {
            child,
            data,
            _home: home,
            listed,
            addr: addr.parse().expect("the printed address"),
        }
    }

    /// A TLS 1.3 connection that pins the service's certificate and presents `key`'s certificate,
    /// or none. The handshake has run, as far as the client can tell.
    fn connect(
        &self,
        key: Option<&rcgen::KeyPair>,
    ) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
        let pinned = CertificateDer::from_pem_file(self.data.join("debug").join("remote.crt"))
            .expect("the service wrote its certificate");
        let provider = Arc::new(nvs_host::tls::classical_provider());
        let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("the provider has TLS 1.3")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                cert: pinned,
                algorithms: provider.signature_verification_algorithms,
            }));
        let config = match key {
            None => builder.with_no_client_auth(),
            Some(pair) => {
                let cert = rcgen::CertificateParams::new(Vec::<String>::new())
                    .and_then(|params| params.self_signed(pair))
                    .expect("a client certificate");
                let private = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(pair.serialize_der()));
                builder
                    .with_client_auth_cert(vec![cert.der().clone()], private)
                    .expect("the client certificate and its key")
            }
        };
        let name = ServerName::try_from("debug.example.com").expect("a valid name");
        let conn = rustls::ClientConnection::new(Arc::new(config), name).expect("a client");
        let stream = TcpStream::connect(self.addr).expect("the listener accepts");
        stream
            .set_read_timeout(Some(PATIENCE))
            .expect("a timeout is set");
        let mut tls = rustls::StreamOwned::new(conn, stream);
        while tls.conn.is_handshaking() {
            if tls.conn.complete_io(&mut tls.sock).is_err() {
                break;
            }
        }
        tls
    }

    /// `GET path` with `key`, and every byte that came back, with how the read ended.
    fn get(&self, key: Option<&rcgen::KeyPair>, path: &str) -> (String, std::io::Result<usize>) {
        let mut tls = self.connect(key);
        let _ = tls.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: debug.example.com\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        );
        let mut bytes = Vec::new();
        let ended = tls.read_to_end(&mut bytes);
        (text(&bytes), ended)
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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

/// The alert a refused connection's read ended with, when the peer's reset did not come first.
fn alert(ended: &std::io::Result<usize>) -> Option<rustls::AlertDescription> {
    let err = ended.as_ref().err()?;
    match err.get_ref()?.downcast_ref::<rustls::Error>()? {
        rustls::Error::AlertReceived(alert) => Some(*alert),
        _ => None,
    }
}

// covers: directive:debug.remote
#[test]
fn remote_debug_listed_keys_only_a_listed_key_reads_the_api_and_is_logged() {
    let remote = Remote::start();
    let (answer, _) = remote.get(Some(&remote.listed), "/api/requests");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let other = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).expect("another key");
    let other_public: [u8; 32] = other
        .public_key_raw()
        .try_into()
        .expect("an Ed25519 public key");
    let (refused, _) = remote.get(Some(&other), "/api/requests");
    assert!(refused.is_empty(), "{refused}");

    // The connect, end and refusal lines are in the index once a batch after them is pushed on
    // the event stream.
    let mut events = BufReader::new(remote.connect(Some(&remote.listed)));
    events
        .get_mut()
        .write_all(b"GET /api/events HTTP/1.1\r\nHost: debug.example.com\r\n\r\n")
        .expect("the request is sent");
    let mut line = String::new();
    let mut logged = false;
    while !logged {
        line.clear();
        assert!(
            events.read_line(&mut line).expect("the stream is open") > 0,
            "the stream ended"
        );
        let Some(batch) = line.trim_end().strip_prefix("data: ") else {
            continue;
        };
        if batch.parse::<i64>().expect("the event is a number") < 1 {
            continue;
        }
        let (rows, _) = remote.get(Some(&remote.listed), "/api/stream?kind=log&server=remote");
        assert!(rows.starts_with("HTTP/1.1 200"), "{rows}");
        logged = rows.contains("`ana` connected to the remote debug service")
            && rows.contains("`ana` disconnected from the remote debug service")
            && rows.contains(&nvs_config::debug_remote::spell_key(&other_public));
    }

    let (settings, _) = remote.get(Some(&remote.listed), "/api/settings");
    assert!(
        settings.starts_with("HTTP/1.1 404"),
        "the viewer's own settings file is not reached: {settings}"
    );
    let (page, _) = remote.get(Some(&remote.listed), "/");
    assert!(
        page.starts_with("HTTP/1.1 404"),
        "only `/api/` answers: {page}"
    );
}

// covers: directive:debug.remote
#[test]
fn remote_debug_listed_keys_only_another_key_and_no_key_end_in_the_handshake() {
    let remote = Remote::start();
    let other = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).expect("another key");
    let (answer, ended) = remote.get(Some(&other), "/api/requests");
    assert!(answer.is_empty(), "no HTTP byte comes back: {answer}");
    assert!(
        alert(&ended).is_none_or(|alert| alert == rustls::AlertDescription::HandshakeFailure),
        "{ended:?}"
    );
    let (answer, ended) = remote.get(None, "/api/requests");
    assert!(answer.is_empty(), "no HTTP byte comes back: {answer}");
    assert!(
        alert(&ended).is_none_or(|alert| alert == rustls::AlertDescription::CertificateRequired),
        "{ended:?}"
    );
    let mut plain = TcpStream::connect(remote.addr).expect("the listener accepts");
    plain
        .set_read_timeout(Some(PATIENCE))
        .expect("a timeout is set");
    plain
        .write_all(b"GET /api/requests HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .expect("the request is sent");
    let mut bytes = Vec::new();
    let _ = plain.read_to_end(&mut bytes);
    assert!(
        !text(&bytes).contains("HTTP/") && !text(&bytes).to_lowercase().contains("novis"),
        "plain HTTP gets no answer: {}",
        text(&bytes)
    );
}

// covers: directive:debug.server
#[test]
fn remote_debug_listed_keys_only_serve_writes_the_fingerprint_to_its_log_file() {
    let home = nvs_repo::scratch_private("serve-fingerprint-home");
    let data = nvs_repo::scratch_private("serve-fingerprint-data");
    let project = nvs_repo::scratch_private("serve-fingerprint-project");
    let key = nvs(&home, &data, &["debug", "key"]);
    assert!(key.status.success(), "{}", text(&key.stderr));
    let public = text(&key.stdout).trim().to_owned();
    let printed = nvs(&home, &data, &["debug", "fingerprint"]);
    assert!(printed.status.success(), "{}", text(&printed.stderr));
    let line = text(&printed.stdout).trim().to_owned();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("a free port")
        .port();
    std::fs::write(project.join("app.nvs"), "<?nvs\necho \"ran\";\n").expect("the program");
    std::fs::write(
        project.join("nvs.toml"),
        format!(
            "[debug.remote]\nlisten = \"127.0.0.1:{port}\"\n\
             keys = [{{ name = \"ana\", key = \"{public}\" }}]\n\n\
             [log]\ntarget = \"file:server.log\"\nformat = \"json\"\n"
        ),
    )
    .expect("the configuration is written");
    let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .current_dir(&project)
        .env("APPDATA", &*home)
        .env("HOME", &*home)
        .env("XDG_CONFIG_HOME", &*home)
        .arg("--data")
        .arg(&*data)
        .arg("--no-init")
        .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the `nvs` binary this test was built beside starts");
    let out = child.stdout.take().expect("standard output is piped");
    let (sent, listening) = crossbeam_channel::unbounded();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if line.starts_with("listening on http://") {
                let _ = sent.send(());
            }
        }
    });
    // The record is written before any socket is bound, so it is in the file once the server
    // listens.
    let started = listening.recv_timeout(PATIENCE);
    let _ = child.kill();
    let _ = child.wait();
    assert!(started.is_ok(), "`nvs serve` did not start listening");
    let log = std::fs::read_to_string(project.join("server.log")).unwrap_or_default();
    let record: serde_json::Value = log
        .lines()
        .filter_map(|row| serde_json::from_str(row).ok())
        .find(|row: &serde_json::Value| row["fields"].get("fingerprint").is_some())
        .unwrap_or_else(|| panic!("the log file has a record with a fingerprint: {log}"));
    let value = record["fields"]["fingerprint"]
        .as_str()
        .expect("the field is a string");
    assert_eq!(
        line,
        format!("fingerprint = \"{value}\""),
        "the log names the certificate `nvs debug fingerprint` names: {record}"
    );
    assert!(
        record["msg"]
            .as_str()
            .is_some_and(|message| message.ends_with(&line)),
        "the message ends with the line to copy: {record}"
    );
}
