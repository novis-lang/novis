//! An editor's side of `nvs lsp`, over the standard input and output of the
//! built binary. `lsp_front.rs` and `lsp_replace.rs` share it.
//!
//! Every message the client reads is kept in order, as its bytes and as JSON,
//! so a test can count what the editor saw. A request from the server is
//! answered with a `null` result, as an editor that accepts it does. A wait
//! reads messages until one matches. It fails after [`BOUND`], which is a
//! bound for a broken server and never a step a test relies on.

#![allow(
    dead_code,
    reason = "each test file uses a different part of the client"
)]

use std::io::{BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError};
use serde_json::{Value, json};

/// How long a wait reads before it fails the test. Only a broken server
/// reaches it.
pub(crate) const BOUND: Duration = Duration::from_secs(120);

/// One message the client read.
#[derive(Debug, Clone)]
pub(crate) struct Received {
    /// The bytes after the header, as the server wrote them.
    pub(crate) bytes: Vec<u8>,
    /// The same bytes as JSON.
    pub(crate) json: Value,
}

/// A running `nvs lsp` and the editor's view of it.
pub(crate) struct Client {
    process: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Received>,
    stderr: Option<Receiver<Vec<u8>>>,
    next: i64,
    /// Every message read so far, in order.
    pub(crate) seen: Vec<Received>,
    /// Whether a request from the server is left unanswered, so a test can
    /// answer it later with [`Client::send`].
    pub(crate) hold: bool,
}

impl Client {
    /// Starts `nvs --data <data> lsp <args>`. With `watch_stderr`, the
    /// process's standard error is a pipe, and [`Client::wait_stderr_end`]
    /// waits until every process that holds it has ended.
    pub(crate) fn start(args: &[&str], data: &Path, watch_stderr: bool) -> Self {
        Self::start_with(args, data, watch_stderr, &[])
    }

