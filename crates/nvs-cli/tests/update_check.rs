//! `rule:tooling/update-check-states-the-whole-picture` from outside the process: the `nvs`
//! binary with `NVS_UPDATE_URL` at a listener on loopback.
//!
//! One run reads a newer release and prints its lines, and its request carries only the tool's own
//! headers and no body. The attack under `tests/hostile/tools/cli/nvs-update-check/` runs here too:
//! a release reply with control characters is an error that prints none of them.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread::{self, JoinHandle};

/// `nvs` with `args`, the data folder `data` and the environment `env`, run in `data`.
fn nvs(data: &Path, env: &[(&str, &str)], args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
    command
        .arg("--data")
        .arg(data)
        .args(args)
        .current_dir(data)
        .envs(env.iter().copied())
        .stdin(Stdio::null());
    command
}

/// What `command` printed, once it exited `0`.
fn ran(mut command: Command) -> String {
    let output: Output = command.output().expect("the `nvs` binary runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("text")
}

/// A listener on loopback that answers one request with a `200` JSON reply of `body`, and its
/// URL. The thread gives back the request's head, one line per header.
fn serving(body: &str) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let url = format!(
        "http://{}/latest",
        listener.local_addr().expect("the bound address")
    );
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let served = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("the request connects");
        let mut reader = BufReader::new(stream.try_clone().expect("the stream"));
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("the head");
            if line.trim().is_empty() {
                break;
            }
            head.push(line.trim_end().to_owned());
        }
        stream.write_all(reply.as_bytes()).expect("the reply");
        head
    });
    (url, served)
}

/// What the attack `tests/hostile/tools/cli/<feature>/<name>` prints when `nvs run` runs it.
fn attack(feature: &str, name: &str) -> String {
    let path = nvs_repo::path(&format!("tests/hostile/tools/cli/{feature}/{name}"));
    let data = nvs_repo::scratch_private("update-check-attack");
    ran(nvs(&data, &[], &["run", &path.to_string_lossy()]))
}

/// Whether `text` has a control character other than a line break, the C1 set included.
fn controls(text: &str) -> bool {
    text.chars().any(|c| c != '\n' && c.is_control())
}

// covers: tools:cli/nvs-update-check
#[test]
fn a_newer_release_is_an_update_and_the_request_names_only_the_tool() {
    let data = nvs_repo::scratch_private("update-check");
    let (url, served) = serving(r#"{"tag_name":"v99.0.0","name":"Novis 99.0.0"}"#);
    let out = ran(nvs(
        &data,
        &[("NVS_UPDATE_URL", url.as_str())],
        &["update-check"],
    ));
    let head = served.join().expect("the release thread");
    let local = env!("CARGO_PKG_VERSION");
    assert_eq!(
        out,
        format!(
            "this version: {local}\n\
             reading the latest release from {url}\n\
             latest version: 99.0.0\n\
             an update is available: {local} to 99.0.0\n"
        )
    );
    assert!(head[0].starts_with("GET /latest "), "{head:?}");
    for line in &head[1..] {
        let name = line
            .split_once(':')
            .map_or(line.as_str(), |(name, _)| name)
            .trim()
            .to_ascii_lowercase();
        assert!(
            [
                "accept",
                "accept-encoding",
                "connection",
                "host",
                "user-agent"
            ]
            .contains(&name.as_str()),
            "the request sends `{name}`: {head:?}"
        );
    }
}

/// The attack under `tests/hostile/tools/cli/nvs-update-check/`: each line its program prints is
/// one Releases API reply. `nvs update-check` exits `0` for each, says it could not read the
/// release, and prints no control character.
// covers: tools:cli/nvs-update-check
#[test]
fn a_release_that_writes_to_the_terminal_is_an_error() {
    let replies = attack(
        "nvs-update-check",
        "01-a-release-that-writes-to-the-terminal.nvs",
    );
    let data = nvs_repo::scratch_private("update-check-hostile");
    for body in replies.lines() {
        let (url, served) = serving(body);
        let out = ran(nvs(
            &data,
            &[("NVS_UPDATE_URL", url.as_str())],
            &["update-check"],
        ));
        served.join().expect("the release thread");
        assert!(!controls(&out), "{out:?}");
        assert!(
            out.lines()
                .last()
                .is_some_and(|line| line.starts_with("could not read the latest release: ")),
            "{out}"
        );
    }
    assert_eq!(replies.lines().count(), 4, "{replies}");
}
