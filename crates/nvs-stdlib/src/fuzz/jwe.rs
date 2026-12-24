//! The door to the reader of an encrypted token, which is private to
//! `crate::jwe`. This module is that one's child, so it reads it without a
//! wider visibility.
//!
//! A `FATAL` of the reader is a bug and never a verdict on the bytes, so a door
//! panics on one and the check fails.

use super::{
    ALLOWED, KeyKind, PBES2, PrivateKey, USE_OWN, USE_PASSWORD, USE_SHARED, direct, ephemeral,
    header_of, plaintext, sealed, segments, text_member,
};
use crate::crypto;
use crate::fuzz::{fixed_pkcs8, verdict};

/// The longest encoded header a token may have.
pub const JWE_MAX_HEADER: usize = super::MAX_HEADER;

/// The header members a token may have.
pub const JWE_HEADER_MEMBERS: &[&str] = ALLOWED;

/// The fixed key of `Core\Jwe\Key::shared` here.
const SHARED: [u8; crypto::KEY_LEN] = [0x2a; crypto::KEY_LEN];

/// The fixed password of `Core\Jwe\Key::password` here.
const PASSWORD: &[u8] = b"correct horse battery staple";

/// One of the fixed keys a token is opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JweKey {
    /// `Core\Jwe\Key::shared`: the header's `alg` is `dir`.
    Shared,
    /// `Core\Jwe\Key::own` over a P-256 pair: the header's `alg` is `ECDH-ES`.
    P256,
    /// `Core\Jwe\Key::own` over an X25519 pair: the header's `alg` is `ECDH-ES`.
    X25519,
}

impl JweKey {
    /// The curve of an agreement key.
    fn kind(self) -> Option<KeyKind> {
        match self {
            Self::Shared => None,
            Self::P256 => Some(KeyKind::P256),
            Self::X25519 => Some(KeyKind::X25519),
        }
    }
}

/// The token for `payload` that `Core\Jwe::encrypt` writes for `key`, with a
/// fixed IV and a fixed ephemeral pair.
///
/// # Panics
///
/// Never: the fixed keys agree and seal.
#[must_use]
pub fn jwe_token(key: JweKey, payload: &[u8]) -> String {
    let (header, cek) = match key.kind() {
        None => (direct(), SHARED),
        Some(kind) => {
            let der = fixed_pkcs8(kind);
            let own = PrivateKey::read(&der, kind).expect("the fixed key reads");
            let theirs = own.public().expect("the pair has a public half");
            ephemeral(&theirs, &der).expect("the fixed keys agree")
        }
    };
    sealed(&cek, &[7; crypto::GCM_NONCE_LEN], &header, "", payload).expect("the payload is sealed")
}

/// A token whose tag is right for [`JweKey::Shared`] and whose header is
/// `header` as it is. Only the holder of the key can write one.
///
/// # Panics
///
/// Never: the fixed key seals.
#[must_use]
pub fn jwe_shared_token(header: &str, payload: &[u8]) -> String {
    sealed(&SHARED, &[7; crypto::GCM_NONCE_LEN], header, "", payload)
        .expect("the payload is sealed")
}

/// The payload of `token` as `Core\Jwe::decrypt` reads it with `keys`, or
/// `None` where it throws the one sentence of a refused token.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn jwe_opened(keys: &[JweKey], token: &str) -> Option<Vec<u8>> {
    let materials: Vec<Vec<u8>> = keys
        .iter()
        .map(|key| key.kind().map_or_else(|| SHARED.to_vec(), fixed_pkcs8))
        .collect();
    let ring: Vec<_> = keys
        .iter()
        .zip(&materials)
        .map(|(key, material)| {
            let picked = if key.kind().is_some() {
                USE_OWN
            } else {
                USE_SHARED
            };
            (picked, material.as_slice(), key.kind())
        })
        .collect();
    verdict(plaintext(&mut nvs_runtime::Ctx::buffered(), &ring, token)).flatten()
}

/// Whether `Core\Jwe::decrypt` opens `token` with a password key, or `None`
/// for a token that names an iteration count inside the accepted range. Such a
/// token costs up to two million iterations, so the door does not run it.
///
/// Every other token must be refused before the derivation, so it costs no
/// more than its own length. A token this door runs and that derives anyway
/// shows as an input that takes seconds.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn jwe_password_opens(token: &str) -> Option<bool> {
    let costly = segments(token)
        .and_then(|[protected, ..]| header_of(protected))
        .filter(|header| text_member(header, "alg") == Some(PBES2))
        .and_then(|header| header.get("p2c").and_then(serde_json::Value::as_u64))
        .is_some_and(|count| {
            (u64::from(crypto::MIN_ITERATIONS)..=u64::from(crypto::MAX_ITERATIONS)).contains(&count)
        });
    if costly {
        return None;
    }
    let ring = [(USE_PASSWORD, PASSWORD, None)];
    let opened = verdict(plaintext(&mut nvs_runtime::Ctx::buffered(), &ring, token)).flatten();
    Some(opened.is_some())
}
