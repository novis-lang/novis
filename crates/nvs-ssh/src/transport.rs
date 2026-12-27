//! The SSH transport layer (RFC 4253): the version exchange, the binary packet protocol, the key
//! exchange and rekeying, for the client and, behind `test-server`, for the server.
//!
//! [`Transport::feed`] takes what the peer sent, [`Transport::take_output`] gives what to send,
//! and [`Transport::next_event`] gives what happened. The key exchange runs inside those calls:
//! no message of the layer above goes out until it is done, and none is delivered before it.
//!
//! **Strict key exchange** (section 1.10 of OpenSSH's `PROTOCOL` file). When both sides offered it in their
//! first `KEXINIT`, that `KEXINIT` must be the first packet the peer sent, no other message may
//! arrive during the first key exchange, and each sequence number starts at zero again after
//! each `NEWKEYS`.
//!
//! **A scan** ([`Transport::scan`]) is a client that offers one host-key algorithm and trusts no
//! key. It checks that the server's signature over the exchange hash is made by the key it
//! presents, keeps that key, and disconnects before any key is derived. `nvs` prints the key's
//! fingerprint with it, for an operator to compare and pin. Nothing is sent after the key exchange,
//! so a scan can never sign in.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ring::rand::SystemRandom;

use crate::cipher::{CIPHERS, Opener, Sealer};
use crate::hostkey::{self, HostKeys};
use crate::kex::{
    self, Algorithms, ClientKey, EXT_INFO_CLIENT, Exchange, KEY_EXCHANGES, MSG_KEX_ECDH_INIT,
    MSG_KEX_ECDH_REPLY, MSG_KEXINIT, MSG_NEWKEYS, Offer, PeerOffer, STRICT_CLIENT, STRICT_SERVER,
};
use crate::wire::{Reader, Writer};
use crate::{Error, MAX_PREAMBLE};

const MSG_DISCONNECT: u8 = 1;
/// RFC 4253 § 11.1's `SSH_DISCONNECT_BY_APPLICATION`, which a scan ends with.
const DISCONNECT_BY_APPLICATION: u32 = 11;
const MSG_IGNORE: u8 = 2;
const MSG_UNIMPLEMENTED: u8 = 3;
const MSG_DEBUG: u8 = 4;

/// RFC 4253 § 4.2: a version line is at most 255 bytes with its CR LF.
const MAX_VERSION_LINE: usize = 255;

/// The most replies to the peer's own requests that wait for one key exchange to end. OpenSSH
/// sends one keep-alive request at a time, so a peer past this leaves the exchange open on purpose.
const MAX_WAITING_REPLIES: usize = 256;

/// When a connection starts a new key exchange on its own.
#[derive(Clone, Debug)]
pub struct Config {
    /// Bytes sent or received under one set of keys: 1 GiB by default, as OpenSSH's.
    pub rekey_after_bytes: u64,
    /// Time under one set of keys: one hour by default, as OpenSSH's.
    pub rekey_after: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            rekey_after_bytes: 1 << 30,
            rekey_after: Duration::from_secs(3600),
        }
    }
}

/// What a [`Transport`] reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The first key exchange is done, and [`Transport::send`] goes out encrypted.
    Ready,
    /// A message of the layer above, as its payload: message number first.
    Message(Vec<u8>),
}