    /// [`Client::start`] with the variables of `env` set for the process and
    /// every process it starts.
    pub(crate) fn start_with(
        args: &[&str],
        data: &Path,
        watch_stderr: bool,
        env: &[(&str, &str)],
    ) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data)
            .arg("lsp")
            .args(args)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if watch_stderr {
                Stdio::piped()
            } else {
                Stdio::inherit()
            })
            .spawn()
            .expect("the `nvs` binary this test was built beside runs");
        let stdin = process.stdin.take();
        let stdout = process.stdout.take().expect("stdout is piped");
        let (sender, messages) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let mut input = BufReader::new(stdout);
            while let Some(bytes) = read(&mut input) {
                let json = serde_json::from_slice(&bytes).expect("every message is JSON");
                if sender.send(Received { bytes, json }).is_err() {
                    return;
                }
            }
        });
        let stderr = process.stderr.take().map(|mut stderr| {
            let (ended, waits) = crossbeam_channel::unbounded();
            std::thread::spawn(move || {
                let mut sink = Vec::new();
                let _ = stderr.read_to_end(&mut sink);
                let _ = std::io::stderr().write_all(&sink);
                let _ = ended.send(sink);
            });
            waits
        });
        Self {
            process,
            stdin,
            messages,
            stderr,
            next: 0,
            seen: Vec::new(),
            hold: false,
        }
    }

    /// Writes `bytes` to the server's input as they are, with no framing.
    pub(crate) fn send_raw(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("the client's input is open");
        stdin.write_all(bytes).expect("the server reads");
        stdin.flush().expect("the server reads");
    }

    /// Writes one message.
    pub(crate) fn send(&mut self, value: &Value) {
        let body = serde_json::to_vec(value).expect("a value serializes");
        let stdin = self.stdin.as_mut().expect("the client's input is open");
        write!(stdin, "Content-Length: {}\r\n\r\n", body.len()).expect("the server reads");
        stdin.write_all(&body).expect("the server reads");
        stdin.flush().expect("the server reads");
    }

    /// Sends a notification.
    pub(crate) fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Sends a request, and returns its id.
    pub(crate) fn request(&mut self, method: &str, params: Value) -> i64 {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Sends a request and waits for its answer, which it returns whole.
    pub(crate) fn call(&mut self, method: &str, params: Value) -> Received {
        let id = self.request(method, params);
        self.answer(id)
    }

    /// Waits for the answer to the request `id`.
    pub(crate) fn answer(&mut self, id: i64) -> Received {
        self.wait_for(|message| {
            message.get("method").is_none() && message.get("id") == Some(&json!(id))
        })
    }

    /// Reads messages until one matches `done`, and returns it. Every request
    /// read on the way is answered with a `null` result.
    pub(crate) fn wait_for(&mut self, mut done: impl FnMut(&Value) -> bool) -> Received {
        loop {
            let message = match self.messages.recv_timeout(BOUND) {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => panic!("no awaited message within {BOUND:?}"),
                Err(RecvTimeoutError::Disconnected) => panic!("the server's output ended"),
            };
            self.seen.push(message.clone());
            if let (Some(id), Some(_), false) = (
                message.json.get("id"),
                message.json.get("method"),
                self.hold,
            ) {
                let id = id.clone();
                self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": null }));
            }
            if done(&message.json) {
                return message;
            }
        }
    }

    /// Waits for the `end` of the progress whose token is `token`.
    pub(crate) fn wait_progress_end(&mut self, token: &str) -> Received {
        self.wait_for(|message| {
            message["method"] == "$/progress"
                && message["params"]["token"] == token
                && message["params"]["value"]["kind"] == "end"
        })
    }

    /// Waits for a `window/logMessage` whose text contains `text`.
    pub(crate) fn wait_log(&mut self, text: &str) -> Received {
        self.wait_for(|message| {
            message["method"] == "window/logMessage"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|line| line.contains(text))
        })
    }

    /// Sends `initialize` for the workspace at `root` with `options`, waits for
    /// its answer, and sends `initialized`. The editor declares progress,
    /// watched-file registration and every refresh request.
    pub(crate) fn initialize(&mut self, root: &Path, options: Value) -> Received {
        let root = nvs_lsp::uri_of(root).expect("a scratch path is UTF-8");
        let answer = self.call(
            "initialize",
            json!({
                "processId": null,
                "rootUri": null,
                "workspaceFolders": [{ "uri": root.as_str(), "name": "front" }],
                "initializationOptions": options,
                "capabilities": {
                    "window": { "workDoneProgress": true },
                    "workspace": {
                        "didChangeWatchedFiles": { "dynamicRegistration": true },
                        "semanticTokens": { "refreshSupport": true },
                        "inlayHint": { "refreshSupport": true },
                        "codeLens": { "refreshSupport": true },
                    },
                },
            }),
        );
        self.notify("initialized", json!({}));
        answer
    }

    /// Sends `didOpen` for `uri` with `text`.
    pub(crate) fn open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": "novis", "version": 1, "text": text,
            } }),
        );
    }

    /// The messages read so far whose `method` is `method`.
    pub(crate) fn seen_method(&self, method: &str) -> Vec<&Value> {
        self.seen
            .iter()
            .map(|message| &message.json)
            .filter(|message| message["method"] == method)
            .collect()
    }

    /// Closes the client's end of the server's input.
    pub(crate) fn close_input(&mut self) {
        self.stdin = None;
    }

    /// Kills the process the client started.
    pub(crate) fn kill(&mut self) {
        self.process.kill().expect("the process can be killed");
        let _ = self.process.wait();
    }

    /// Waits for the process the client started to end.
    pub(crate) fn wait_exit(&mut self) -> ExitStatus {
        self.process.wait().expect("the process can be waited for")
    }

    /// Waits until every process that holds the standard error pipe has ended:
    /// the front and the child it started. Returns what they wrote there.
    pub(crate) fn wait_stderr_end(&mut self) -> String {
        let ended = self
            .stderr
            .take()
            .expect("the client was started with `watch_stderr`");
        let written = ended
            .recv_timeout(BOUND)
            .expect("every process holding standard error ended");
        String::from_utf8_lossy(&written).into_owned()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Reads one framed message, or `None` at the end of the stream.
fn read(input: &mut impl std::io::BufRead) -> Option<Vec<u8>> {
    let mut length = None;
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.strip_prefix("Content-Length:") {
            length = value.trim().parse().ok();
        }
    }
    let mut body = vec![0; length?];
    input.read_exact(&mut body).ok()?;
    Some(body)
}
