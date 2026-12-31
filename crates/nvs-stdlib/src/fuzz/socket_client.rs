//! The door to the client's end of a WebSocket, which is private to
//! `crate::http::socket`. This module is that one's child, so it reads it
//! without a wider visibility.

use std::time::{Duration, Instant};

use nvs_runtime::ThrownClass;
use tungstenite::protocol::{Role, WebSocket};

use super::{Open, framing_of, heard, transport};
use crate::fuzz::{Owned, Peer};

/// How long the client waits for its peer. [`Peer`] never waits, so this is an hour: the bound must
/// not end a session that Miri or a loaded machine reads slowly.
const PATIENCE: Duration = Duration::from_secs(3600);

/// One message a WebSocket server sent.
#[derive(Debug, PartialEq, Eq)]
pub enum ServerMessage {
    /// A text message.
    Text(String),
    /// A binary message.
    Binary(Vec<u8>),
}

/// How a conversation ended for the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerEnd {
    /// `receive()` returned `null`.
    Closed,
    /// `receive()` threw an `IOError`.
    Lost,
    /// `receive()` threw another error, for bytes the protocol does not allow
    /// or a message over the limit.
    Refused,
}

/// Every message `receive()` gives for the frames in `sent`, and how the
/// conversation ended. The frames arrive in pieces of at most `chunk` octets,
/// and a message may have at most `max` bytes.
///
/// # Panics
///
/// On a `FATAL` and on a wait that ran out, which are bugs.
#[must_use]
pub fn server_frames(sent: &[u8], chunk: usize, max: usize) -> (Vec<ServerMessage>, ServerEnd) {
    let connection: Box<dyn transport::Connection> = Box::new(Peer::sending(sent, chunk).0);
    // The codec clears its read buffer for every read, so a small one keeps a
    // read in pieces of one byte fast.
    let config = framing_of(max).read_buffer_size(4096);
    let mut open = Open {
        framed: transport::Upgraded {
            socket: WebSocket::from_raw_socket(connection, Role::Client, Some(config)),
            protocol: None,
        },
        idle: PATIENCE,
        until: Instant::now() + PATIENCE,
        send: PATIENCE,
        ping: None,
        reading: std::rc::Rc::new(std::cell::Cell::new(false)),
    };
    let mut messages = Vec::new();
    loop {
        let message = match heard(&mut open) {
            Ok(message) => {
                #[expect(
                    unsafe_code,
                    reason = "`heard` gives a new message or `null`, which its caller owns"
                )]
                // SAFETY: as the reason says, and nothing else has the value.
                unsafe {
                    Owned::adopt(message)
                }
            }
            Err(nvs_runtime::Fault::Thrown(ThrownClass::Io, _)) => {
                return (messages, ServerEnd::Lost);
            }
            Err(nvs_runtime::Fault::Thrown(ThrownClass::Runtime, _)) => {
                return (messages, ServerEnd::Refused);
            }
            Err(fault) => panic!("a server's frames gave {fault:?}"),
        };
        let Some(message) = message.get().obj_ptr() else {
            return (messages, ServerEnd::Closed);
        };
        // `Core\Socket\Message` is a topic, a text, the bytes and a value.
        messages.push(match crate::instance::slot(message, 1).as_text() {
            Some(text) => ServerMessage::Text(text.to_owned()),
            None => ServerMessage::Binary(
                crate::instance::slot(message, 2)
                    .as_bytes()
                    .expect("a message is a text or bytes")
                    .to_vec(),
            ),
        });
    }
}