pub(crate) enum Role {
    Client(HostKeys),
    /// A client that offers this one host-key algorithm, keeps the key and disconnects.
    Scan(&'static str),
    #[cfg(feature = "test-server")]
    Server(Box<crate::server::ServerSide>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Version,
    Exchanging,
    Ready,
    Closed,
}

/// One key exchange in progress.
#[derive(Default)]
struct Kex {
    local_init: Option<Vec<u8>>,
    peer_init: Option<Vec<u8>>,
    algorithms: Option<Algorithms>,
    /// The client's private half and `C_INIT`, between `ECDH_INIT` and the reply.
    ephemeral: Option<(ClientKey, Vec<u8>)>,
    /// The receiving keys, set once this side sent `NEWKEYS`.
    next_opener: Option<Opener>,
    /// The peer guessed its first key-exchange packet and guessed wrong.
    skip_guess: bool,
}

/// One SSH connection's transport, as a state machine over bytes.
pub struct Transport {
    role: Role,
    config: Config,
    rng: SystemRandom,
    phase: Phase,
    input: Vec<u8>,
    output: Vec<u8>,
    local_version: Vec<u8>,
    peer_version: Vec<u8>,
    preamble: usize,
    sealer: Sealer,
    opener: Opener,
    seq_out: u32,
    seq_in: u32,
    packets_in: u64,
    session_id: Option<Vec<u8>>,
    strict: bool,
    kex: Option<Kex>,
    queued: VecDeque<Vec<u8>>,
    /// How many messages in `queued` came from [`Transport::reply`].
    waiting_replies: usize,
    events: VecDeque<Event>,
    bytes_since_kex: u64,
    keys_since: Instant,
    exchanges: u32,
    algorithms: Option<Algorithms>,
    host_key: Option<Vec<u8>>,
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transport")
            .field("client", &self.is_client())
            .field("ready", &self.is_ready())
            .field("algorithms", &self.algorithms)
            .field("key_exchanges", &self.exchanges)
            .finish_non_exhaustive()
    }
}

impl Transport {
    pub(crate) fn new(role: Role, config: Config, version: String) -> Self {
        let mut output = version.clone().into_bytes();
        output.extend_from_slice(b"\r\n");
        Self {
            role,
            config,
            rng: SystemRandom::new(),
            phase: Phase::Version,
            input: Vec::new(),
            output,
            local_version: version.into_bytes(),
            peer_version: Vec::new(),
            preamble: 0,
            sealer: Sealer::Clear,
            opener: Opener::Clear,
            seq_out: 0,
            seq_in: 0,
            packets_in: 0,
            session_id: None,
            strict: false,
            kex: Some(Kex::default()),
            queued: VecDeque::new(),
            waiting_replies: 0,
            events: VecDeque::new(),
            bytes_since_kex: 0,
            keys_since: Instant::now(),
            exchanges: 0,
            algorithms: None,
            host_key: None,
        }
    }

    /// A client that accepts only the server host keys `host_keys` allows.
    pub fn client(config: Config, host_keys: HostKeys) -> Self {
        let version = format!("SSH-2.0-Novis_{}", env!("CARGO_PKG_VERSION"));
        Self::new(Role::Client(host_keys), config, version)
    }

    /// A client that offers only the host-key algorithm `algorithm`, one of
    /// [`hostkey::HOST_KEY_ALGORITHMS`]. Once the server's signature checks out it disconnects, and
    /// [`Transport::host_key`] is the key. A server without the algorithm fails the key exchange
    /// with [`Error::Negotiation`].
    pub fn scan(algorithm: &'static str) -> Self {
        let version = format!("SSH-2.0-Novis_{}", env!("CARGO_PKG_VERSION"));
        Self::new(Role::Scan(algorithm), Config::default(), version)
    }

    fn is_client(&self) -> bool {
        matches!(self.role, Role::Client(_) | Role::Scan(_))
    }

    /// Reads what the peer sent. An error ends the connection, and every later call returns
    /// [`Error::Closed`].
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.phase == Phase::Closed {
            return Err(Error::Closed);
        }
        self.input.extend_from_slice(bytes);
        let result = self.process();
        if result.is_err() {
            self.phase = Phase::Closed;
        }
        result
    }

    /// The bytes to send to the peer, which this call hands over and forgets.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    /// Whether [`Transport::take_output`] has bytes.
    pub fn has_output(&self) -> bool {
        !self.output.is_empty()
    }

    /// The bytes read that are not yet a whole packet or line. Only the fuzz check
    /// `ssh_packet` calls it, to hold it under [`crate::MAX_PACKET`] and [`MAX_PREAMBLE`].
    #[doc(hidden)]
    pub fn buffered(&self) -> usize {
        self.input.len()
    }

