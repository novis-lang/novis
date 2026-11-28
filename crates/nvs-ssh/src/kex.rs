//! Algorithm negotiation (RFC 4253 § 7.1), the elliptic-curve key exchanges (RFC 5656 § 4 and
//! RFC 8731), the exchange hash and the key derivation of RFC 4253 § 7.2.

use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};

use crate::Error;
use crate::cipher::{CIPHERS, Cipher};
use crate::wire::{Reader, Writer};

/// The key exchanges this crate offers, in the order it offers them.
pub const KEY_EXCHANGES: [&str; 4] = [
    "curve25519-sha256",
    "curve25519-sha256@libssh.org",
    "ecdh-sha2-nistp256",
    "ecdh-sha2-nistp384",
];

/// The client's half of strict key exchange (OpenSSH's `PROTOCOL`, the Terrapin fix).
pub(crate) const STRICT_CLIENT: &str = "kex-strict-c-v00@openssh.com";
/// The server's half.
pub(crate) const STRICT_SERVER: &str = "kex-strict-s-v00@openssh.com";
/// RFC 8308's signal that the client reads `SSH_MSG_EXT_INFO`, which carries the server's
/// `server-sig-algs` a sign-in with an RSA key needs.
pub(crate) const EXT_INFO_CLIENT: &str = "ext-info-c";

/// Sent in the MAC lists and never used: every cipher offered is an AEAD, which carries its own
/// tag, and some servers refuse a `KEXINIT` whose MAC list has no name they know.
const MACS: [&str; 2] = ["hmac-sha2-256-etm@openssh.com", "hmac-sha2-256"];

pub(crate) const MSG_KEXINIT: u8 = 20;
pub(crate) const MSG_NEWKEYS: u8 = 21;
pub(crate) const MSG_KEX_ECDH_INIT: u8 = 30;
pub(crate) const MSG_KEX_ECDH_REPLY: u8 = 31;

/// One negotiated key exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exchange {
    Curve25519,
    P256,
    P384,
}

impl Exchange {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "curve25519-sha256" | "curve25519-sha256@libssh.org" => Some(Self::Curve25519),
            "ecdh-sha2-nistp256" => Some(Self::P256),
            "ecdh-sha2-nistp384" => Some(Self::P384),
            _ => None,
        }
    }

    fn agreement(self) -> &'static agreement::Algorithm {
        match self {
            Self::Curve25519 => &agreement::X25519,
            Self::P256 => &agreement::ECDH_P256,
            Self::P384 => &agreement::ECDH_P384,
        }
    }

    pub(crate) fn hash(self) -> &'static digest::Algorithm {
        match self {
            Self::Curve25519 | Self::P256 => &digest::SHA256,
            Self::P384 => &digest::SHA384,
        }
    }

    /// A fresh ephemeral key and its public half, `Q_C` or `Q_S`.
    pub(crate) fn ephemeral(
        self,
        rng: &SystemRandom,
    ) -> Result<(EphemeralPrivateKey, Vec<u8>), Error> {
        let private =
            EphemeralPrivateKey::generate(self.agreement(), rng).map_err(|_| Error::Crypto)?;
        let public = private.compute_public_key().map_err(|_| Error::Crypto)?;
        Ok((private, public.as_ref().to_vec()))
    }

    /// The shared secret `K`, as the big-endian digits it is hashed as. `ring` checks that the
    /// peer's point is on the curve, and refuses an all-zero X25519 result.
    pub(crate) fn agree(self, private: EphemeralPrivateKey, peer: &[u8]) -> Result<Vec<u8>, Error> {
        agreement::agree_ephemeral(
            private,
            &UnparsedPublicKey::new(self.agreement(), peer),
            |secret| secret.to_vec(),
        )
        .map_err(|_| Error::Protocol("the peer's key-exchange value is not a valid key".into()))
    }
}

/// What one key exchange agreed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Algorithms {
    /// The key exchange, by its name.
    pub kex: &'static str,
    /// The host-key algorithm.
    pub host_key: &'static str,
    /// The cipher from client to server.
    pub cipher_out: &'static str,
    /// The cipher from server to client.
    pub cipher_in: &'static str,
    /// Whether both sides offered strict key exchange in the first `KEXINIT`.
    pub strict: bool,
}

/// The lists one side writes in its `KEXINIT`.
#[derive(Clone, Debug)]
pub(crate) struct Offer {
    pub(crate) kex: Vec<&'static str>,
    pub(crate) host_key: Vec<&'static str>,
    pub(crate) ciphers: Vec<&'static str>,
}

impl Offer {
    /// The `KEXINIT` payload, with a fresh cookie.
    pub(crate) fn kexinit(&self, rng: &SystemRandom) -> Result<Vec<u8>, Error> {
        let mut cookie = [0; 16];
        rng.fill(&mut cookie).map_err(|_| Error::Crypto)?;
        let mut w = Writer::new();
        w.byte(MSG_KEXINIT).raw(&cookie);
        w.name_list(&self.kex).name_list(&self.host_key);
        w.name_list(&self.ciphers).name_list(&self.ciphers);
        w.name_list(&MACS).name_list(&MACS);
        w.name_list(&["none"]).name_list(&["none"]);
        w.name_list(&[]).name_list(&[]);
        w.boolean(false).uint32(0);
        Ok(w.0)
    }
}

/// The lists a peer's `KEXINIT` names, and whether it guessed and sent its first packet.
pub(crate) struct PeerOffer<'a> {
    pub(crate) kex: Vec<&'a str>,
    pub(crate) host_key: Vec<&'a str>,
    pub(crate) cipher_c2s: Vec<&'a str>,
    pub(crate) cipher_s2c: Vec<&'a str>,
    pub(crate) compression_c2s: Vec<&'a str>,
    pub(crate) compression_s2c: Vec<&'a str>,
    pub(crate) follows: bool,
}

