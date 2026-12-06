//! The hybrid post-quantum group against OpenSSL 3.5
//! (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`).
//!
//! One case runs `openssl s_server -groups X25519MLKEM768` and reaches it with a client over
//! [`nvs_host::tls::provider`], the provider every Novis session is built over. The other runs a
//! server over the same provider in this process and reaches it with `openssl s_client -groups
//! X25519MLKEM768`. Each end of each case names the group it negotiated, and the case checks both.
//! A server limited to the hybrid group cannot agree on any other, so a fallback fails the case.
//!
//! **Where it runs.** It needs `openssl` 3.5 or later. Without it each case prints why it did not
//! run and passes, unless `NVS_INTEROP` is set, as CI's Linux x86_64 job sets it: there a missing
//! or older `openssl` fails the case. `bun nv linux-test --test tls_interop` runs it in WSL. `s_server`
//! listens on a port the OS picks and prints it, so no port is guessed and the case waits for that
//! line, not for a time.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, ClientConnection, NamedGroup, RootCertStore, ServerConfig};

/// The `openssl` program, when it is 3.5 or later, or `None` after saying why the case does not run.
/// With `NVS_INTEROP` set, a missing or older one fails the case.
#[allow(
    clippy::print_stderr,
    reason = "a green line for a case that found no openssl has to say so"
)]
fn openssl() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .map(|folder| folder.join("openssl"))
        .find(|candidate| candidate.is_file());
    let why = match &found {
        None => "no `openssl` on PATH".to_owned(),
        Some(program) => {
            let out = nvs_repo::spawn(program, &[])
                .arg("version")
                .output()
                .expect("`openssl version` did not start");
            let version = String::from_utf8_lossy(&out.stdout).into_owned();
            let numbers: Vec<u32> = version
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .split('.')
                .filter_map(|part| part.parse().ok())
                .collect();
            if numbers
                .get(..2)
                .is_some_and(|major_minor| major_minor >= &[3, 5][..])
            {
                return found;
            }
            format!(
                "X25519MLKEM768 needs OpenSSL 3.5 or later, and this is {}",
                version.trim()
            )
        }
    };
    assert!(std::env::var_os("NVS_INTEROP").is_none(), "{why}");
    eprintln!("skipped: {why}");
    None
}

/// A new self-signed certificate for `localhost`, and its key.
fn issued() -> rcgen::CertifiedKey<rcgen::KeyPair> {
    rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
        .expect("rcgen could not issue a certificate")
}

/// A child process that is killed when the case ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Reads `lines` until one starts with `prefix`, and returns the rest of it.
fn line_after(lines: &mut impl Iterator<Item = std::io::Result<String>>, prefix: &str) -> String {
    let mut seen = String::new();
    for line in lines {
        let line = line.expect("the program's output was not readable");
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim().to_owned();
        }
        seen.push_str(&line);
        seen.push('\n');
    }
    panic!("the program ended without a `{prefix}` line:\n{seen}");
}

/// Writes `contents` to `name` in `dir`.
fn file(dir: &Path, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("the scratch folder refused a file");
    path
}

