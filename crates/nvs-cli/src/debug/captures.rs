//! The service's capture routes (`rule:testing/a-capture-is-armed-for-a-window`):
//! `POST /api/captures` arms one, `GET /api/captures` lists them, and `DELETE /api/captures/<id>`
//! ends one early. The list has the server's `ceiling` too, so the viewer offers only what
//! `[debug.remote]` allows: `{"armed":[...],"ended":[...],"ceiling":{"allow":[...],
//! "max_window_seconds":900}}`, or `"ceiling":null` where no server has the block.
//!
//! **The service arms nothing itself.** Each route sends one line to every `nvs serve` of the
//! data folder over the endpoint in its `run/` ([`crate::reload_endpoint`]), as `nvs reload`
//! does, and only the serving account reaches that endpoint. A server keeps its captures in its
//! own memory, so its process id is part of a capture's id here: `<pid>-<id>`.
//!
//! **The key name is the service's, never the body's.** A remote connection arms under the name
//! `[debug.remote] keys` gives its key, and the local viewer under [`LOCAL`]. A body that names a
//! `key` is refused.
//!
//! **Every arm and every end is a `remote` log record with the key's name**
//! ([`super::secure::remote_log`]). A server hands each ended capture out once, on a `captures 1`
//! line, so while any capture is armed one thread ([`Poll`]) sends that line every
//! [`crate::reload::CHECK`] and logs what ended, with no viewer open.
//!
//! **What it spends:** one connection per server for each request to these routes, a reply of at
//! most [`REPLY_MAX`] bytes from each, and while a capture is armed, one thread.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hyper::StatusCode;

use crate::reload_endpoint::{CAPTURE, CAPTURES, DISARM, LINE};

/// A route's status and JSON body.
type Reply = (StatusCode, Vec<u8>);

/// Rows of a list, each a JSON object.
type Rows = Vec<serde_json::Value>;

/// The key name the local viewer arms under. Its token is the account's that runs the service,
/// and no key names a person on it.
pub(crate) const LOCAL: &str = "local";

/// The most bytes read of one server's reply.
const REPLY_MAX: u64 = 1024 * 1024;

/// The capture routes of one data folder: its `run/` and the thread that logs ends.
pub(crate) struct Captures {
    run: PathBuf,
    poll: Arc<Poll>,
}

/// Whether the thread that logs ended captures runs.
struct Poll {
    running: AtomicBool,
}

impl Captures {
    /// The routes over the endpoints in `run`.
    pub(crate) fn new(run: PathBuf) -> Self {
        Self {
            run,
            poll: Arc::new(Poll {
                running: AtomicBool::new(false),
            }),
        }
    }

