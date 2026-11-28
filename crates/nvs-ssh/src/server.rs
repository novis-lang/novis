//! The server side, for tests only (the `test-server` feature).
//!
//! [`Transport::server`] runs the same state machine as the client, from the other side: it sends
//! its `KEXINIT` as soon as the client's version line arrives, answers `ECDH_INIT` with its host
//! key and a signature of the exchange hash, and can be told to leave out strict key exchange or
//! any algorithm, so a test reaches every branch of the client's negotiation.
//!
//! [`Session`] adds the server's end of the sign-in and the channel: it accepts the
//! `ssh-userauth` service, checks `publickey`, `password` and `keyboard-interactive` against an
//! [`Account`], confirms one `session` channel and starts its `sftp` subsystem. What the client
//! sends on the channel comes out as [`ServerEvent`]s, and [`Session::send`] answers.
//!
//! [`SftpServer`] is the subsystem's server over a folder: a test hands it the channel's data
//! and sends what it gives back.

mod sftp;

pub use sftp::SftpServer;

use std::collections::VecDeque;

use ring::rand::SystemRandom;
use ring::signature::{self, EcdsaKeyPair, Ed25519KeyPair};

use crate::Error;
use crate::auth::{
    CONNECTION, MSG_EXT_INFO, MSG_SERVICE_ACCEPT, MSG_SERVICE_REQUEST, MSG_USERAUTH_60,
    MSG_USERAUTH_FAILURE, MSG_USERAUTH_INFO_RESPONSE, MSG_USERAUTH_REQUEST, MSG_USERAUTH_SUCCESS,
    USERAUTH,
};
use crate::channel::{
    Channel, ChannelEvent, MSG_CHANNEL_FAILURE, MSG_CHANNEL_OPEN, MSG_CHANNEL_OPEN_CONFIRMATION,
    MSG_CHANNEL_OPEN_FAILURE, MSG_CHANNEL_REQUEST, MSG_CHANNEL_SUCCESS, MSG_GLOBAL_REQUEST,
    MSG_REQUEST_FAILURE, PACKET, WINDOW,
};
use crate::cipher::CIPHERS;
use crate::hostkey::{self, HOST_KEY_ALGORITHMS, key_type_of};
use crate::kex::{KEY_EXCHANGES, Offer, STRICT_SERVER};
use crate::key::PrivateKey;
use crate::transport::{Config, Event, Role, Transport};
use crate::wire::{Reader, Writer};

/// A host key the test server signs with.
pub struct HostKey(PrivateKey);

impl std::fmt::Debug for HostKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HostKey")
            .field(&crate::fingerprint(self.0.blob()))
            .finish()
    }
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerConfig")
            .field("host_keys", &self.host_keys)
            .field("kex", &self.kex)
            .field("ciphers", &self.ciphers)
            .field("strict_kex", &self.strict_kex)
            .finish_non_exhaustive()
    }
}

impl HostKey {
    /// A new random Ed25519 key.
    pub fn ed25519() -> Result<Self, Error> {
        let pkcs8 =
            Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| Error::Crypto)?;
        PrivateKey::from_pkcs8(pkcs8.as_ref()).map(Self)
    }

    /// A new random ECDSA key on P-256, or on P-384 when `p384`.
    pub fn ecdsa(p384: bool) -> Result<Self, Error> {
        let alg = if p384 {
            &signature::ECDSA_P384_SHA384_FIXED_SIGNING
        } else {
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING
        };
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(alg, &SystemRandom::new()).map_err(|_| Error::Crypto)?;
        PrivateKey::from_pkcs8(pkcs8.as_ref()).map(Self)
    }

    /// An RSA key from its PKCS#8 DER form. `ring` cannot make an RSA key, so a test reads a
    /// fixed one.
    pub fn rsa(pkcs8: &[u8]) -> Result<Self, Error> {
        PrivateKey::from_pkcs8(pkcs8).map(Self)
    }

    /// The public key in SSH wire form, as the server sends it.
    pub fn blob(&self) -> &[u8] {
        self.0.blob()
    }

    fn key_type(&self) -> &str {
        hostkey::blob_type(self.0.blob()).unwrap_or("")
    }

    /// The signature blob of `message` under `algorithm`.
    pub(crate) fn sign(
        &self,
        algorithm: &str,
        message: &[u8],
        rng: &SystemRandom,
    ) -> Result<Vec<u8>, Error> {
        self.0.sign(algorithm, message, rng)
    }
}