impl<'a> PeerOffer<'a> {
    pub(crate) fn parse(payload: &'a [u8]) -> Result<Self, Error> {
        let mut r = Reader::new(payload);
        r.byte()?;
        r.raw(16)?;
        let kex = r.name_list()?;
        let host_key = r.name_list()?;
        let cipher_c2s = r.name_list()?;
        let cipher_s2c = r.name_list()?;
        r.name_list()?;
        r.name_list()?;
        let compression_c2s = r.name_list()?;
        let compression_s2c = r.name_list()?;
        r.name_list()?;
        r.name_list()?;
        let follows = r.boolean()?;
        r.uint32()?;
        Ok(Self {
            kex,
            host_key,
            cipher_c2s,
            cipher_s2c,
            compression_c2s,
            compression_s2c,
            follows,
        })
    }
}

/// RFC 4253 § 7.1: the first name on the client's list that is also on the server's.
fn first_common(client: &[&str], server: &[&str], what: &str) -> Result<&'static str, Error> {
    client
        .iter()
        .find(|name| server.contains(name))
        .and_then(|name| static_name(name))
        .ok_or_else(|| Error::Negotiation(format!("the server offers no {what} this client has")))
}

/// The `'static` copy of a name this crate offers.
fn static_name(name: &str) -> Option<&'static str> {
    KEY_EXCHANGES
        .iter()
        .chain(crate::hostkey::HOST_KEY_ALGORITHMS.iter())
        .chain(CIPHERS.iter())
        .find(|known| **known == name)
        .copied()
}

/// Negotiates every algorithm from the client's lists and the server's. `first` says whether
/// this is the connection's first key exchange, the only one strict key exchange is read in.
pub(crate) fn negotiate(
    client: &PeerOffer<'_>,
    server: &PeerOffer<'_>,
    first: bool,
    strict_before: bool,
) -> Result<Algorithms, Error> {
    let strict = if first {
        client.kex.contains(&STRICT_CLIENT) && server.kex.contains(&STRICT_SERVER)
    } else {
        strict_before
    };
    for list in [
        &client.compression_c2s,
        &client.compression_s2c,
        &server.compression_c2s,
        &server.compression_s2c,
    ] {
        if !list.contains(&"none") {
            return Err(Error::Negotiation(
                "the peer offers no uncompressed transport".into(),
            ));
        }
    }
    Ok(Algorithms {
        kex: first_common(&client.kex, &server.kex, "key exchange")?,
        host_key: first_common(&client.host_key, &server.host_key, "host-key algorithm")?,
        cipher_out: first_common(&client.cipher_c2s, &server.cipher_c2s, "cipher")?,
        cipher_in: first_common(&client.cipher_s2c, &server.cipher_s2c, "cipher")?,
        strict,
    })
}

/// The exchange hash `H` of RFC 5656 § 4.
#[allow(clippy::too_many_arguments)]
pub(crate) fn exchange_hash(
    exchange: Exchange,
    client_version: &[u8],
    server_version: &[u8],
    client_init: &[u8],
    server_init: &[u8],
    host_key: &[u8],
    q_c: &[u8],
    q_s: &[u8],
    secret: &[u8],
) -> Vec<u8> {
    let mut w = Writer::new();
    w.string(client_version).string(server_version);
    w.string(client_init).string(server_init).string(host_key);
    w.string(q_c).string(q_s).mpint(secret);
    digest::digest(exchange.hash(), &w.0).as_ref().to_vec()
}

/// The six values of RFC 4253 § 7.2, for one direction.
pub(crate) struct DirectionKeys {
    pub(crate) cipher: Cipher,
    pub(crate) iv: Vec<u8>,
    pub(crate) key: Vec<u8>,
}

/// RFC 4253 § 7.2: `HASH(K || H || letter || session_id)`, extended until `len` bytes.
fn derive(
    exchange: Exchange,
    secret: &[u8],
    hash: &[u8],
    letter: u8,
    session_id: &[u8],
    len: usize,
) -> Vec<u8> {
    let mut k = Writer::new();
    k.mpint(secret);
    let mut ctx = digest::Context::new(exchange.hash());
    ctx.update(&k.0);
    ctx.update(hash);
    ctx.update(&[letter]);
    ctx.update(session_id);
    let mut out = ctx.finish().as_ref().to_vec();
    while out.len() < len {
        let mut ctx = digest::Context::new(exchange.hash());
        ctx.update(&k.0);
        ctx.update(hash);
        ctx.update(&out);
        out.extend_from_slice(ctx.finish().as_ref());
    }
    out.truncate(len);
    out
}

/// The client-to-server and server-to-client keys.
pub(crate) fn keys(
    algorithms: &Algorithms,
    exchange: Exchange,
    secret: &[u8],
    hash: &[u8],
    session_id: &[u8],
) -> Result<(DirectionKeys, DirectionKeys), Error> {
    let side = |name: &str, iv: u8, key: u8| -> Result<DirectionKeys, Error> {
        let cipher = Cipher::from_name(name).ok_or(Error::Crypto)?;
        Ok(DirectionKeys {
            cipher,
            iv: derive(exchange, secret, hash, iv, session_id, cipher.iv_len()),
            key: derive(exchange, secret, hash, key, session_id, cipher.key_len()),
        })
    };
    Ok((
        side(algorithms.cipher_out, b'A', b'C')?,
        side(algorithms.cipher_in, b'B', b'D')?,
    ))
}
