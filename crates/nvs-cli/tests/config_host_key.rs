//! `nvs config host-key`, driven through the built binary against `nvs-ssh`'s test server on
//! loopback: it prints the fingerprint of each host key the server has, and the `host_key` line
//! that pins them, and it signs in to nothing.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;

use base64::Engine as _;
use nvs_ssh::server::{HostKey, ServerConfig};
use nvs_ssh::{Transport, fingerprint};

/// The server's two host keys, the same on every connection: a fixed Ed25519 key and a fixed
/// RSA key from `nvs-ssh`'s fixtures.
fn host_keys() -> Vec<HostKey> {
    let pem = std::fs::read_to_string(nvs_repo::path("crates/nvs-ssh/tests/keys/ed25519.p8.pem"))
        .expect("the Ed25519 fixture");
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let ed25519 = base64::engine::general_purpose::STANDARD
        .decode(body)
        .expect("the fixture is base64");
    let rsa = std::fs::read(nvs_repo::path("crates/nvs-ssh/tests/keys/rsa-host.p8.der"))
        .expect("the RSA fixture");
    vec![
        HostKey::rsa(&ed25519).expect("an Ed25519 key"),
        HostKey::rsa(&rsa).expect("an RSA key"),
    ]
}

/// Runs the server side of one connection until either side ends it.
fn converse(mut socket: TcpStream) {
    let mut server = Transport::server(ServerConfig::new(host_keys()));
    let mut buffer = vec![0_u8; 32 * 1024];
    loop {
        let out = server.take_output();
        if !out.is_empty() && socket.write_all(&out).is_err() {
            return;
        }
        let read = match socket.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        if server.feed(&buffer[..read]).is_err() {
            let _ = socket.write_all(&server.take_output());
            return;
        }
    }
}

#[test]
fn host_key_prints_each_fingerprint_and_the_line_that_pins_them() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let port = listener.local_addr().expect("its address").port();
    // One connection per key type the command reads: Ed25519, ECDSA P-256, ECDSA P-384, RSA.
    let server = std::thread::spawn(move || {
        for _ in 0..4 {
            let (socket, _) = listener.accept().expect("a connection");
            converse(socket);
        }
    });
    let data = nvs_repo::scratch("config-host-key");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data.path())
        .args([
            "config",
            "host-key",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stdout = String::from_utf8(out.stdout).expect("the output is UTF-8");
    let stderr = String::from_utf8(out.stderr).expect("the errors are UTF-8");
    assert_eq!(out.status.code(), Some(0), "{stdout}{stderr}");
    server.join().expect("the server");

    let prints: Vec<String> = host_keys().iter().map(|k| fingerprint(k.blob())).collect();
    assert!(
        stdout.starts_with(&format!("127.0.0.1 port {port} has these host keys:\n")),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("  ssh-ed25519  {}\n", prints[0])),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("  ssh-rsa      {}\n", prints[1])),
        "{stdout}"
    );
    assert!(
        stdout.contains("Compare each fingerprint with the one your provider publishes."),
        "{stdout}"
    );
    assert!(
        stdout.ends_with(&format!(
            "host_key = [\"{}\", \"{}\"]\n",
            prints[0], prints[1]
        )),
        "{stdout}"
    );
}

#[test]
fn host_key_fails_when_nothing_listens() {
    // A port that was just free and is closed again refuses the connection.
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a loopback port")
        .port();
    let data = nvs_repo::scratch("config-host-key-closed");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data.path())
        .args([
            "config",
            "host-key",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8(out.stderr).expect("the errors are UTF-8");
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("cannot connect to 127.0.0.1"), "{stderr}");
    assert!(out.stdout.is_empty());
}
