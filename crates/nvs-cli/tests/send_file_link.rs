//! `rule:security/writes-open-beneath-a-handle` for `Core\Response::sendFile`: the call checks the
//! path and the bytes are read after the handler returns, so a folder that a link replaces between
//! the two sends nothing from outside the grant.
//!
//! The handler names the file, says so with a file of its own, and waits. The test replaces the
//! folder with a link to one the program was never granted, and lets the handler return.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long one step may take before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// What the file outside the grant contains.
const OUTSIDE: &str = "outside the grant";

/// What the file the program named contains.
const INSIDE: &str = "inside the grant";

/// Names the file, writes `named`, and returns once `go` is there.
const PROGRAM: &str = r#"<?nvs
Core\Response::sendFile("pages/page.html");
Core\IO::write("signals/named", "");
while (!Core\IO::exists("signals/go")) {
    Core\Time::sleep(10ms);
}
"#;

/// The case's folder: `app/` has the program, and `outside/` is beside it.
fn folder(case: &str) -> nvs_repo::Scratch {
    let dir = nvs_repo::scratch_private(&format!("send-file-link-{case}"));
    for inner in ["app/pages", "app/signals", "outside"] {
        std::fs::create_dir_all(dir.join(inner)).expect("the case's folder is created");
    }
    for (name, text) in [
        ("app/app.nvs", PROGRAM),
        ("app/get.nvsr", "--METHOD--\nGET\n--PATH--\n/\n"),
        (
            "app/nvs.toml",
            "[capabilities.fs]\nread = [\".\"]\nwrite = [\"signals\"]\n",
        ),
        ("app/pages/page.html", INSIDE),
        ("outside/page.html", OUTSIDE),
    ] {
        std::fs::write(dir.join(name), text).expect("the case's file is written");
    }
    dir
}

/// `nvs` with `args` in the case's `app/`, killed when dropped.
struct Running(Child);

impl Running {
    fn start(dir: &Path, args: &[&str]) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_nvs"))
                .arg("--data")
                .arg(dir.join("nvsdata"))
                .arg("--no-init")
                .args(args)
                .current_dir(dir.join("app"))
                .env_remove("NOTIFY_SOCKET")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .expect("the `nvs` binary this test was built beside starts"),
        )
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits until the handler has named the file, then lets it return, with `pages/` replaced by a
/// link to `outside/` where `swap` is set.
fn let_go(dir: &Path, swap: bool) {
    let app = dir.join("app");
    let started = Instant::now();
    while !app.join("signals/named").exists() {
        assert!(started.elapsed() < BOUND, "the handler never named a file");
        std::thread::sleep(Duration::from_millis(5));
    }
    if swap {
        std::fs::rename(app.join("pages"), app.join("before")).expect("the folder is moved away");
        nvs_repo::link_dir(&dir.join("outside"), &app.join("pages"));
    }
    std::fs::write(app.join("signals/go"), "").expect("the signal is written");
}

/// What a client of `nvs serve` gets.
fn served(case: &str, swap: bool) -> String {
    let dir = folder(case);
    let mut server = Running::start(&dir, &["serve", "app.nvs", "--listen", "127.0.0.1:0"]);
    let mut lines = BufReader::new(server.0.stdout.take().expect("standard output is piped"));
    let addr = loop {
        let mut line = String::new();
        let read = lines.read_line(&mut line).expect("the server's output");
        assert!(read > 0, "`nvs serve` ended before it listened");
        if let Some(rest) = line.strip_prefix("listening on http://") {
            break rest
                .split_whitespace()
                .next()
                .expect("an address")
                .to_owned();
        }
    };
    let mut client = TcpStream::connect(&addr).expect("the server accepts");
    client
        .set_read_timeout(Some(BOUND))
        .expect("the socket takes a timeout");
    client
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("the request is sent");
    let_go(&dir, swap);
    let mut answer = String::new();
    client
        .read_to_string(&mut answer)
        .expect("the answer arrives");
    answer
}

/// What `nvs run --request` prints.
fn printed(case: &str, swap: bool) -> String {
    let dir = folder(case);
    let mut run = Running::start(&dir, &["run", "--request", "get.nvsr", "app.nvs"]);
    let_go(&dir, swap);
    let mut answer = String::new();
    run.0
        .stdout
        .take()
        .expect("standard output is piped")
        .read_to_string(&mut answer)
        .expect("the output arrives");
    answer
}

#[test]
fn a_server_sends_no_file_through_a_link_planted_after_the_call() {
    let answer = served("served", true);
    assert!(!answer.contains(OUTSIDE), "{answer}");
    assert!(answer.starts_with("HTTP/1.1 500"), "{answer}");
}

#[test]
fn a_run_with_a_request_sends_no_file_through_a_link_planted_after_the_call() {
    let answer = printed("printed", true);
    assert!(!answer.contains(OUTSIDE), "{answer}");
}

/// The same two with no link, so the refusals above are about the link alone.
#[test]
fn both_send_the_file_the_program_named() {
    let answer = served("served-plain", false);
    assert!(answer.contains(INSIDE), "{answer}");
    let answer = printed("printed-plain", false);
    assert!(answer.contains(INSIDE), "{answer}");
}
