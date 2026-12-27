//! A scripted PostgreSQL server on loopback, for the tests that need its exact bytes and no
//! database.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// One backend message: tag, length including itself, body.
pub(crate) fn message(tag: u8, body: &[u8]) -> Vec<u8> {
    let len = u32::try_from(body.len() + 4).expect("a test message fits in a u32");
    let mut out = vec![tag];
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Accepts one connection and completes the startup in the clear.
pub(crate) fn started(listener: &TcpListener) -> TcpStream {
    let (mut stream, _) = listener.accept().expect("the connect was never accepted");
    // A backstop for a client that never closes, so a case cannot hang on it. Nothing waits on
    // this bound.
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("a connected stream takes a read timeout");
    // `SSLRequest`, answered `N`: a loopback address stays in the clear.
    let mut ssl_request = [0_u8; 8];
    stream
        .read_exact(&mut ssl_request)
        .expect("the client sent no `SSLRequest`");
    stream.write_all(b"N").expect("the client went away");
    // The startup message, which is a length and then that many octets.
    drop(body(&mut stream).expect("the client sent no startup message"));
    let mut key = 4242_i32.to_be_bytes().to_vec();
    key.extend_from_slice(&99_i32.to_be_bytes());
    let mut reply = message(b'R', &0_i32.to_be_bytes());
    reply.extend_from_slice(&message(b'K', &key));
    reply.extend_from_slice(&message(b'S', b"server_version\x0016.4\x00"));
    reply.extend_from_slice(&message(b'Z', b"I"));
    stream.write_all(&reply).expect("the client went away");
    stream
}

/// Reads one statement up to its `Sync`, and returns `false` where the client closed instead.
pub(crate) fn statement_arrived(stream: &mut TcpStream) -> bool {
    let mut tag = [0_u8; 1];
    while stream.read_exact(&mut tag).is_ok() && body(stream).is_ok() {
        if tag == *b"S" {
            return true;
        }
    }
    false
}

/// The answer to one statement that selects a `text` column with the name `column`: one row per
/// entry of `rows`.
pub(crate) fn text_rows(column: &str, rows: &[&str]) -> Vec<u8> {
    const TEXT_OID: i32 = 25;
    let mut described = 1_i16.to_be_bytes().to_vec();
    described.extend_from_slice(column.as_bytes());
    described.push(0);
    described.extend_from_slice(&0_i32.to_be_bytes());
    described.extend_from_slice(&0_i16.to_be_bytes());
    described.extend_from_slice(&TEXT_OID.to_be_bytes());
    described.extend_from_slice(&(-1_i16).to_be_bytes());
    described.extend_from_slice(&(-1_i32).to_be_bytes());
    described.extend_from_slice(&0_i16.to_be_bytes());

    let mut reply = message(b'1', b"");
    reply.extend_from_slice(&message(b'2', b""));
    reply.extend_from_slice(&message(b'T', &described));
    for text in rows {
        let length = i32::try_from(text.len()).expect("a test value fits in an i32");
        let mut row = 1_i16.to_be_bytes().to_vec();
        row.extend_from_slice(&length.to_be_bytes());
        row.extend_from_slice(text.as_bytes());
        reply.extend_from_slice(&message(b'D', &row));
    }
    reply.extend_from_slice(&message(
        b'C',
        format!("SELECT {}\0", rows.len()).as_bytes(),
    ));
    reply.extend_from_slice(&message(b'Z', b"I"));
    reply
}

/// The octets behind a length that counts itself.
fn body(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut length = [0_u8; 4];
    stream.read_exact(&mut length)?;
    let length = usize::try_from(u32::from_be_bytes(length)).expect("a length fits a usize");
    let mut body = vec![0_u8; length.saturating_sub(4)];
    stream.read_exact(&mut body)?;
    Ok(body)
}
