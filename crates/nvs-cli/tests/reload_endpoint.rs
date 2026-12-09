//! The reload endpoint of a running `nvs serve` under a hostile or busy caller
//! (`rule:config/a-reload-command-checks-now-and-waits`).
//!
//! Each case starts the built server on one small program and talks to its endpoint as
//! `nvs reload` does. A server started without `--probe` closes the probe lines as unknown lines.
//! A server started with it answers `hold 1`, which holds the reload check until that connection
//! closes, so a case fills the waiting slots without a clock. Every wait is on a reply or a
//! closed connection, and [`BOUND`] only ends a case that hangs.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::Served;

/// How long one reply has to arrive before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// How many reloads the endpoint lets wait at once.
const WAITING: usize = 8;

/// The program every case serves.
const APP: &str = "<?nvs\necho \"ok\";\n";

/// A running `nvs serve app.nvs` and its private data folder.
struct Server {
    served: Served,
    data: nvs_repo::Scratch,
}

impl Server {
    /// Starts the server, with `--probe` where `probe` is set.
    fn start(case: &str, probe: bool) -> Self {
        let data = nvs_repo::scratch_private_for_socket("r", "run/serve-99999-1700000000000.new");
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("reload-endpoint-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the case's directory is created");
        std::fs::write(dir.join("app.nvs"), APP).expect("the program is written");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command
            .arg("--data")
            .arg(data.path())
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
            .current_dir(&dir);
        if probe {
            command.arg("--probe");
        }
        Self {
            served: Served::spawn(&mut command, dir),
            data,
        }
    }

    /// This server's endpoint in `run/`, once it is open.
    fn endpoint(&self) -> PathBuf {
        let run = self.data.join("run");
        let until = Instant::now() + BOUND;
        loop {
            let found = std::fs::read_dir(&run).ok().and_then(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .find(|path| {
                        path.file_name()
                            .is_some_and(|name| name.to_string_lossy().starts_with("serve-"))
                            && path.extension().is_none_or(|ext| ext != "new")
                    })
            });
            if let Some(found) = found {
                return found;
            }
            assert!(
                Instant::now() < until,
                "no endpoint was opened: {}",
                self.served.said()
            );
            thread::yield_now();
        }
    }

    /// Sends `line` and returns the reply line, or `None` where the server closed the
    /// connection without one.
    fn send(endpoint: &Path, line: &str) -> Option<String> {
        let mut connection = nvs_host::endpoint::connect(endpoint).ok()?;
        connection.write_all(format!("{line}\n").as_bytes()).ok()?;
        let mut reply = String::new();
        BufReader::new(connection).read_line(&mut reply).ok()?;
        reply.ends_with('\n').then_some(reply)
    }

    /// Sends `line` until a reply comes, because a full endpoint closes a connection unanswered.
    fn answered(endpoint: &Path, line: &str) -> serde_json::Value {
        let until = Instant::now() + BOUND;
        loop {
            if let Some(reply) = Self::send(endpoint, line) {
                return serde_json::from_str(&reply)
                    .unwrap_or_else(|error| panic!("{reply:?} is not JSON: {error}"));
            }
            assert!(
                Instant::now() < until,
                "`{line}` got no reply within {BOUND:?}"
            );
            thread::yield_now();
        }
    }

    /// Whether the server answers HTTP with the program's output.
    fn serves(&self) -> bool {
        let Ok(mut stream) = std::net::TcpStream::connect(self.served.addr) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(BOUND));
        let sent =
            stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        let mut body = String::new();
        sent.is_ok() && stream.read_to_string(&mut body).is_ok() && body.ends_with("ok")
    }
}

#[test]
fn a_server_without_the_probe_switch_answers_the_idle_line_as_unknown() {
    let server = Server::start("unknown", false);
    let endpoint = server.endpoint();
    assert_eq!(
        Server::send(&endpoint, "idle 1 30"),
        None,
        "the idle line is closed without a reply"
    );
    assert_eq!(
        Server::send(&endpoint, "hold 1"),
        None,
        "the hold line is closed without a reply"
    );
    assert_eq!(
        Server::send(&endpoint, "no such line 1"),
        None,
        "an unknown line is closed without a reply"
    );
    // The endpoint still answers its other lines.
    let listed = Server::answered(&endpoint, "captures 1");
    assert!(listed.get("armed").is_some(), "{listed}");
}

#[test]
fn the_largest_idle_skip_panics_nothing() {
    let server = Server::start("largest-skip", true);
    let endpoint = server.endpoint();
    // Each line moves the clock by the most a line can say: the skip saturates.
    for _ in 0..3 {
        let moved = Server::answered(&endpoint, &format!("idle 1 {}", u32::MAX));
        assert!(moved.get("cores").is_some(), "{moved}");
    }
    assert!(
        server.serves(),
        "the server still serves: {}",
        server.served.said()
    );
    let said = server.served.said();
    assert!(!said.contains("panicked"), "{said}");
}

#[test]
fn waiting_reloads_leave_a_slot_for_another_line() {
    let server = Server::start("waiting", true);
    let endpoint = server.endpoint();
    // The check thread is held until this connection closes, so every reload below waits.
    let mut held = nvs_host::endpoint::connect(&endpoint).expect("the endpoint is reached");
    held.write_all(b"hold 1\n").expect("the line is sent");
    let mut reply = String::new();
    BufReader::new(&mut held)
        .read_line(&mut reply)
        .expect("the reply is read");
    assert_eq!(reply, "{\"held\":true}\n");

    let (sent, replies) = mpsc::channel();
    let reloads: Vec<_> = (0..2 * WAITING)
        .map(|_| {
            let endpoint = endpoint.clone();
            let sent = sent.clone();
            thread::spawn(move || {
                drop(sent.send(Server::answered(&endpoint, "reload 1")));
            })
        })
        .collect();
    let busy =
        |reply: &serde_json::Value| reply.get("busy") == Some(&serde_json::Value::Bool(true));
    for _ in 0..WAITING {
        let reply = replies.recv_timeout(BOUND).expect("a reload is answered");
        assert!(
            busy(&reply),
            "a reload over the waiting slots is busy: {reply}"
        );
    }
    // Eight reloads wait, and another line is still answered.
    let listed = Server::answered(&endpoint, "captures 1");
    assert!(listed.get("armed").is_some(), "{listed}");

    drop(held);
    for _ in 0..WAITING {
        let reply = replies
            .recv_timeout(BOUND)
            .expect("a waiting reload is answered");
        assert!(
            reply.get("config").is_some(),
            "a waiting reload checks: {reply}"
        );
    }
    for reload in reloads {
        reload.join().expect("no reload thread panicked");
    }
}
