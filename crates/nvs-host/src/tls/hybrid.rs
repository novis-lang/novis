//! X25519MLKEM768, the hybrid post-quantum key exchange every TLS 1.3 session offers first
//! (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`).
//!
//! The group is `draft-ietf-tls-ecdhe-mlkem`'s code point 0x11EC. It joins two key exchanges, and
//! the session key stays secret while either one holds: ML-KEM-768 (FIPS 203) against a quantum
//! computer that records today's traffic, and X25519 against a flaw in the younger algorithm.
//! ML-KEM-768 is `libcrux-ml-kem`, and the X25519 half is `ring`'s, the one every other group in
//! the provider uses. The workspace `Cargo.toml` says why each crate.
//!
//! **The bytes on the wire.** ML-KEM comes first in this group, and X25519 second:
//!
//! - The client's share is the ML-KEM-768 encapsulation key (1184 bytes), then its X25519 public
//!   key (32 bytes).
//! - The server's share is the ML-KEM-768 ciphertext (1088 bytes), then its X25519 public key.
//! - The shared secret is the ML-KEM secret (32 bytes), then the X25519 secret (32 bytes).
//!
//! A share of any other length is an `InvalidKeyShare` error, and so is an encapsulation key that
//! fails FIPS 203's modulus check.
//!
//! **The server encapsulates.** It never sends a key of its own first, so [`Hybrid`] overrides
//! `start_and_complete`: it reads the client's share, encapsulates to it and answers with the
//! ciphertext.
//!
//! **A server that does not know the group costs nothing extra.** [`Active::hybrid_component`]
//! returns the X25519 half, so `rustls` sends a second, plain X25519 share from the same key in
//! the same ClientHello. Such a server picks X25519 at once, with no HelloRetryRequest and no
//! second key generation.
//!
//! **TLS 1.2 never offers it.** The group is defined for TLS 1.3 alone.
//!
//! **What it spends:** about 1.2 KB more in each ClientHello and 1.1 KB more in the server's
//! reply, and one ML-KEM key generation and decapsulation per handshake, tens of microseconds.
//! The decapsulation key, 2400 bytes, is held from the ClientHello to the ServerHello, per
//! handshake in flight. Every random byte comes from `ring`'s `SystemRandom`.

use libcrux_ml_kem::mlkem768::{self, MlKem768Ciphertext, MlKem768PrivateKey, MlKem768PublicKey};
use libcrux_ml_kem::{ENCAPS_SEED_SIZE, KEY_GENERATION_SEED_SIZE};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::crypto::{ActiveKeyExchange, CompletedKeyExchange, SharedSecret, SupportedKxGroup};
use rustls::ffdhe_groups::FfdheGroup;
use rustls::{Error, NamedGroup, PeerMisbehaved, ProtocolVersion};

/// The group: [`super::provider`] lists it first.
pub(crate) static X25519MLKEM768: &dyn SupportedKxGroup = &Hybrid;

/// The length of an ML-KEM-768 encapsulation key, the start of the client's share.
const ENCAPSULATION_KEY_LEN: usize = 1184;
/// The length of an ML-KEM-768 ciphertext, the start of the server's share.
const CIPHERTEXT_LEN: usize = 1088;
/// The length of an X25519 public key, the end of either share.
const X25519_LEN: usize = 32;

const INVALID_KEY_SHARE: Error = Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare);

/// `ring`'s X25519, the classical half.
fn classical() -> &'static dyn SupportedKxGroup {
    rustls::crypto::ring::kx_group::X25519
}

/// `N` bytes from the system's random generator.
fn random<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0u8; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::FailedToGetRandomBytes)?;
    Ok(bytes)
}

/// Splits a share into its ML-KEM part of `ml_kem_len` bytes and its X25519 part.
fn split(share: &[u8], ml_kem_len: usize) -> Result<(&[u8], &[u8]), Error> {
    if share.len() != ml_kem_len + X25519_LEN {
        return Err(INVALID_KEY_SHARE);
    }
    Ok(share.split_at(ml_kem_len))
}

#[derive(Debug)]
struct Hybrid;

impl SupportedKxGroup for Hybrid {
    /// The client's side: a new ML-KEM key pair and a new X25519 key.
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let classical = classical().start()?;
        let pair = mlkem768::generate_key_pair(random::<KEY_GENERATION_SEED_SIZE>()?);
        let (private, public) = pair.into_parts();
        let share = [public.as_slice().as_slice(), classical.pub_key()].concat();
        Ok(Box::new(Active {
            classical,
            private: ClearedKey(private),
            share,
        }))
    }

    /// The server's side: it encapsulates to the client's key and answers with the ciphertext.
    fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
        let (ml_kem, x25519) = split(client_share, ENCAPSULATION_KEY_LEN)?;
        let public = MlKem768PublicKey::try_from(ml_kem).map_err(|_| INVALID_KEY_SHARE)?;
        if !mlkem768::validate_public_key(&public) {
            return Err(INVALID_KEY_SHARE);
        }
        let classical = classical().start_and_complete(x25519)?;
        let (ciphertext, secret) = mlkem768::encapsulate(&public, random::<ENCAPS_SEED_SIZE>()?);
        Ok(CompletedKeyExchange {
            group: NamedGroup::X25519MLKEM768,
            pub_key: [ciphertext.as_slice().as_slice(), &classical.pub_key].concat(),
            secret: SharedSecret::from([&secret[..], classical.secret.secret_bytes()].concat()),
        })
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }

    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

/// An ML-KEM-768 decapsulation key that is overwritten with zeros when it is dropped
/// (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`).
///
/// `libcrux-ml-kem` 0.0.12's key has no `Drop` and gives no mutable access to its bytes, so the
/// drop assigns its all-zero `Default` and passes the field to [`std::hint::black_box`], which
/// keeps the compiler from removing a store nothing reads. A copy the key left on the stack while
/// it was moved is not cleared. `nvs-ssh`'s `kex` has the same type for SSH.
///
/// **What it spends:** one write of 2,400 bytes per handshake, when the handshake ends.
struct ClearedKey(MlKem768PrivateKey);

impl Drop for ClearedKey {
    fn drop(&mut self) {
        self.0 = MlKem768PrivateKey::default();
        std::hint::black_box(&self.0);
    }
}

/// A client's exchange between its ClientHello and the server's reply.
struct Active {
    classical: Box<dyn ActiveKeyExchange>,
    /// The ML-KEM-768 decapsulation key, 2400 bytes.
    private: ClearedKey,
    /// The encapsulation key followed by the X25519 key, as the ClientHello sends it.
    share: Vec<u8>,
}

impl ActiveKeyExchange for Active {
    fn complete(self: Box<Self>, server_share: &[u8]) -> Result<SharedSecret, Error> {
        let (ml_kem, x25519) = split(server_share, CIPHERTEXT_LEN)?;
        let ciphertext = MlKem768Ciphertext::try_from(ml_kem).map_err(|_| INVALID_KEY_SHARE)?;
        let classical = self.classical.complete(x25519)?;
        let secret = mlkem768::decapsulate(&self.private.0, &ciphertext);
        Ok(SharedSecret::from(
            [&secret[..], classical.secret_bytes()].concat(),
        ))
    }

    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        Some((self.classical.group(), self.classical.pub_key()))
    }

    fn complete_hybrid_component(
        self: Box<Self>,
        server_share: &[u8],
    ) -> Result<SharedSecret, Error> {
        self.classical.complete(server_share)
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}
