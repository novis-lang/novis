//! [`Client`]: the transport, the sign-in and the SFTP channel of one connection, as one state
//! machine over bytes.
//!
//! It runs the three in order: the key exchange, then the sign-in once the transport is ready,
//! then the session channel once the server accepts the sign-in. The layer above sends and
//! receives the SFTP subsystem's bytes and nothing else. A sign-in or channel error sends the
//! server `SSH_MSG_DISCONNECT` and ends the connection.

use std::collections::VecDeque;

use crate::Error;
use crate::auth::{Credentials, SignIn};
use crate::channel::{Channel, ChannelEvent};
use crate::hostkey::HostKeys;
use crate::transport::{Config, Event, Transport};

/// RFC 4253 § 11.1's `SSH_DISCONNECT_PROTOCOL_ERROR`.
const DISCONNECT_PROTOCOL_ERROR: u32 = 2;
/// RFC 4253 § 11.1's `SSH_DISCONNECT_BY_APPLICATION`.
const DISCONNECT_BY_APPLICATION: u32 = 11;
/// RFC 4253 § 11.1's `SSH_DISCONNECT_NO_MORE_AUTH_METHODS_AVAILABLE`.
const DISCONNECT_NO_MORE_AUTH_METHODS: u32 = 14;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    SigningIn,
    Connected,
}

/// One SSH connection that signs in and runs the `sftp` subsystem.
pub struct Client {
    transport: Transport,
    sign_in: SignIn,
    channel: Channel,
    stage: Stage,
    events: VecDeque<ChannelEvent>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("transport", &self.transport)
            .field("signed_in_by", &self.sign_in.signed_in_by())
            .field("open", &self.channel.is_open())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client that accepts the host keys `host_keys` allows and signs in with `credentials`.
    pub fn new(config: Config, host_keys: HostKeys, credentials: Credentials) -> Self {
        Self {
            transport: Transport::client(config, host_keys),
            sign_in: SignIn::new(credentials),
            channel: Channel::new(),
            stage: Stage::SigningIn,
            events: VecDeque::new(),
        }
    }

    /// The transport underneath, for its host key and algorithms.
    pub fn transport(&self) -> &Transport {
        &self.transport
    }

    /// How the sign-in succeeded, such as `password` or `publickey ssh-ed25519`, once it has.
    pub fn signed_in_by(&self) -> Option<&str> {
        (self.stage == Stage::Connected)
            .then(|| self.sign_in.signed_in_by())
            .flatten()
    }

    /// Whether the `sftp` subsystem is running.
    pub fn is_open(&self) -> bool {
        self.channel.is_open() && self.transport.is_ready()
    }

    /// Reads what the server sent. An error ends the connection.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.transport.feed(bytes)?;
        let result = self.drain();
        if let Err(error) = &result {
            let reason = match error {
                Error::Auth(_) => DISCONNECT_NO_MORE_AUTH_METHODS,
                Error::Channel(_) => DISCONNECT_BY_APPLICATION,
                _ => DISCONNECT_PROTOCOL_ERROR,
            };
            self.transport.disconnect(reason, &error.to_string());
        }
        result
    }

    fn drain(&mut self) -> Result<(), Error> {
        while let Some(event) = self.transport.next_event() {
            match (event, self.stage) {
                (Event::Ready, _) => self.sign_in.start(&mut self.transport)?,
                (Event::Message(payload), Stage::SigningIn) => {
                    if self.sign_in.on_message(&mut self.transport, &payload)? {
                        self.stage = Stage::Connected;
                        self.channel.open(&mut self.transport)?;
                    }
                }
                (Event::Message(payload), Stage::Connected) => {
                    // A second `EXT_INFO` may follow the sign-in, and says nothing to a channel.
                    if payload[0] != crate::auth::MSG_EXT_INFO {
                        self.channel.on_message(&mut self.transport, &payload)?;
                    }
                }
            }
        }
        self.events.extend(self.channel.events.drain(..));
        Ok(())
    }

    /// The bytes to send to the server, which this call hands over and forgets.
    pub fn take_output(&mut self) -> Vec<u8> {
        self.transport.take_output()
    }

    /// Whether [`Client::take_output`] has bytes.
    pub fn has_output(&self) -> bool {
        self.transport.has_output()
    }

    /// The next thing that happened on the channel, oldest first. Taking data counts it as
    /// consumed, and may grant the server more window.
    pub fn next_event(&mut self) -> Option<ChannelEvent> {
        let event = self.events.pop_front()?;
        if let ChannelEvent::Data(data) = &event {
            // A failure here means the connection already ended, and the next `feed` or
            // `send` says so.
            let _ = self.channel.consume(&mut self.transport, data.len());
        }
        Some(event)
    }

    /// Sends bytes of the SFTP subsystem. Before the subsystem runs, and while the server's
    /// window is closed, they wait; [`Client::pending`] counts them.
    pub fn send(&mut self, data: &[u8]) -> Result<(), Error> {
        self.channel.send(&mut self.transport, data)
    }

    /// The bytes [`Client::send`] took that have not yet gone to the transport.
    pub fn pending(&self) -> usize {
        self.channel.pending()
    }

    /// Closes the channel and ends the connection.
    pub fn close(&mut self) {
        // The connection ends either way, so a failure to send the channel's close changes
        // nothing.
        let _ = self.channel.close(&mut self.transport);
        self.transport.disconnect(
            DISCONNECT_BY_APPLICATION,
            "the client closed the connection",
        );
    }
}