    /// The next thing that happened, oldest first.
    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Whether the first key exchange is done.
    pub fn is_ready(&self) -> bool {
        self.session_id.is_some() && self.phase != Phase::Closed
    }

    /// What the last key exchange agreed on.
    pub fn algorithms(&self) -> Option<&Algorithms> {
        self.algorithms.as_ref()
    }

    /// The exchange hash of the first key exchange, which a sign-in signs.
    pub fn session_id(&self) -> Option<&[u8]> {
        self.session_id.as_deref()
    }

    /// The server's host key blob, once the first key exchange checked it.
    pub fn host_key(&self) -> Option<&[u8]> {
        self.host_key.as_deref()
    }

    /// How many key exchanges have finished, the first one included.
    pub fn key_exchanges(&self) -> u32 {
        self.exchanges
    }

    /// Sends a message of the layer above. During a key exchange it waits, and goes out under
    /// the new keys.
    pub fn send(&mut self, payload: Vec<u8>) -> Result<(), Error> {
        if self.phase == Phase::Closed {
            return Err(Error::Closed);
        }
        if payload.is_empty() {
            return Err(Error::Protocol("a message has no message number".into()));
        }
        if self.phase != Phase::Ready || self.kex.is_some() {
            self.queued.push_back(payload);
            return Ok(());
        }
        self.seal(&payload)?;
        self.rekey_if_due()
    }

    /// [`Transport::send`] for the reply to a request the peer made. The peer decides how many of
    /// these there are, and until it sends its own `KEXINIT` it may go on asking, so the replies
    /// that wait are bounded and one more ends the connection. What the layer above sends is not
    /// counted, because that layer bounds it.
    pub(crate) fn reply(&mut self, payload: Vec<u8>) -> Result<(), Error> {
        if self.phase != Phase::Ready || self.kex.is_some() {
            if self.waiting_replies == MAX_WAITING_REPLIES {
                return Err(Error::Protocol(
                    "the peer sent too many requests during a key exchange".into(),
                ));
            }
            self.waiting_replies += 1;
        }
        self.send(payload)
    }

    /// Starts a key exchange now, unless one is already running.
    pub fn rekey(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Ready || self.kex.is_some() {
            return Ok(());
        }
        self.kex = Some(Kex::default());
        self.send_kexinit()
    }

    /// Sends `SSH_MSG_DISCONNECT` and ends the connection.
    pub fn disconnect(&mut self, reason: u32, description: &str) {
        if self.phase == Phase::Closed {
            return;
        }
        if self.phase != Phase::Version {
            let mut w = Writer::new();
            w.byte(MSG_DISCONNECT)
                .uint32(reason)
                .string(description.as_bytes())
                .string(b"");
            // The connection ends either way, so a failure to seal changes nothing.
            let _ = self.seal(&w.0);
        }
        self.phase = Phase::Closed;
    }

    fn rekey_if_due(&mut self) -> Result<(), Error> {
        if self.bytes_since_kex >= self.config.rekey_after_bytes
            || self.keys_since.elapsed() >= self.config.rekey_after
        {
            self.rekey()?;
        }
        Ok(())
    }

    fn seal(&mut self, payload: &[u8]) -> Result<(), Error> {
        let before = self.output.len();
        self.sealer
            .seal(self.seq_out, payload, &self.rng, &mut self.output)?;
        self.seq_out = self.seq_out.wrapping_add(1);
        self.bytes_since_kex += (self.output.len() - before) as u64;
        Ok(())
    }

    fn process(&mut self) -> Result<(), Error> {
        if self.phase == Phase::Version && !self.read_version()? {
            return Ok(());
        }
        let mut start = 0;
        let result = loop {
            if self.phase == Phase::Closed {
                break Ok(());
            }
            match self.opener.open(self.seq_in, &self.input[start..]) {
                Ok(None) => break Ok(()),
                Ok(Some((payload, used))) => {
                    start += used;
                    self.seq_in = self.seq_in.wrapping_add(1);
                    self.packets_in += 1;
                    self.bytes_since_kex += used as u64;
                    if let Err(error) = self.dispatch(payload) {
                        break Err(error);
                    }
                }
                Err(error) => break Err(error),
            }
        };
        self.input.drain(..start);
        result?;
        if self.phase == Phase::Ready && self.kex.is_none() {
            self.rekey_if_due()?;
        }
        Ok(())
    }

