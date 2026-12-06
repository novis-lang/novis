//! The hybrid post-quantum key exchange against OpenSSH's `sshd`
//! (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`).
//!
//! The case starts `sshd -i` with a loopback socket as its standard input and output, as
//! `crates/nvs-cli/tests/file_transfer_interop.rs` starts it, and drives a Novis client over the
//! other end of that socket. The server offers `mlkem768x25519-sha256` alone, so it cannot agree
//! on any other exchange, and a fallback fails the case. The case ends when both sides have sent
//! `NEWKEYS`, which takes a matching exchange hash and matching keys on both ends.
//!
//! **Where it runs.** It needs `sshd` 9.9 or later and `ssh-keygen`. Without them the case prints
//! why it did not run and passes, unless `NVS_INTEROP` is set, as CI's Linux x86_64 job sets it:
//! there a missing or older `sshd` fails the case. `bun nv linux-test --test ssh_interop` runs it
//! in WSL.
//! The file is compiled on Unix alone, since `sshd` takes a socket as its standard input.

#![cfg(unix)]

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::Duration;

use nvs_ssh::{Config, Event, HostKeys, Transport};

const HYBRID: &str = "mlkem768x25519-sha256";

/// The first of `name` on `PATH` or in the system folders, as an absolute path.
fn found(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    folders.extend(["/usr/sbin", "/usr/local/sbin", "/sbin"].map(PathBuf::from));
    folders
        .iter()
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
}

/// `sshd` and `ssh-keygen`, when `sshd` is 9.9 or later, or `None` after saying why the case does
/// not run. With `NVS_INTEROP` set, a missing or older one fails the case.
#[allow(
    clippy::print_stderr,
    reason = "a green line for a case that found no sshd has to say so"
)]
fn tools() -> Option<(PathBuf, PathBuf)> {
    let why = match (found("sshd"), found("ssh-keygen")) {
        (Some(sshd), Some(keygen)) => {
            // `sshd -V` prints a line such as `OpenSSH_10.2p1 Ubuntu-2ubuntu3.8, OpenSSL 3.5.5`.
            let out = nvs_repo::spawn(&sshd, &[])
                .arg("-V")
                .output()
                .expect("`sshd -V` did not start");
            let line = String::from_utf8_lossy(&out.stderr).into_owned();
            let numbers: Vec<u32> = line
                .strip_prefix("OpenSSH_")
                .unwrap_or_default()
                .split(|c: char| !c.is_ascii_digit())
                .take(2)
                .filter_map(|part| part.parse().ok())
                .collect();
            if numbers.len() == 2 && numbers[..] >= [9, 9][..] {
                return Some((sshd, keygen));
            }
            format!(
                "{HYBRID} needs OpenSSH 9.9 or later, and this is {}",
                line.trim()
            )
        }
        _ => "the case needs `sshd` and `ssh-keygen` installed".to_owned(),
    };
    assert!(std::env::var_os("NVS_INTEROP").is_none(), "{why}");
    eprintln!("skipped: {why}");
    None
}

/// A folder of the case's own under the target directory, empty.
fn scratch() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ssh-interop");
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the scratch folder is made");
    dir
}

/// A child process that is killed when the case ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[test]
fn openssh_agrees_on_the_hybrid_key_exchange() {
    let Some((sshd, keygen)) = tools() else {
        return;
    };
    let dir = scratch();
    let host_key = dir.join("host_ed25519");
    let made = nvs_repo::spawn(&keygen, &[])
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "", "-f"])
        .arg(&host_key)
        .status()
        .expect("`ssh-keygen` did not start");
    assert!(made.success(), "ssh-keygen could not make the host key");
    let listed = nvs_repo::spawn(&keygen, &[])
        .args(["-l", "-E", "sha256", "-f"])
        .arg(host_key.with_extension("pub"))
        .output()
        .expect("`ssh-keygen -l` did not start");
    let pin = String::from_utf8_lossy(&listed.stdout)
        .split_whitespace()
        .nth(1)
        .expect("`ssh-keygen -l` prints a fingerprint")
        .to_owned();
    let config = dir.join("sshd_config");
    let text = format!(
        "HostKey {}\nPidFile none\nStrictModes no\nUsePAM no\nKexAlgorithms {HYBRID}\n\
         LogLevel DEBUG\n",
        host_key.display()
    );
    fs::write(&config, text).expect("the sshd configuration is written");

    // The listener's own connection is accepted at once, so nothing waits for a server to start.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port is free");
    let port = listener
        .local_addr()
        .expect("the listener has an address")
        .port();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the client connects");
    let (socket, _) = listener.accept().expect("the connection is accepted");
    let input = OwnedFd::from(socket);
    let output = input.try_clone().expect("the socket is duplicated");
    let log = dir.join("sshd.log");
    let _server = Running(
        nvs_repo::spawn(&sshd, &[])
            .args(["-i", "-e", "-f"])
            .arg(&config)
            .stdin(Stdio::from(input))
            .stdout(Stdio::from(output))
            .stderr(fs::File::create(&log).expect("the sshd log is made"))
            .spawn()
            .expect("`sshd` did not start"),
    );
    // A bound on a server that stops answering, so the case fails and does not hang.
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("the read timeout is set");

    let host_keys = HostKeys {
        fingerprints: vec![pin],
        ..HostKeys::default()
    };
    let mut client = Transport::client(Config::default(), host_keys);
    let mut buffer = vec![0; 64 * 1024];
    let sshd_log = || fs::read_to_string(&log).unwrap_or_default();
    while !client.is_ready() {
        let out = client.take_output();
        if !out.is_empty() {
            stream.write_all(&out).expect("the client's bytes are sent");
        }
        let read = stream
            .read(&mut buffer)
            .unwrap_or_else(|error| panic!("reading from sshd failed: {error}\n{}", sshd_log()));
        assert!(read > 0, "sshd closed the connection:\n{}", sshd_log());
        if let Err(error) = client.feed(&buffer[..read]) {
            panic!("the client failed: {error}\n{}", sshd_log());
        }
    }
    let agreed = client.algorithms().expect("the key exchange agreed");
    assert_eq!(agreed.kex, HYBRID);
    // `sshd` may already have sent its `EXT_INFO` under the new keys, which the client read.
    assert_eq!(client.next_event(), Some(Event::Ready));
    drop(fs::remove_dir_all(&dir));
}