    /// `POST /api/captures`: arms the capture `body` describes under `key` on every server, and
    /// logs each arm. The reply lists each server's id or the reason it refused.
    pub(crate) fn arm(&self, key: &str, body: &[u8]) -> (StatusCode, Vec<u8>) {
        let mut arm = match serde_json::from_slice::<serde_json::Value>(body) {
            Ok(serde_json::Value::Object(arm)) => arm,
            _ => return error(StatusCode::BAD_REQUEST, "The body must be a JSON object."),
        };
        if arm.contains_key("key") {
            return error(
                StatusCode::BAD_REQUEST,
                "The body must not name a `key`. The service names the key you connected with.",
            );
        }
        arm.insert("key".to_owned(), key.into());
        let mut line = CAPTURE.to_vec();
        line.extend(serde_json::Value::Object(arm).to_string().into_bytes());
        line.push(b'\n');
        if line.len() > LINE {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "The capture is too long.");
        }
        let scope = describe_scope(body);
        let replies = match send(&self.run, &line) {
            Ok(replies) => replies,
            Err(failed) => return failed,
        };
        let mut armed = false;
        let servers: Vec<_> = replies
            .into_iter()
            .map(|(pid, reply)| {
                let id = reply
                    .as_ref()
                    .and_then(|reply| reply.get("id"))
                    .and_then(serde_json::Value::as_u64);
                match (id, reply) {
                    (Some(id), _) => {
                        let id = format!("{pid}-{id}");
                        super::secure::remote_log(
                            &super::secure::Remote::Armed(key, &id, &scope),
                            None,
                        );
                        armed = true;
                        serde_json::json!({ "pid": pid, "id": id })
                    }
                    (None, Some(reply)) => serde_json::json!({
                        "pid": pid,
                        "refused": reply.get("refused"),
                        "limit": reply.get("limit"),
                    }),
                    (None, None) => serde_json::json!({ "pid": pid, "refused": "no reply" }),
                }
            })
            .collect();
        if armed {
            self.watch();
        }
        let status = if armed {
            StatusCode::OK
        } else {
            StatusCode::CONFLICT
        };
        (
            status,
            serde_json::json!({ "servers": servers })
                .to_string()
                .into_bytes(),
        )
    }

    /// `GET /api/captures`: the armed captures of every server, and the ones that ended since the
    /// last list, each end logged once.
    pub(crate) fn list(&self) -> (StatusCode, Vec<u8>) {
        match listed(&self.run) {
            Ok((armed, ended, ceiling)) => (
                StatusCode::OK,
                serde_json::json!({ "armed": armed, "ended": ended, "ceiling": ceiling })
                    .to_string()
                    .into_bytes(),
            ),
            Err(failed) => failed,
        }
    }

    /// `DELETE /api/captures/<id>`: ends the capture `<pid>-<n>` early. The end is logged when a
    /// list takes it, with the key that armed it.
    pub(crate) fn disarm(&self, id: &str) -> (StatusCode, Vec<u8>) {
        let Some((pid, number)) = id
            .split_once('-')
            .and_then(|(pid, n)| Some((pid.parse::<u32>().ok()?, n.parse::<u64>().ok()?)))
        else {
            return error(StatusCode::NOT_FOUND, "There is no capture with this id.");
        };
        let line = format!("{}{number}\n", String::from_utf8_lossy(DISARM));
        let replies = match send(&self.run, line.as_bytes()) {
            Ok(replies) => replies,
            Err(failed) => return failed,
        };
        let ended = replies.into_iter().any(|(at, reply)| {
            at == pid
                && reply
                    .and_then(|reply| reply.get("ended").and_then(serde_json::Value::as_bool))
                    .unwrap_or(false)
        });
        if ended {
            let _ = listed(&self.run);
            (StatusCode::OK, b"{\"ended\":true}".to_vec())
        } else {
            error(StatusCode::NOT_FOUND, "There is no capture with this id.")
        }
    }

    /// Starts the thread that lists every [`crate::reload::CHECK`] until no server has a capture
    /// armed, unless it runs already.
    fn watch(&self) {
        if self.poll.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let poll = Arc::clone(&self.poll);
        let run = self.run.clone();
        let started = std::thread::Builder::new()
            .name("nvs-debug-captures".to_owned())
            .spawn(move || {
                loop {
                    std::thread::park_timeout(crate::reload::CHECK);
                    match listed(&run) {
                        Ok((armed, _, _)) if armed.is_empty() => break,
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
                poll.running.store(false, Ordering::Release);
            });
        if started.is_err() {
            self.poll.running.store(false, Ordering::Release);
        }
    }
}

/// Every server's armed captures and the ones that ended, each id `<pid>-<n>`, and the first
/// ceiling a server names. Each end is logged here, because a server hands it out once. The
/// servers of one data folder read one `nvs.toml`, so their ceilings differ only during a
/// reload.
fn listed(run: &Path) -> Result<(Rows, Rows, serde_json::Value), Reply> {
    let mut armed = Vec::new();
    let mut ended = Vec::new();
    let mut ceiling = serde_json::Value::Null;
    for (pid, reply) in send(run, CAPTURES)? {
        let Some(mut reply) = reply else { continue };
        if ceiling.is_null()
            && let Some(named) = reply.get_mut("ceiling")
        {
            ceiling = named.take();
        }
        for (list, into) in [("armed", &mut armed), ("ended", &mut ended)] {
            let Some(rows) = reply
                .get_mut(list)
                .and_then(serde_json::Value::as_array_mut)
            else {
                continue;
            };
            for mut row in std::mem::take(rows) {
                if let Some(id) = row.get("id").and_then(serde_json::Value::as_u64) {
                    row["id"] = format!("{pid}-{id}").into();
                }
                into.push(row);
            }
        }
    }
    for row in &ended {
        let text = |name: &str| {
            row.get(name)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
        };
        super::secure::remote_log(
            &super::secure::Remote::CaptureEnded(text("key"), text("id"), text("end")),
            None,
        );
    }
    Ok((armed, ended, ceiling))
}

/// Sends `line` to every live server in `run`, then reads each reply: the server's process id
/// and its reply, or `None` where it sent none that reads.
fn send(run: &Path, line: &[u8]) -> Result<Vec<(u32, Option<serde_json::Value>)>, Reply> {
    let reached = nvs_host::endpoint::reach_all(run).map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "No server of this data folder is running.",
        )
    })?;
    let sent: Vec<_> = reached
        .into_iter()
        .filter_map(|(path, connected)| {
            let mut connection = connected.ok()?;
            connection
                .write_all(line)
                .and_then(|()| connection.flush())
                .ok()?;
            Some((nvs_host::endpoint::pid_of(&path), connection))
        })
        .collect();
    if sent.is_empty() {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "No server of this data folder is running.",
        ));
    }
    Ok(sent
        .into_iter()
        .map(|(pid, connection)| {
            let mut reply = String::new();
            let read = BufReader::new(connection.take(REPLY_MAX)).read_line(&mut reply);
            let value = read
                .ok()
                .filter(|_| reply.ends_with('\n'))
                .and_then(|_| serde_json::from_str(&reply).ok());
            (pid.unwrap_or(0), value)
        })
        .collect())
}

/// The scope of an arm's `body`, as its log record names it.
fn describe_scope(body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.get("scope").map(ToString::to_string))
        .unwrap_or_default()
}

/// A JSON error reply.
fn error(status: StatusCode, message: &str) -> (StatusCode, Vec<u8>) {
    (
        status,
        serde_json::json!({ "error": message })
            .to_string()
            .into_bytes(),
    )
}