    /// Reads lines until the peer's version line. Returns whether it has arrived.
    fn read_version(&mut self) -> Result<bool, Error> {
        loop {
            let Some(end) = self.input.iter().position(|&b| b == b'\n') else {
                if self.preamble + self.input.len() > MAX_PREAMBLE {
                    return Err(Error::Protocol("the peer sent no version line".into()));
                }
                return Ok(false);
            };
            let line: Vec<u8> = self.input.drain(..=end).collect();
            self.preamble += line.len();
            if self.preamble > MAX_PREAMBLE {
                return Err(Error::Protocol("the peer sent no version line".into()));
            }
            if !line.starts_with(b"SSH-") {
                continue;
            }
            if line.len() > MAX_VERSION_LINE {
                return Err(Error::Protocol(
                    "the peer's version line is too long".into(),
                ));
            }
            let text = line.strip_suffix(b"\n").unwrap_or(&line);
            let text = text.strip_suffix(b"\r").unwrap_or(text);
            if !(text.starts_with(b"SSH-2.0-") || text.starts_with(b"SSH-1.99-")) {
                return Err(Error::Protocol("the peer does not speak SSH 2.0".into()));
            }
            self.peer_version = text.to_vec();
            self.phase = Phase::Exchanging;
            if !self.is_client() {
                self.send_kexinit()?;
            }
            return Ok(true);
        }
    }

    fn first_kex(&self) -> bool {
        self.session_id.is_none()
    }

    fn dispatch(&mut self, payload: Vec<u8>) -> Result<(), Error> {
        let number = payload[0];
        match number {
            MSG_DISCONNECT => {
                let mut r = Reader::new(&payload[1..]);
                let reason = r.uint32()?;
                let description = String::from_utf8_lossy(r.string()?).into_owned();
                Err(Error::Disconnected {
                    reason,
                    description,
                })
            }
            MSG_IGNORE | MSG_DEBUG | MSG_UNIMPLEMENTED if self.first_kex() && self.strict => Err(
                Error::Protocol("a message arrived during strict key exchange".into()),
            ),
            MSG_IGNORE | MSG_DEBUG | MSG_UNIMPLEMENTED => Ok(()),
            MSG_KEXINIT => self.on_kexinit(payload),
            MSG_NEWKEYS => self.on_newkeys(),
            30..=49 => self.on_kex_message(&payload),
            _ if self.phase == Phase::Ready
                && self.kex.as_ref().is_none_or(|k| k.peer_init.is_none()) =>
            {
                self.events.push_back(Event::Message(payload));
                Ok(())
            }
            _ => Err(Error::Protocol(format!(
                "message {number} arrived during a key exchange"
            ))),
        }
    }

    /// Whether the peer's first `KEXINIT` offered strict key exchange, once it has arrived.
    fn peer_offered_strict(&self) -> bool {
        self.strict
            || self
                .kex
                .as_ref()
                .and_then(|k| k.peer_init.as_ref())
                .is_some_and(|init| {
                    PeerOffer::parse(init).is_ok_and(|offer| {
                        let wanted = if self.is_client() {
                            STRICT_SERVER
                        } else {
                            STRICT_CLIENT
                        };
                        offer.kex.contains(&wanted)
                    })
                })
    }

