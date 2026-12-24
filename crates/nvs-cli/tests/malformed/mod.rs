//! The malformed and unfinished requests a client can send `nvs serve`, one of each kind, for the
//! cases that flood a server with them: `zero_growth.rs` and `serve_isolation.rs`. Each kind is
//! one request on a connection of its own, and [`Kind::send`] returns the status the server
//! answered with, or `None` where it answered nothing or the client left first.
//!
//! The limits a kind passes by one byte are the server's own constants, so a change to a limit
//! moves the request with it (`rule:http-server/a-request-head-has-at-most-100-header-lines`).
//! The chunk-extension and trailer limits are `hyper`'s, which it does not let a server name:
//! 16 KiB each.

#![allow(dead_code)]

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

use nvs_server::serve::{MAX_HEAD_BYTES, MAX_HEADER_LINES, MAX_URI_BYTES};

/// How long a client waits for the server's answer before the case fails.
const ANSWER: Duration = Duration::from_secs(60);

/// `hyper`'s limit on a body's chunk extensions, and on its trailers, in bytes.
const HYPER_LIMIT: usize = 16 * 1024;

/// What the client does once its bytes are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// Reads the answer to its end.
    Reads,
    /// Closes its sending side, then reads what the server answers.
    StopsSending,
    /// Closes the connection without reading.
    Leaves,
}

/// One malformed or unfinished request.
pub(crate) struct Kind {
    /// What the request is, for a failure's message.
    pub(crate) name: &'static str,
    bytes: Vec<u8>,
    then: Then,
    /// Each status the server answers with, read off runs. `None` where it answers nothing, or
    /// the client leaves before the answer.
    pub(crate) answers: &'static [Option<u16>],
}

/// Every kind. `reads_body` is a path whose program reads the request body, which the kinds with
/// a broken body are sent to.
pub(crate) fn kinds(reads_body: &str) -> Vec<Kind> {
    let chunked = |body: &str| {
        format!(
            "POST {reads_body} HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\
             Transfer-Encoding: chunked\r\n\r\n{body}"
        )
        .into_bytes()
    };
    let mut lines = String::from("GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n");
    for line in 0..=MAX_HEADER_LINES - 2 {
        lines.push_str(&format!("X-Line-{line}: a\r\n"));
    }
    lines.push_str("\r\n");
    vec![
        Kind {
            name: "a head one byte over its byte limit",
            bytes: a_head_of(MAX_HEAD_BYTES + 1),
            then: Then::Reads,
            answers: &[Some(431)],
        },
        Kind {
            name: "a head of one header line over the limit",
            bytes: lines.into_bytes(),
            then: Then::Reads,
            answers: &[Some(431)],
        },
        Kind {
            name: "a request line over the URI limit",
            bytes: format!(
                "GET /{} HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n",
                "u".repeat(MAX_URI_BYTES)
            )
            .into_bytes(),
            then: Then::Reads,
            answers: &[Some(414)],
        },
        Kind {
            name: "a chunk size that is not hex",
            bytes: chunked("zz\r\nhello\r\n0\r\n\r\n"),
            then: Then::Reads,
            answers: &[Some(400)],
        },
        Kind {
            name: "a chunk extension past its limit",
            bytes: chunked(&format!(
                "1;e={}\r\nx\r\n0\r\n\r\n",
                "e".repeat(HYPER_LIMIT)
            )),
            then: Then::Reads,
            answers: &[Some(400)],
        },
        Kind {
            name: "trailers past their limit",
            bytes: chunked(&format!(
                "1\r\nx\r\n0\r\nX-Trailer: {}\r\n\r\n",
                "t".repeat(HYPER_LIMIT)
            )),
            then: Then::Reads,
            answers: &[Some(400)],
        },
        Kind {
            name: "a head dropped half-way",
            bytes: b"GET / HTTP/1.1\r\nHost: exam".to_vec(),
            then: Then::StopsSending,
            answers: &[None],
        },
        Kind {
            name: "a body dropped half-way",
            bytes: format!(
                "POST {reads_body} HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\
                 Content-Type: application/json\r\nContent-Length: 100\r\n\r\n{{\"price\": 3"
            )
            .into_bytes(),
            then: Then::StopsSending,
            // The body ends before its length, which is the client's fault, so the server answers
            // `400`. Where the connection sees the client's close first, it closes with no answer.
            answers: &[Some(400), None],
        },
        Kind {
            name: "a client that closes before it reads the answer",
            bytes: b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n".to_vec(),
            then: Then::Leaves,
            answers: &[None],
        },
    ]
}

/// A `GET /` head of exactly `length` bytes, padded by one long header line.
fn a_head_of(length: usize) -> Vec<u8> {
    let mut head = b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\nX-Pad: ".to_vec();
    let pad = length
        .checked_sub(head.len() + 4)
        .expect("a head longer than its own request line");
    head.resize(head.len() + pad, b'p');
    head.extend_from_slice(b"\r\n\r\n");
    head
}

impl Kind {
    /// Sends this request on a new connection to `addr`, and returns the status of the answer.
    /// `None` where the answer has no status line, or the client left before it.
    ///
    /// # Panics
    ///
    /// When the server does not accept the connection.
    pub(crate) fn send(&self, addr: SocketAddr) -> Option<u16> {
        self.send_on(
            TcpStream::connect(addr)
                .unwrap_or_else(|error| panic!("{addr} does not answer: {error}")),
        )
    }

    /// Sends this request on the open connection `stream`, and returns what [`Kind::send`] does.
    pub(crate) fn send_on(&self, mut stream: TcpStream) -> Option<u16> {
        stream
            .set_read_timeout(Some(ANSWER))
            .expect("a read timeout is set");
        // The server may answer and close before the last bytes of a refused head arrive, so a
        // failed write is not a failure: the answer is read either way.
        let _ = stream.write_all(&self.bytes);
        match self.then {
            Then::Reads => {}
            Then::StopsSending => {
                let _ = stream.shutdown(Shutdown::Write);
            }
            Then::Leaves => {
                let _ = stream.shutdown(Shutdown::Both);
                return None;
            }
        }
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer)
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3))
            .and_then(|code| code.parse().ok())
    }

    /// Sends this request as [`Kind::send`] does, and returns a message where the status is not
    /// one of [`Kind::answers`], or `also`.
    pub(crate) fn checked(&self, addr: SocketAddr, also: Option<u16>) -> Result<(), String> {
        self.judged(self.send(addr), also)
    }

    /// [`Kind::checked`] on the open connection `stream`.
    pub(crate) fn checked_on(&self, stream: TcpStream) -> Result<(), String> {
        self.judged(self.send_on(stream), None)
    }

    fn judged(&self, status: Option<u16>, also: Option<u16>) -> Result<(), String> {
        if self.answers.contains(&status) || (status.is_some() && status == also) {
            Ok(())
        } else {
            Err(format!(
                "{} answered {status:?}, not one of {:?}",
                self.name, self.answers
            ))
        }
    }
}
