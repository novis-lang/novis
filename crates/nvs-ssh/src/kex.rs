//! Algorithm negotiation (RFC 4253 § 7.1), the key exchanges, the exchange hash and the key
//! derivation of RFC 4253 § 7.2.
//!
//! **The exchanges.** The hybrid post-quantum `mlkem768x25519-sha256` comes first
//! (`draft-ietf-sshm-mlkem-hybrid-kex`, `rule:security/every-key-exchange-is-hybrid-post-quantum-first`),
//! then the elliptic-curve exchanges of RFC 8731 and RFC 5656 § 4. All of them travel in messages
//! 30 and 31, `MSG_KEX_ECDH_INIT` and `MSG_KEX_ECDH_REPLY`.
//!
//! **The hybrid's bytes.** The client's `C_INIT` is its ML-KEM-768 encapsulation key (1184 bytes)
//! followed by its X25519 public key (32 bytes). The server's `S_REPLY` is the ML-KEM-768
//! ciphertext (1088 bytes) followed by its X25519 public key. The shared secret `K` is SHA-256
//! over the ML-KEM secret followed by the X25519 secret. A value of any other length ends the
//! connection, and so does an encapsulation key that fails FIPS 203's modulus check.
//!
//! **`K`'s encoding differs.** The draft hashes the hybrid's `K` into the exchange hash and the key
//! derivation as a `string`, where the elliptic-curve exchanges use an `mpint`. [`Secret`] keeps
//! `K` already encoded, so the two readers cannot disagree on it.
//!
//! **What the hybrid spends:** about 1.2 KB more in the client's message and 1.1 KB more in the
//! server's, one ML-KEM key generation and decapsulation per key exchange, and the 2400-byte
//! decapsulation key from `C_INIT` to the reply, per key exchange in flight. `libcrux-ml-kem` is
//! ML-KEM-768, and every random byte comes from `ring`'s `SystemRandom`.

use libcrux_ml_kem::KEY_GENERATION_SEED_SIZE;
use libcrux_ml_kem::mlkem768::{self, MlKem768Ciphertext, MlKem768PrivateKey};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};

use crate::Error;
use crate::cipher::{CIPHERS, Cipher};
use crate::wire::{Reader, Writer};

/// The key exchanges this crate offers, in the order it offers them.
pub const KEY_EXCHANGES: [&str; 5] = [
    "mlkem768x25519-sha256",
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
    /// `mlkem768x25519-sha256`: ML-KEM-768 and X25519 together.
    Mlkem768X25519,
    Curve25519,
    P256,
    P384,
}

/// The length of an ML-KEM-768 encapsulation key, the start of the hybrid's `C_INIT`.
#[cfg(feature = "test-server")]
const ENCAPSULATION_KEY_LEN: usize = 1184;
/// The length of an ML-KEM-768 ciphertext, the start of the hybrid's `S_REPLY`.
const CIPHERTEXT_LEN: usize = 1088;
/// The length of an X25519 public key, the end of either hybrid value.
const X25519_LEN: usize = 32;

/// The client's private half of one key exchange, from its `C_INIT` to the server's reply.
pub(crate) enum ClientKey {
    /// An elliptic-curve exchange's ephemeral key.
    Ecdh(EphemeralPrivateKey),
    /// The hybrid's ML-KEM-768 decapsulation key and its X25519 key.
    Hybrid {
        ml_kem: Box<ClearedKey>,
        x25519: EphemeralPrivateKey,
    },
}

/// An ML-KEM-768 decapsulation key that is overwritten with zeros when it is dropped
/// (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`).
///
/// `libcrux-ml-kem` 0.0.12's key has no `Drop` and gives no mutable access to its bytes, so the
/// drop assigns its all-zero `Default` and passes the field to [`std::hint::black_box`], which
/// keeps the compiler from removing a store nothing reads. A copy the key left on the stack while
/// it was moved is not cleared. `nvs-host`'s `tls::hybrid` has the same type for TLS.
///
/// **What it spends:** one write of 2,400 bytes per exchange, when the exchange ends.
pub(crate) struct ClearedKey(MlKem768PrivateKey);

impl Drop for ClearedKey {
    fn drop(&mut self) {
        self.0 = MlKem768PrivateKey::default();
        std::hint::black_box(&self.0);
    }
}

/// The shared secret `K`, encoded as the exchange hash and the key derivation read it: an `mpint`
/// for an elliptic-curve exchange and a `string` for the hybrid. Its buffer is a [`Cleared`].
pub(crate) struct Secret(Cleared);

/// Secret bytes on the heap that are overwritten with zeros when they are dropped, as
/// [`ClearedKey`] is: the shared secret `K`, the raw agreed secret it is encoded from, and the
/// exchange hash's input, which contains `K`.
///
/// The drop writes zeros over the whole capacity, so bytes a shorter value left past its end are
/// cleared too, and passes the buffer to [`std::hint::black_box`] so the stores are kept. Every
/// buffer here is allocated at its final size, so no growth leaves a copy in freed memory. A copy
/// on the stack is not cleared: the hybrid's two 32-byte secrets and the SHA-256 output that
/// becomes `K`, as `ring` and `libcrux-ml-kem` return them.
///
/// **What it spends:** one write of each buffer's capacity when it is dropped, under 300 bytes
/// for `K` and about 1.5 KB for the hybrid's exchange hash input, per key exchange.
pub(crate) struct Cleared(Vec<u8>);