    /// The lists this side offers in this key exchange. A client's first offer is built after
    /// the server's arrived, so it leaves ChaCha20-Poly1305 out when strict key exchange will not
    /// be on.
    fn offer(&self) -> Offer {
        let first = self.first_kex();
        let host_key = match &self.role {
            Role::Client(host_keys) => host_keys.offered(),
            Role::Scan(algorithm) => vec![*algorithm],
            #[cfg(feature = "test-server")]
            Role::Server(server) => return server.offer(first),
        };
        let strict = if first {
            self.peer_offered_strict()
        } else {
            self.strict
        };
        let mut kex: Vec<&'static str> = KEY_EXCHANGES.to_vec();
        if first {
            kex.push(STRICT_CLIENT);
            kex.push(EXT_INFO_CLIENT);
        }
        let ciphers = CIPHERS
            .iter()
            .copied()
            .filter(|c| strict || *c != "chacha20-poly1305@openssh.com")
            .collect();
        Offer {
            kex,
            host_key,
            ciphers,
        }
    }

    fn send_kexinit(&mut self) -> Result<(), Error> {
        let init = self.offer().kexinit(&self.rng)?;
        self.seal(&init)?;
        if let Some(kex) = self.kex.as_mut() {
            kex.local_init = Some(init);
        }
        Ok(())
    }

    fn on_kexinit(&mut self, payload: Vec<u8>) -> Result<(), Error> {
        if self.phase == Phase::Version {
            return Err(Error::Protocol(
                "a KEXINIT arrived before the version line".into(),
            ));
        }
        let kex = self.kex.get_or_insert_with(Kex::default);
        if kex.peer_init.is_some() {
            return Err(Error::Protocol(
                "a second KEXINIT arrived in one key exchange".into(),
            ));
        }
        kex.peer_init = Some(payload);
        if kex.local_init.is_none() {
            self.send_kexinit()?;
        }
        let first = self.first_kex();
        let client_side = self.is_client();
        let kex = self.kex.as_mut().ok_or(Error::Crypto)?;
        let (local, peer) = (kex.local_init.as_deref(), kex.peer_init.as_deref());
        let local = PeerOffer::parse(local.ok_or(Error::Crypto)?)?;
        let peer = PeerOffer::parse(peer.ok_or(Error::Crypto)?)?;
        let (client, server) = if client_side {
            (&local, &peer)
        } else {
            (&peer, &local)
        };
        let algorithms = kex::negotiate(client, server, first, self.strict)?;
        if first && algorithms.strict && self.packets_in != 1 {
            return Err(Error::Protocol(
                "strict key exchange: the peer's KEXINIT was not its first packet".into(),
            ));
        }
        if peer.follows
            && (peer.kex.first() != Some(&algorithms.kex)
                || peer.host_key.first() != Some(&algorithms.host_key))
        {
            kex.skip_guess = true;
        }
        self.strict = algorithms.strict;
        let exchange = Exchange::from_name(algorithms.kex).ok_or(Error::Crypto)?;
        kex.algorithms = Some(algorithms);
        if client_side {
            let (private, q_c) = exchange.client_init(&self.rng)?;
            let mut w = Writer::new();
            w.byte(MSG_KEX_ECDH_INIT).string(&q_c);
            kex.ephemeral = Some((private, q_c));
            self.seal(&w.0)?;
        }
        Ok(())
    }