#[test]
fn openssl_s_server_negotiates_the_hybrid_group() {
    let Some(openssl) = openssl() else { return };
    let dir = nvs_repo::scratch_private("tls-interop-s-server");
    let issued = issued();
    let cert_file = file(&dir, "cert.pem", &issued.cert.pem());
    let key_file = file(&dir, "key.pem", &issued.signing_key.serialize_pem());

    let mut server = Running(
        nvs_repo::spawn(openssl, &[])
            .args([
                "s_server",
                "-accept",
                "127.0.0.1:0",
                "-naccept",
                "1",
                "-tls1_3",
            ])
            // `-rev` answers each line reversed, and it is the mode that reports the
            // connection's key exchange group as `Peer Temp Key:`.
            .args(["-rev", "-groups", "X25519MLKEM768", "-cert"])
            .arg(&cert_file)
            .arg("-key")
            .arg(&key_file)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("`openssl s_server` did not start"),
    );
    let stdout = server
        .0
        .stdout
        .take()
        .expect("the server's output was not piped");
    let address = line_after(&mut BufReader::new(stdout).lines(), "ACCEPT");
    // The connection's report, `Peer Temp Key:` among it, is on standard error.
    let stderr = server
        .0
        .stderr
        .take()
        .expect("the server's errors were not piped");
    let mut report = BufReader::new(stderr).lines();

    let mut roots = RootCertStore::empty();
    roots
        .add(issued.cert.der().clone())
        .expect("the certificate is not a trust anchor");
    let config = ClientConfig::builder_with_provider(nvs_host::tls::provider())
        .with_safe_default_protocol_versions()
        .expect("the provider refused its own versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from("localhost").expect("localhost is a server name");
    let mut client =
        ClientConnection::new(Arc::new(config), name).expect("the client config was rejected");
    let mut sock = TcpStream::connect(&address).expect("the server did not take the connection");
    client
        .complete_io(&mut sock)
        .expect("the handshake with s_server failed");
    let group = client
        .negotiated_key_exchange_group()
        .expect("no key exchange group was negotiated")
        .name();
    assert_eq!(group, NamedGroup::X25519MLKEM768);
    // `s_server -rev` reports the connection when the first line arrives, and answers it reversed.
    let mut tls = rustls::Stream::new(&mut client, &mut sock);
    tls.write_all(b"ping\n")
        .expect("the client could not write");
    let mut answer = [0u8; 4];
    tls.read_exact(&mut answer)
        .expect("s_server did not answer");
    assert_eq!(&answer, b"gnip");
    // With `-naccept 1`, `s_server` ends once this connection closes, so its report ends too.
    client.send_close_notify();
    client
        .complete_io(&mut sock)
        .expect("the close_notify did not reach s_server");
    drop(sock);
    assert_eq!(line_after(&mut report, "Peer Temp Key:"), "X25519MLKEM768");
}

#[test]
fn openssl_s_client_negotiates_the_hybrid_group() {
    let Some(openssl) = openssl() else { return };
    let dir = nvs_repo::scratch_private("tls-interop-s-client");
    let issued = issued();
    let cert_file = file(&dir, "cert.pem", &issued.cert.pem());
    let cert: CertificateDer<'static> = issued.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der()));
    let config = ServerConfig::builder_with_provider(nvs_host::tls::provider())
        .with_safe_default_protocol_versions()
        .expect("the provider refused its own versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .expect("the certificate and the key did not pair");

    let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
    let address = listener
        .local_addr()
        .expect("a bound listener had no address");
    let serving = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().expect("the accept failed");
        let mut conn = rustls::ServerConnection::new(Arc::new(config))
            .expect("the server config was rejected");
        let mut tls = rustls::Stream::new(&mut conn, &mut sock);
        tls.write_all(b"hello\n")
            .expect("the server could not write");
        tls.flush().expect("the server could not flush");
        let mut rest = Vec::new();
        let _ = tls.read_to_end(&mut rest);
        conn.negotiated_key_exchange_group()
            .expect("no key exchange group was negotiated")
            .name()
    });

    // Its standard input is empty, so `s_client` ends once the handshake is done.
    let out = nvs_repo::spawn(openssl, &[])
        .args([
            "s_client",
            "-connect",
            &address.to_string(),
            "-servername",
            "localhost",
        ])
        .args(["-groups", "X25519MLKEM768", "-tls1_3", "-brief", "-CAfile"])
        .arg(&cert_file)
        .stdin(Stdio::null())
        .output()
        .expect("`openssl s_client` did not start");
    let out = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        serving.join().expect("the server thread panicked"),
        NamedGroup::X25519MLKEM768
    );
    assert!(
        out.contains("Negotiated TLS1.3 group: X25519MLKEM768"),
        "s_client did not negotiate the hybrid group:\n{out}"
    );
}