impl Cleared {
    /// Writes zeros over every byte of the buffer's capacity. The length becomes the capacity.
    fn wipe(&mut self) {
        let capacity = self.0.capacity();
        self.0.fill(0);
        self.0.resize(capacity, 0);
        std::hint::black_box(&self.0);
    }
}

impl Drop for Cleared {
    fn drop(&mut self) {
        self.wipe();
    }
}

fn invalid_value() -> Error {
    Error::Protocol("the peer's key-exchange value is not a valid key".into())
}

/// `N` bytes from the system's random generator.
fn random<const N: usize>(rng: &SystemRandom) -> Result<[u8; N], Error> {
    let mut bytes = [0u8; N];
    rng.fill(&mut bytes).map_err(|_| Error::Crypto)?;
    Ok(bytes)
}

/// Splits a hybrid value into its ML-KEM part of `ml_kem_len` bytes and its X25519 part.
fn split(value: &[u8], ml_kem_len: usize) -> Result<(&[u8], &[u8]), Error> {
    if value.len() != ml_kem_len + X25519_LEN {
        return Err(invalid_value());
    }
    Ok(value.split_at(ml_kem_len))
}

/// A fresh ephemeral key and its public half, `Q_C` or `Q_S`.
fn ephemeral(
    algorithm: &'static agreement::Algorithm,
    rng: &SystemRandom,
) -> Result<(EphemeralPrivateKey, Vec<u8>), Error> {
    let private = EphemeralPrivateKey::generate(algorithm, rng).map_err(|_| Error::Crypto)?;
    let public = private.compute_public_key().map_err(|_| Error::Crypto)?;
    Ok((private, public.as_ref().to_vec()))
}

/// The raw agreed secret. `ring` checks that the peer's point is on the curve, and refuses an
/// all-zero X25519 result.
fn agree(
    algorithm: &'static agreement::Algorithm,
    private: EphemeralPrivateKey,
    peer: &[u8],
) -> Result<Cleared, Error> {
    agreement::agree_ephemeral(
        private,
        &UnparsedPublicKey::new(algorithm, peer),
        |secret| Cleared(secret.to_vec()),
    )
    .map_err(|_| invalid_value())
}

/// The hybrid's `K`: SHA-256 over the ML-KEM secret and then the X25519 secret, as a `string`.
fn hybrid_secret(ml_kem: &[u8], x25519: &[u8]) -> Secret {
    let mut ctx = digest::Context::new(&digest::SHA256);
    ctx.update(ml_kem);
    ctx.update(x25519);
    let digest = ctx.finish();
    let mut w = Writer(Vec::with_capacity(4 + digest.as_ref().len()));
    w.string(digest.as_ref());
    Secret(Cleared(w.0))
}

/// An elliptic-curve exchange's `K`: the agreed secret's big-endian digits, as an `mpint`.
fn ecdh_secret(secret: &Cleared) -> Secret {
    // Room for the length, a possible leading zero byte and every digit.
    let mut w = Writer(Vec::with_capacity(5 + secret.0.len()));
    w.mpint(&secret.0);
    Secret(Cleared(w.0))
}