/// What the test server offers.
pub struct ServerConfig {
    /// The keys it may present. It offers only the algorithms one of them signs.
    pub host_keys: Vec<HostKey>,
    /// Its key exchanges, in its order.
    pub kex: Vec<&'static str>,
    /// Its host-key algorithms, in its order.
    pub host_key_algorithms: Vec<&'static str>,
    /// Its ciphers, in its order.
    pub ciphers: Vec<&'static str>,
    /// Whether it offers strict key exchange.
    pub strict_kex: bool,
    /// When it rekeys on its own.
    pub transport: Config,
}

impl ServerConfig {
    /// Everything this crate offers, with these host keys.
    pub fn new(host_keys: Vec<HostKey>) -> Self {
        Self {
            host_keys,
            kex: KEY_EXCHANGES.to_vec(),
            host_key_algorithms: HOST_KEY_ALGORITHMS.to_vec(),
            ciphers: CIPHERS.to_vec(),
            strict_kex: true,
            transport: Config::default(),
        }
    }
}

pub(crate) struct ServerSide {
    config: ServerConfig,
}

impl ServerSide {
    pub(crate) fn offer(&self, first: bool) -> Offer {
        let mut kex = self.config.kex.clone();
        if first && self.config.strict_kex {
            kex.push(STRICT_SERVER);
        }
        let host_key = self
            .config
            .host_key_algorithms
            .iter()
            .copied()
            .filter(|a| self.key_for(a).is_some())
            .collect();
        Offer {
            kex,
            host_key,
            ciphers: self.config.ciphers.clone(),
        }
    }

    pub(crate) fn key_for(&self, algorithm: &str) -> Option<&HostKey> {
        let wanted = key_type_of(algorithm);
        self.config
            .host_keys
            .iter()
            .find(|k| k.key_type() == wanted)
    }
}

impl Transport {
    /// A test server with `config`.
    pub fn server(config: ServerConfig) -> Self {
        let transport = config.transport.clone();
        let role = Role::Server(Box::new(ServerSide { config }));
        Self::new(role, transport, "SSH-2.0-NovisTest_1.0".into())
    }
}

/// The one account the test server signs in, and how.
#[derive(Clone, Debug)]
pub struct Account {
    /// The user name.
    pub user: String,
    /// The password `password` and `keyboard-interactive` check.
    pub password: Option<String>,
    /// The public key blobs `publickey` accepts.
    pub keys: Vec<Vec<u8>>,
    /// The methods it offers, in its order.
    pub methods: Vec<&'static str>,
    /// The `server-sig-algs` its `EXT_INFO` names, or `None` to send no `EXT_INFO`.
    pub sig_algs: Option<Vec<&'static str>>,
    /// Whether it starts an `sftp` subsystem when asked.
    pub sftp: bool,
}

impl Account {
    /// An account for `user` that offers the three methods and every signature algorithm, with
    /// no password and no key yet.
    pub fn new(user: &str) -> Self {
        Self {
            user: user.to_owned(),
            password: None,
            keys: Vec::new(),
            methods: vec!["publickey", "password", "keyboard-interactive"],
            sig_algs: Some(HOST_KEY_ALGORITHMS.to_vec()),
            sftp: true,
        }
    }
}

/// What the test server saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerEvent {
    /// Something happened on the channel.
    Channel(ChannelEvent),
    /// A message the session does not handle itself, such as the client's answer to a channel
    /// the server tried to open.
    Other(Vec<u8>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    SigningIn,
    Asking,
    Connected,
}

