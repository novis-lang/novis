//! The SSH client `Core\FileTransfer` signs in to an SFTP server with
//! (`rule:core-classes/ssh-client`).
//!
//! **Sans-I/O.** [`Transport`] turns the bytes the peer sent into events and the bytes to send
//! back. It never opens a socket, never waits and never spawns. `nvs-stdlib` drives it over the
//! host's parking stream, so a connection waits on the runtime's own reactor and nothing here
//! needs a second event loop. A test drives a client and the `test-server` side in one process
//! by handing each one's output to the other.
//!
//! **What it offers, in order.** [`KEY_EXCHANGES`]: the hybrid post-quantum
//! `mlkem768x25519-sha256` first, then X25519 and P-256 and P-384 ECDH.
//! [`HOST_KEY_ALGORITHMS`]: Ed25519, ECDSA, then RSA with SHA-512 and SHA-256. [`CIPHERS`]:
//! ChaCha20-Poly1305 then AES-GCM. Every cipher is an AEAD, so no MAC is computed, and there is
//! no compression. Every primitive comes from `ring`, except the hybrid's ML-KEM-768, which is
//! `libcrux-ml-kem`'s.
//!
//! **Strict key exchange is always offered**, which closes the Terrapin prefix-truncation attack
//! (CVE-2023-48795). The client reads the server's `KEXINIT` before it sends its own, and when
//! the server does not offer strict key exchange the client leaves ChaCha20-Poly1305 out of its
//! list, so an AES-GCM cipher is chosen, which Terrapin does not affect. Waiting costs no round
//! trip: the client cannot send its key-exchange value before it knows the server's list anyway.
//!
//! **Rekeying** starts after [`Config::rekey_after_bytes`] in either direction or
//! [`Config::rekey_after`], as OpenSSH's defaults are, and whenever the peer asks. A message sent
//! during a key exchange waits in a queue and goes out under the new keys.
//!
//! **SFTP.** [`sftp`] is protocol version 3 over the channel's bytes: the messages, the request
//! ids, and the message bound [`sftp::MAX_MESSAGE`].
//!
//! **Bounds.** A packet longer than [`MAX_PACKET`] is refused when its first four bytes are read,
//! before a buffer is made for it. The lines before the server's version line are at most
//! [`MAX_PREAMBLE`] bytes.
//!
//! **What it spends:** per connection, the bytes read and not yet a whole packet (at most one
//! packet, [`MAX_PACKET`]), the output not yet taken, the cipher state of each direction, and the
//! messages queued during a key exchange.

mod auth;
mod channel;
mod cipher;
mod client;
mod hostkey;
mod kex;
mod key;
#[cfg(feature = "test-server")]
pub mod server;
pub mod sftp;
mod transport;
mod wire;

pub use auth::Credentials;
pub use channel::{ChannelEvent, PACKET, WINDOW};
pub use cipher::CIPHERS;
pub use client::Client;
pub use hostkey::{HOST_KEY_ALGORITHMS, HostKeys, fingerprint};
pub use kex::{Algorithms, KEY_EXCHANGES};
pub use key::PrivateKey;
pub use transport::{Config, Event, Transport};

use std::fmt;

/// The largest `packet_length` read or sent: 256 KiB, OpenSSH's own `PACKET_MAX_SIZE`.
pub const MAX_PACKET: usize = 256 * 1024;

/// The most bytes read before the peer's version line: 64 KiB, as `Core\Imap`'s greeting cap is.
pub const MAX_PREAMBLE: usize = 64 * 1024;

/// Why a connection cannot go on. Every one ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The peer broke the protocol; the text says how.
    Protocol(String),
    /// The two sides have no algorithm of one kind in common.
    Negotiation(String),
    /// The server's host key is not pinned, is revoked, or its signature does not verify.
    HostKey(String),
    /// A private key file cannot be read, decrypted or used.
    Key(String),
    /// The server accepted none of the sign-in methods the credentials hold.
    Auth(String),
    /// The server did not open the session channel or its `sftp` subsystem.
    Channel(String),
    /// A packet's length is past [`MAX_PACKET`].
    PacketTooLarge(usize),
    /// A packet's authentication tag does not match.
    Mac,
    /// A cryptographic operation failed where no input could make it fail.
    Crypto,
    /// The peer sent `SSH_MSG_DISCONNECT`.
    Disconnected {
        /// The RFC 4253 § 11.1 reason code.
        reason: u32,
        /// The peer's text, cut after its first 1,024 bytes.
        description: String,
    },
    /// The connection already ended, by an error or by [`Transport::disconnect`].
    Closed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(what) => write!(f, "SSH protocol error: {what}"),
            Self::Negotiation(what) => write!(f, "SSH negotiation failed: {what}"),
            Self::HostKey(what) => write!(f, "SSH host key refused: {what}"),
            Self::Key(what) => write!(f, "SSH private key refused: {what}"),
            Self::Auth(what) => write!(f, "SSH sign-in failed: {what}"),
            Self::Channel(what) => write!(f, "SSH channel failed: {what}"),
            Self::PacketTooLarge(len) => {
                write!(
                    f,
                    "an SSH packet of {len} bytes is larger than {MAX_PACKET} bytes"
                )
            }
            Self::Mac => f.write_str("an SSH packet failed its integrity check"),
            Self::Crypto => f.write_str("an SSH cryptographic operation failed"),
            Self::Disconnected {
                reason,
                description,
            } => {
                write!(
                    f,
                    "the SSH peer disconnected (reason {reason}): {description}"
                )
            }
            Self::Closed => f.write_str("the SSH connection is closed"),
        }
    }
}

impl std::error::Error for Error {}