impl Exchange {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "mlkem768x25519-sha256" => Some(Self::Mlkem768X25519),
            "curve25519-sha256" | "curve25519-sha256@libssh.org" => Some(Self::Curve25519),
            "ecdh-sha2-nistp256" => Some(Self::P256),
            "ecdh-sha2-nistp384" => Some(Self::P384),
            _ => None,
        }
    }

    fn agreement(self) -> &'static agreement::Algorithm {
        match self {
            Self::Mlkem768X25519 | Self::Curve25519 => &agreement::X25519,
            Self::P256 => &agreement::ECDH_P256,
            Self::P384 => &agreement::ECDH_P384,
        }
    }

    pub(crate) fn hash(self) -> &'static digest::Algorithm {
        match self {
            Self::Mlkem768X25519 | Self::Curve25519 | Self::P256 => &digest::SHA256,
            Self::P384 => &digest::SHA384,
        }
    }

    /// The client's private half and its `C_INIT` (`Q_C` for an elliptic-curve exchange).
    pub(crate) fn client_init(self, rng: &SystemRandom) -> Result<(ClientKey, Vec<u8>), Error> {
        let (x25519, q_c) = ephemeral(self.agreement(), rng)?;
        if self != Self::Mlkem768X25519 {
            return Ok((ClientKey::Ecdh(x25519), q_c));
        }
        let pair = mlkem768::generate_key_pair(random::<KEY_GENERATION_SEED_SIZE>(rng)?);
        let (ml_kem, public) = pair.into_parts();
        let init = [public.as_slice().as_slice(), &q_c].concat();
        Ok((
            ClientKey::Hybrid {
                ml_kem: Box::new(ClearedKey(ml_kem)),
                x25519,
            },
            init,
        ))
    }

    /// The client's `K`, from its private half and the server's `S_REPLY` (`Q_S`).
    pub(crate) fn client_finish(self, key: ClientKey, reply: &[u8]) -> Result<Secret, Error> {
        match key {
            ClientKey::Ecdh(private) => Ok(ecdh_secret(&agree(self.agreement(), private, reply)?)),
            ClientKey::Hybrid { ml_kem, x25519 } => {
                let (ciphertext, q_s) = split(reply, CIPHERTEXT_LEN)?;
                let ciphertext =
                    MlKem768Ciphertext::try_from(ciphertext).map_err(|_| invalid_value())?;
                let classical = agree(&agreement::X25519, x25519, q_s)?;
                let shared = mlkem768::decapsulate(&ml_kem.0, &ciphertext);
                Ok(hybrid_secret(&shared, &classical.0))
            }
        }
    }

    /// The server's `S_REPLY` (`Q_S`) and `K`, from the client's `C_INIT` (`Q_C`).
    #[cfg(feature = "test-server")]
    pub(crate) fn server_reply(
        self,
        rng: &SystemRandom,
        init: &[u8],
    ) -> Result<(Vec<u8>, Secret), Error> {
        if self != Self::Mlkem768X25519 {
            let (private, q_s) = ephemeral(self.agreement(), rng)?;
            let secret = ecdh_secret(&agree(self.agreement(), private, init)?);
            return Ok((q_s, secret));
        }
        let (public, q_c) = split(init, ENCAPSULATION_KEY_LEN)?;
        let public = mlkem768::MlKem768PublicKey::try_from(public).map_err(|_| invalid_value())?;
        if !mlkem768::validate_public_key(&public) {
            return Err(invalid_value());
        }
        let (private, q_s) = ephemeral(&agreement::X25519, rng)?;
        let classical = agree(&agreement::X25519, private, q_c)?;
        let seed = random::<{ libcrux_ml_kem::ENCAPS_SEED_SIZE }>(rng)?;
        let (ciphertext, shared) = mlkem768::encapsulate(&public, seed);
        let reply = [ciphertext.as_slice().as_slice(), &q_s].concat();
        Ok((reply, hybrid_secret(&shared, &classical.0)))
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

/// The exchange hash `H` of RFC 5656 § 4, with `K` in its exchange's encoding.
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
    secret: &Secret,
) -> Vec<u8> {
    let fields = [
        client_version,
        server_version,
        client_init,
        server_init,
        host_key,
        q_c,
        q_s,
    ];
    let len = fields.iter().map(|f| 4 + f.len()).sum::<usize>() + secret.0.0.len();
    let mut w = Writer(Vec::with_capacity(len));
    w.string(client_version).string(server_version);
    w.string(client_init).string(server_init).string(host_key);
    w.string(q_c).string(q_s).raw(&secret.0.0);
    let input = Cleared(std::mem::take(&mut w.0));
    digest::digest(exchange.hash(), &input.0).as_ref().to_vec()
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
    secret: &Secret,
    hash: &[u8],
    letter: u8,
    session_id: &[u8],
    len: usize,
) -> Vec<u8> {
    let mut ctx = digest::Context::new(exchange.hash());
    ctx.update(&secret.0.0);
    ctx.update(hash);
    ctx.update(&[letter]);
    ctx.update(session_id);
    let mut out = ctx.finish().as_ref().to_vec();
    while out.len() < len {
        let mut ctx = digest::Context::new(exchange.hash());
        ctx.update(&secret.0.0);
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
    secret: &Secret,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wipe_writes_zeros_over_the_whole_capacity() {
        let mut bytes = Vec::with_capacity(64);
        bytes.extend_from_slice(&[0xA5; 48]);
        bytes.truncate(16);
        let mut secret = Cleared(bytes);
        let capacity = secret.0.capacity();
        secret.wipe();
        assert_eq!(
            secret.0.len(),
            capacity,
            "the wipe reaches the spare capacity"
        );
        assert!(secret.0.iter().all(|&b| b == 0), "every byte is zero");
        assert_eq!(
            secret.0.capacity(),
            capacity,
            "the wipe does not reallocate"
        );
    }

    /// A buffer that grew while `K` was written would leave a copy in the freed allocation,
    /// so every `K` is written into a buffer of its final size.
    #[test]
    fn every_shared_secret_is_written_without_growing_its_buffer() {
        let raws: [&[u8]; 4] = [&[0x7F; 32], &[0x80; 32], &[0, 0, 0x91, 2], &[0; 32]];
        for raw in raws {
            let secret = ecdh_secret(&Cleared(raw.to_vec()));
            let k = &secret.0.0;
            assert!(
                k.capacity() <= 5 + raw.len(),
                "{raw:?}: capacity {}",
                k.capacity()
            );
            assert_eq!(&k[..4], &u32::try_from(k.len() - 4).unwrap().to_be_bytes());
        }
        let secret = hybrid_secret(&[1; 32], &[2; 32]);
        assert_eq!(secret.0.0.len(), 36);
        assert_eq!(secret.0.0.capacity(), 36);
    }
}
