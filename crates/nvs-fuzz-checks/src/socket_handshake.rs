use std::io::Write as _;
use std::net::Shutdown;
#[cfg(not(unix))]
use std::net::TcpStream as Socket;
#[cfg(unix)]
use std::os::unix::net::UnixStream as Socket;
use std::time::{Duration, Instant};

use nvs_host::NvsConnection;
use nvs_runtime::{PeerError, PeerFrame, PeerSocket as _};
use nvs_server::bounds::Connection;
use nvs_server::{Draining, Framed, Request, accept_key};

/// How long the server waits for its peer. A hang guard: the client always ends
/// its writing and always reads, so no input comes near it.
const PATIENCE: Duration = Duration::from_secs(60);

/// The largest frame the server accepts here. Small, so a search reaches it.
const FRAME: usize = 64;

/// The largest message the server accepts here: two full frames.
const MESSAGE: usize = 2 * FRAME;

/// The shortest frame a client may send: two bytes of header and the four of
/// the mask.
const SHORTEST: usize = 6;

/// The first flag bit: the opening has no `Sec-WebSocket-Version`.
const NO_VERSION: u8 = 1;

/// The second flag bit: the opening has no `Sec-WebSocket-Key`.
const NO_KEY: u8 = 2;

/// The WebSocket opening and the frames after it must not panic on any bytes.
///
/// The input is, in this order:
///
/// 1. One byte for the cut, as a share of the frames' length: `0` cuts before
///    the first byte, `255` after the last.
/// 2. One byte of flags, [`NO_VERSION`] and [`NO_KEY`]. The other bits are not
///    read.
/// 3. The value of `Sec-WebSocket-Version`, up to the first newline.
/// 4. The value of `Sec-WebSocket-Key`, up to the next newline.
/// 5. The bytes the client sends after the opening, which are its frames.
///
/// A header value never contains a newline, so the two ends cost no value. The
/// frames are read whatever the opening gives.
///
/// The opening is accepted when the version is exactly `13` and a key is
/// there, and in no other case. The answer is the 28 bytes of base64 that
/// `nvs_server::accept_key` gives for that key.
///
/// The frames go through [`Framed`], under [`FRAME`] and [`MESSAGE`]. No
/// message is over the limit, and the messages with their shortest headers fit
/// in the bytes sent. `PeerFrame::Text` is a `String`, so its type already says
/// that a text is UTF-8.
///
/// `hyper` may read any part of the frames with the opening, so the cut must
/// not change anything: the frames read whole and the frames that arrive partly
/// over the socket give the same messages and the same end. Each input costs at
/// most two local connections and two threads.
pub fn socket_handshake(data: &[u8]) {
    let [cut, flags, rest @ ..] = data else {
        return;
    };
    let (version, rest) = line(rest);
    let (key, frames) = line(rest);
    opening(
        (flags & NO_VERSION == 0).then_some(version),
        (flags & NO_KEY == 0).then_some(key),
    );

    let whole = received(frames, &[]);
    let (already_read, over_the_socket) =
        frames.split_at(frames.len() * usize::from(*cut) / usize::from(u8::MAX));
    if over_the_socket.is_empty() {
        return;
    }
    assert_eq!(
        whole,
        received(already_read, over_the_socket),
        "a cut after {} of {} bytes changed what the server received",
        already_read.len(),
        frames.len()
    );
}

/// The bytes before the first newline and the bytes after it. With no newline,
/// the line is everything.
fn line(data: &[u8]) -> (&[u8], &[u8]) {
    match data.iter().position(|&byte| byte == b'\n') {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[]),
    }
}

/// Checks the server's answer to an opening with these two header values. Bytes
/// that are no header value never reach the server's check, so they end this
/// one.
fn opening(version: Option<&[u8]>, key: Option<&[u8]>) {
    let mut request = Request::builder();
    if let Some(version) = version {
        request = request.header("sec-websocket-version", version);
    }
    if let Some(key) = key {
        request = request.header("sec-websocket-key", key);
    }
    let Some(headers) = request.headers_ref() else {
        return;
    };
    let accept = nvs_server::fuzz::websocket_opening(headers);
    let expected = key
        .filter(|_| version == Some(b"13".as_slice()))
        .map(accept_key);
    assert_eq!(
        accept, expected,
        "the answer to version {version:?} and key {key:?}"
    );
    if let Some(accept) = accept {
        let digits = accept.strip_suffix('=').unwrap_or_default();
        assert!(
            digits.len() == 27
                && digits
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/')),
            "the accept value is not the base64 of 20 bytes: {accept:?}"
        );
    }
}

/// Every message the server receives from a client, and how the connection
/// ends: `Ok` for a close, or the error.
///
/// The server has `already_read` before its first read. The client writes
/// `rest`, ends its writing, and reads until the server closes. It never closes
/// first, so the server can always write its pongs and its close frame.
fn received(already_read: &[u8], rest: &[u8]) -> (Vec<PeerFrame>, Result<(), PeerError>) {
    let (server, mut client) = connected();
    let bounds = Connection {
        frame: FRAME,
        message: MESSAGE,
        idle: PATIENCE,
        send: PATIENCE,
        ..Connection::default()
    };
    let framed = Framed::new(server, already_read.to_vec(), bounds, Draining::detached());
    std::thread::scope(|scope| {
        scope.spawn(move || {
            // Both calls fail only when the server has already closed, and the
            // read below then ends at once.
            let _ = client.write_all(rest);
            let _ = client.shutdown(Shutdown::Write);
            let _ = std::io::copy(&mut client, &mut std::io::sink());
        });
        until_the_end(framed, already_read.len() + rest.len())
    })
}

/// Receives until the connection ends, and checks each message against the
/// limit and all of them against the `sent` bytes. The return closes the
/// server's end, which is what ends the client's read.
fn until_the_end(mut framed: Framed, sent: usize) -> (Vec<PeerFrame>, Result<(), PeerError>) {
    let started = Instant::now();
    let mut messages = Vec::new();
    let mut accounted = 0;
    let end = loop {
        let message = match framed.receive() {
            Ok(Some(message)) => message,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        };
        let length = match &message {
            PeerFrame::Text(text) => text.len(),
            PeerFrame::Binary(bytes) => bytes.len(),
        };
        assert!(
            length <= MESSAGE,
            "a message of {length} bytes is over the limit of {MESSAGE}"
        );
        accounted += SHORTEST + length;
        messages.push(message);
        assert!(
            accounted <= sent,
            "{} messages need {accounted} bytes, and the client sent {sent}",
            messages.len()
        );
    };
    assert!(
        started.elapsed() < PATIENCE,
        "the connection ended only on the clock, after {} messages",
        messages.len()
    );
    (messages, end)
}

/// The server's end and the client's end of one connection. A socket pair has
/// no port, so a search never runs out of them.
#[cfg(unix)]
fn connected() -> (NvsConnection, Socket) {
    let (server, client) = Socket::pair().expect("the OS refused a socket pair");
    let server = nvs_host::NvsUnix::from_std(server).expect("the socket refused non-blocking mode");
    (NvsConnection::Unix(server), client)
}

/// The server's end and the client's end of one connection, over loopback.
#[cfg(not(unix))]
fn connected() -> (NvsConnection, Socket) {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("the OS refused a port");
    let addr = listener
        .local_addr()
        .expect("a bound listener had no address");
    let client = Socket::connect(addr).expect("the loopback refused a connection");
    let (server, _) = listener.accept().expect("the accept failed");
    let server = nvs_host::NvsTcp::from_std(server).expect("the socket refused non-blocking mode");
    (NvsConnection::Tcp(server), client)
}