/// The test server's whole connection: transport, sign-in and one channel.
pub struct Session {
    transport: Transport,
    account: Account,
    stage: Stage,
    channel: Option<Channel>,
    signed_in_by: Option<String>,
    attempts: Vec<String>,
    events: VecDeque<ServerEvent>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("signed_in_by", &self.signed_in_by)
            .field("attempts", &self.attempts)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// A test server with `config` that signs in `account`.
    pub fn new(config: ServerConfig, account: Account) -> Self {
        Self {
            transport: Transport::server(config),
            account,
            stage: Stage::SigningIn,
            channel: None,
            signed_in_by: None,
            attempts: Vec::new(),
            events: VecDeque::new(),
        }
    }

    /// How the client signed in, such as `password` or `publickey rsa-sha2-512`.
    pub fn signed_in_by(&self) -> Option<&str> {
        self.signed_in_by.as_deref()
    }

    /// Every sign-in request the client sent, in order, by method.
    pub fn attempts(&self) -> &[String] {
        &self.attempts
    }

    /// Reads what the client sent.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.transport.feed(bytes)?;
        while let Some(event) = self.transport.next_event() {
            match event {
                Event::Ready => self.on_ready()?,
                Event::Message(payload) => self.on_message(&payload)?,
            }
        }
        if let Some(channel) = self.channel.as_mut() {
            self.events
                .extend(channel.events.drain(..).map(ServerEvent::Channel));
        }
        Ok(())
    }

    /// The bytes to send to the client.
    pub fn take_output(&mut self) -> Vec<u8> {
        self.transport.take_output()
    }

    /// The next thing the server saw. Taking data counts it as consumed.
    pub fn next_event(&mut self) -> Option<ServerEvent> {
        let event = self.events.pop_front()?;
        if let (ServerEvent::Channel(ChannelEvent::Data(data)), Some(channel)) =
            (&event, self.channel.as_mut())
        {
            let _ = channel.consume(&mut self.transport, data.len());
        }
        Some(event)
    }

    /// Sends channel data to the client, within the client's window.
    pub fn send(&mut self, data: &[u8]) -> Result<(), Error> {
        let channel = self
            .channel
            .as_mut()
            .ok_or_else(|| Error::Channel("no channel is open".into()))?;
        channel.send(&mut self.transport, data)
    }

    /// Sends any message, so a test can send what a misbehaving server would.
    pub fn send_message(&mut self, payload: Vec<u8>) -> Result<(), Error> {
        self.transport.send(payload)
    }

    fn on_ready(&mut self) -> Result<(), Error> {
        if let Some(algs) = &self.account.sig_algs {
            let mut w = Writer::new();
            w.byte(MSG_EXT_INFO)
                .uint32(1)
                .string(b"server-sig-algs")
                .string(algs.join(",").as_bytes());
            self.transport.send(w.0)?;
        }
        Ok(())
    }

    fn on_message(&mut self, payload: &[u8]) -> Result<(), Error> {
        let mut r = Reader::new(&payload[1..]);
        match (payload[0], self.stage) {
            (MSG_SERVICE_REQUEST, Stage::SigningIn) => {
                if r.string()? != USERAUTH {
                    return Err(Error::Protocol("an unknown service".into()));
                }
                let mut w = Writer::new();
                w.byte(MSG_SERVICE_ACCEPT).string(USERAUTH);
                self.transport.send(w.0)
            }
            (MSG_USERAUTH_REQUEST, Stage::SigningIn | Stage::Asking) => {
                self.stage = Stage::SigningIn;
                self.on_userauth(payload)
            }
            (MSG_USERAUTH_INFO_RESPONSE, Stage::Asking) => {
                self.stage = Stage::SigningIn;
                let count = r.uint32()?;
                let answer = if count == 1 { Some(r.utf8()?) } else { None };
                let right = answer.is_some() && answer == self.account.password.as_deref();
                self.answer(right, "keyboard-interactive")
            }
            (MSG_GLOBAL_REQUEST, Stage::Connected) => Ok(()),
            (MSG_CHANNEL_OPEN, Stage::Connected) if self.channel.is_none() => {
                let kind = r.string()?;
                let (sender, window, packet) = (r.uint32()?, r.uint32()?, r.uint32()?);
                let mut w = Writer::new();
                if kind == b"session" {
                    w.byte(MSG_CHANNEL_OPEN_CONFIRMATION)
                        .uint32(sender)
                        .uint32(0)
                        .uint32(WINDOW)
                        .uint32(PACKET);
                    self.channel = Some(Channel::accepted(sender, window, packet)?);
                } else {
                    w.byte(MSG_CHANNEL_OPEN_FAILURE)
                        .uint32(sender)
                        .uint32(3)
                        .string(b"unknown channel type")
                        .string(b"");
                }
                self.transport.send(w.0)
            }
            (MSG_CHANNEL_REQUEST, Stage::Connected) if self.channel.is_some() => {
                let _recipient = r.uint32()?;
                let name = r.string()?;
                let want_reply = r.boolean()?;
                let started = name == b"subsystem" && r.string()? == b"sftp" && self.account.sftp;
                if started {
                    self.events
                        .push_back(ServerEvent::Channel(ChannelEvent::Open));
                }
                if want_reply {
                    let mut w = Writer::new();
                    w.byte(if started {
                        MSG_CHANNEL_SUCCESS
                    } else {
                        MSG_CHANNEL_FAILURE
                    })
                    .uint32(0);
                    self.transport.send(w.0)?;
                }
                Ok(())
            }
            (MSG_CHANNEL_OPEN_FAILURE | MSG_REQUEST_FAILURE | MSG_CHANNEL_FAILURE, _) => {
                self.events.push_back(ServerEvent::Other(payload.to_vec()));
                Ok(())
            }
            (_, Stage::Connected) if self.channel.is_some() => {
                let channel = self.channel.as_mut().ok_or(Error::Crypto)?;
                channel.on_message(&mut self.transport, payload)
            }
            (number, _) => Err(Error::Protocol(format!(
                "the test server does not expect message {number} here"
            ))),
        }
    }

    fn on_userauth(&mut self, payload: &[u8]) -> Result<(), Error> {
        let mut r = Reader::new(&payload[1..]);
        let user = r.utf8()?;
        if r.string()? != CONNECTION {
            return Err(Error::Protocol("an unknown service".into()));
        }
        let method = r.utf8()?;
        let right_user = user == self.account.user;
        let offered = self.account.methods.contains(&method);
        match method {
            "publickey" => {
                let signed = r.boolean()?;
                let algorithm = r.utf8()?.to_owned();
                let blob = r.string()?;
                self.attempts.push(format!("publickey {algorithm}"));
                let known = self.account.keys.iter().any(|k| k == blob);
                if !signed {
                    return self.answer(false, "publickey");
                }
                let signature = r.string()?;
                // The signed data is the session id and this request without its signature.
                let mut data = Writer::new();
                data.string(self.transport.session_id().ok_or(Error::Crypto)?);
                data.raw(&payload[..payload.len() - 4 - signature.len()]);
                let valid = hostkey::verify(&algorithm, blob, signature, &data.0).is_ok();
                let label = format!("publickey {algorithm}");
                self.answer(right_user && offered && known && valid, &label)
            }
            "password" => {
                let _change = r.boolean()?;
                let password = r.utf8()?;
                self.attempts.push("password".into());
                let right = Some(password) == self.account.password.as_deref();
                self.answer(right_user && offered && right, "password")
            }
            "keyboard-interactive" => {
                self.attempts.push("keyboard-interactive".into());
                if !(right_user && offered) {
                    return self.answer(false, method);
                }
                let mut w = Writer::new();
                w.byte(MSG_USERAUTH_60)
                    .string(b"")
                    .string(b"")
                    .string(b"")
                    .uint32(1)
                    .string(b"Password: ")
                    .boolean(false);
                self.stage = Stage::Asking;
                self.transport.send(w.0)
            }
            other => {
                self.attempts.push(other.to_owned());
                self.answer(false, other)
            }
        }
    }

    fn answer(&mut self, accepted: bool, label: &str) -> Result<(), Error> {
        if accepted {
            self.signed_in_by = Some(label.to_owned());
            self.stage = Stage::Connected;
            return self.transport.send(vec![MSG_USERAUTH_SUCCESS]);
        }
        let mut w = Writer::new();
        w.byte(MSG_USERAUTH_FAILURE)
            .name_list(&self.account.methods)
            .boolean(false);
        self.transport.send(w.0)
    }
}
