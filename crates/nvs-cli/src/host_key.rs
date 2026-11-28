//! `nvs config host-key <host>` — reads an SFTP server's host keys and prints the
//! `host_key = [...]` line a `[file_transfer.<name>]` block pins them with
//! (`rule:core-classes/file-transfer`).
//!
//! **There is no trust on first use**, so an `sftp` block with neither `host_key` nor
//! `known_hosts_file` does not boot. This command is how an operator gets the fingerprints to
//! write. It takes the host and not a block name, because the block it is for cannot boot until
//! the line is written.
//!
//! **It signs in to nothing.** Each connection runs [`nvs_ssh::Transport::scan`]: one key exchange
//! that offers one host-key algorithm, checks that the server's signature is made by the key it
//! presents, and disconnects before any key is derived. A server presents one key per key
//! exchange, so the command opens one connection per key type: Ed25519, ECDSA P-256, ECDSA P-384
//! and RSA. A type the server does not have fails its key exchange, and is left out.
//!
//! **The fingerprints are not verified.** Nothing on the network can prove a key is the
//! server's. The output says to compare each fingerprint with the one the provider publishes,
//! and only the operator can do that.
//!
//! **What it spends:** up to four TCP connections, one after another, each bounded by
//! [`TIMEOUT`]. It is a command an operator runs by hand, and nothing on the request path.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::process::ExitCode;
use std::time::Duration;

use nvs_ssh::{Error, Transport, fingerprint};

/// How long one connection may take to connect, and how long each read or write may wait.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The host-key algorithm each scan offers, one per key type. An RSA key signs `rsa-sha2-512`
/// and `rsa-sha2-256` alike, so one scan reads it.
const SCANS: [(&str, &str); 4] = [
    ("ssh-ed25519", "ssh-ed25519"),
    ("ecdsa-sha2-nistp256", "ecdsa-sha2-nistp256"),
    ("ecdsa-sha2-nistp384", "ecdsa-sha2-nistp384"),
    ("rsa-sha2-512", "ssh-rsa"),
];

/// The most bytes one read takes from the socket.
const READ: usize = 32 * 1024;

/// Prints the host keys of the SSH server at `host` and `port`. Exits non-zero when the host
/// cannot be reached or presents no key this client can verify.
pub(crate) fn run(host: &str, port: u16) -> ExitCode {
    let addresses: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(found) => found.collect(),
        Err(err) => {
            eprintln!("error: `{host}` cannot be resolved: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut found: Vec<(&str, String)> = Vec::new();
    for (algorithm, key_type) in SCANS {
        match scan(&addresses, algorithm) {
            Ok(Some(blob)) => found.push((key_type, fingerprint(&blob))),
            Ok(None) => {}
            Err(why) => {
                eprintln!("error: {host} port {port}: {why}");
                return ExitCode::FAILURE;
            }
        }
    }
    if found.is_empty() {
        eprintln!(
            "error: {host} port {port} has no host key of a type Novis supports. Novis supports \
             Ed25519, ECDSA P-256, ECDSA P-384 and RSA keys."
        );
        return ExitCode::FAILURE;
    }
    print!("{}", report(host, port, &found));
    ExitCode::SUCCESS
}

/// What the command prints for the keys it found, as `(key type, fingerprint)`.
fn report(host: &str, port: u16, found: &[(&str, String)]) -> String {
    let width = found.iter().map(|(kind, _)| kind.len()).max().unwrap_or(0);
    let mut out = format!("{host} port {port} has these host keys:\n\n");
    for (kind, print) in found {
        out.push_str(&format!("  {kind:<width$}  {print}\n"));
    }
    let pins: Vec<String> = found
        .iter()
        .map(|(_, print)| format!("\"{print}\""))
        .collect();
    out.push_str(&format!(
        "\nCompare each fingerprint with the one your provider publishes.\n\
         Do not use a key whose fingerprint is different.\n\
         If they match, add this line to the [file_transfer.<name>] block:\n\n\
         host_key = [{}]\n",
        pins.join(", ")
    ));
    out
}

/// The host key the server presents for `algorithm`, `None` when it has no key of that type.
fn scan(addresses: &[SocketAddr], algorithm: &'static str) -> Result<Option<Vec<u8>>, String> {
    let mut socket = connect(addresses)?;
    let mut transport = Transport::scan(algorithm);
    let mut buffer = vec![0_u8; READ];
    loop {
        let out = transport.take_output();
        if !out.is_empty() {
            socket
                .write_all(&out)
                .map_err(|err| format!("the server closed the connection: {err}"))?;
        }
        if let Some(blob) = transport.host_key() {
            return Ok(Some(blob.to_vec()));
        }
        let read = socket
            .read(&mut buffer)
            .map_err(|err| format!("no reply from the server: {err}"))?;
        if read == 0 {
            return Err("the server closed the connection before it sent its host key".into());
        }
        match transport.feed(&buffer[..read]) {
            Ok(()) => {}
            Err(Error::Negotiation(_)) => return Ok(None),
            Err(err) => return Err(err.to_string()),
        }
    }
}

/// A connection to the first of `addresses` that accepts one.
fn connect(addresses: &[SocketAddr]) -> Result<TcpStream, String> {
    let mut last = "the name has no address".to_owned();
    for address in addresses {
        match TcpStream::connect_timeout(address, TIMEOUT) {
            Ok(socket) => {
                socket
                    .set_read_timeout(Some(TIMEOUT))
                    .and_then(|()| socket.set_write_timeout(Some(TIMEOUT)))
                    .map_err(|err| err.to_string())?;
                return Ok(socket);
            }
            Err(err) => last = format!("cannot connect to {address}: {err}"),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::report;

    #[test]
    fn the_report_aligns_each_key_and_lists_every_pin() {
        let found = [
            ("ssh-ed25519", "SHA256:aaa".to_owned()),
            ("ssh-rsa", "SHA256:bbb".to_owned()),
        ];
        let out = report("sftp.example.com", 22, &found);
        assert!(out.starts_with("sftp.example.com port 22 has these host keys:\n\n"));
        assert!(out.contains("  ssh-ed25519  SHA256:aaa\n  ssh-rsa      SHA256:bbb\n"));
        assert!(out.ends_with("host_key = [\"SHA256:aaa\", \"SHA256:bbb\"]\n"));
    }
}