    fn on_kex_message(&mut self, payload: &[u8]) -> Result<(), Error> {
        let Some(kex) = self.kex.as_mut() else {
            return Err(Error::Protocol(
                "a key-exchange message arrived outside one".into(),
            ));
        };
        if kex.skip_guess {
            kex.skip_guess = false;
            return Ok(());
        }
        let Some(algorithms) = kex.algorithms.clone() else {
            return Err(Error::Protocol(
                "a key-exchange message arrived before KEXINIT".into(),
            ));
        };
        let exchange = Exchange::from_name(algorithms.kex).ok_or(Error::Crypto)?;
        let (local_init, peer_init) = (
            kex.local_init.clone().ok_or(Error::Crypto)?,
            kex.peer_init.clone().ok_or(Error::Crypto)?,
        );
        let mut r = Reader::new(&payload[1..]);
        match (&self.role, payload[0]) {
            (role @ (Role::Client(_) | Role::Scan(_)), MSG_KEX_ECDH_REPLY) => {
                let k_s = r.string()?;
                let q_s = r.string()?;
                let signature = r.string()?;
                let scan = matches!(role, Role::Scan(_));
                if let Role::Client(host_keys) = role {
                    host_keys.judge(k_s)?;
                }
                let (private, q_c) = kex
                    .ephemeral
                    .take()
                    .ok_or_else(|| Error::Protocol("a second key-exchange reply arrived".into()))?;
                let secret = exchange.client_finish(private, q_s)?;
                let hash = kex::exchange_hash(
                    exchange,
                    &self.local_version,
                    &self.peer_version,
                    &local_init,
                    &peer_init,
                    k_s,
                    &q_c,
                    q_s,
                    &secret,
                );
                hostkey::verify(algorithms.host_key, k_s, signature, &hash)?;
                self.host_key = Some(k_s.to_vec());
                if scan {
                    self.disconnect(DISCONNECT_BY_APPLICATION, "host key read");
                    return Ok(());
                }
                self.switch_keys(&algorithms, exchange, &secret, &hash)
            }
            #[cfg(feature = "test-server")]
            (Role::Server(server), MSG_KEX_ECDH_INIT) => {
                let q_c = r.string()?.to_vec();
                let key = server.key_for(algorithms.host_key).ok_or(Error::Crypto)?;
                let k_s = key.blob().to_vec();
                let (q_s, secret) = exchange.server_reply(&self.rng, &q_c)?;
                let hash = kex::exchange_hash(
                    exchange,
                    &self.peer_version,
                    &self.local_version,
                    &peer_init,
                    &local_init,
                    &k_s,
                    &q_c,
                    &q_s,
                    &secret,
                );
                let signature = key.sign(algorithms.host_key, &hash, &self.rng)?;
                let mut w = Writer::new();
                w.byte(MSG_KEX_ECDH_REPLY)
                    .string(&k_s)
                    .string(&q_s)
                    .string(&signature);
                self.seal(&w.0)?;
                self.switch_keys(&algorithms, exchange, &secret, &hash)
            }
            (_, number) => Err(Error::Protocol(format!(
                "message {number} is not this side's to receive"
            ))),
        }
    }

    /// Derives the new keys, sends `NEWKEYS` and seals under the new keys from then on. The
    /// receiving keys wait for the peer's `NEWKEYS`.
    fn switch_keys(
        &mut self,
        algorithms: &Algorithms,
        exchange: Exchange,
        secret: &kex::Secret,
        hash: &[u8],
    ) -> Result<(), Error> {
        let session_id = self.session_id.get_or_insert_with(|| hash.to_vec()).clone();
        let (c2s, s2c) = kex::keys(algorithms, exchange, secret, hash, &session_id)?;
        let (out, inn) = if self.is_client() {
            (c2s, s2c)
        } else {
            (s2c, c2s)
        };
        self.seal(&[MSG_NEWKEYS])?;
        self.sealer = Sealer::new(out.cipher, &out.key, &out.iv)?;
        if self.strict {
            self.seq_out = 0;
        }
        let opener = Opener::new(inn.cipher, &inn.key, &inn.iv)?;
        if let Some(kex) = self.kex.as_mut() {
            kex.next_opener = Some(opener);
        }
        Ok(())
    }

    fn on_newkeys(&mut self) -> Result<(), Error> {
        let Some(mut kex) = self.kex.take() else {
            return Err(Error::Protocol(
                "NEWKEYS arrived outside a key exchange".into(),
            ));
        };
        let Some(opener) = kex.next_opener.take() else {
            return Err(Error::Protocol(
                "NEWKEYS arrived before the key exchange ended".into(),
            ));
        };
        self.opener = opener;
        if self.strict {
            self.seq_in = 0;
        }
        self.algorithms = kex.algorithms.take();
        self.exchanges += 1;
        self.bytes_since_kex = 0;
        self.keys_since = Instant::now();
        if self.phase == Phase::Exchanging {
            self.phase = Phase::Ready;
            self.events.push_back(Event::Ready);
        }
        self.waiting_replies = 0;
        while let Some(payload) = self.queued.pop_front() {
            self.seal(&payload)?;
        }
        Ok(())
    }
}
