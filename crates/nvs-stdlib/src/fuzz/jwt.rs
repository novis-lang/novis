//! The door to the readers of a signed token and of a remote key set, which
//! are private to `crate::jwt`. This module is that one's child, so it reads
//! them without a wider visibility on any of them.
//!
//! A `FATAL` of either reader is a bug and never a verdict on the bytes, so a
//! door panics on one and the check fails.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use super::{
    DEFAULT_LEEWAY, Issued, KeyFormat, KeyKind, PrivateKey, admitted_set, found_key, framed,
    issued_claims, keys_in, pair_alg, pair_signature,
};
use crate::fuzz::{fixed_pkcs8, verdict};

/// The most keys one set may hold.
pub const JWT_MAX_KEYS: usize = super::MAX_KEYS;

/// The longest token `Core\Jwt::verifyIssued` reads.
pub const JWT_MAX_TOKEN: usize = super::MAX_TOKEN_LEN;

/// The longest key set `Core\Jwt\KeySet::read` reads.
pub const JWT_MAX_KEY_SET: usize = super::MAX_KEY_SET;

/// The header parameters a verifier never accepts.
pub const JWT_REFUSED_HEADER: &[&str] = super::REFUSED_HEADER;

/// The issuer [`jwt_issued`] asks for.
pub const JWT_ISSUER: &str = "https://issuer.example.com";

/// The audience [`jwt_issued`] asks for.
pub const JWT_AUDIENCE: &str = "app";

/// The second [`jwt_issued`] judges a token at.
pub const JWT_NOW: i64 = 1_800_000_000;

/// The leeway in seconds [`jwt_issued`] judges a token with.
pub const JWT_LEEWAY: i64 = DEFAULT_LEEWAY;

/// The kind of one of the two fixed key pairs that sign a token here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JwtPair {
    /// A P-256 pair, whose algorithm is `ES256`.
    P256,
    /// An Ed25519 pair, whose algorithm is `EdDSA`.
    Ed25519,
}

impl JwtPair {
    /// The private half, read as a program's own key is.
    fn private(self) -> (PrivateKey, KeyKind) {
        let kind = match self {
            Self::P256 => KeyKind::P256,
            Self::Ed25519 => KeyKind::Ed25519,
        };
        let pair = PrivateKey::read(&fixed_pkcs8(kind), kind).expect("the fixed key reads");
        (pair, kind)
    }

    /// The JWS algorithm this pair's kind carries.
    #[must_use]
    pub fn alg(self) -> &'static str {
        pair_alg(self.private().1).expect("both kinds sign")
    }

    /// The public half as a JWK, the text of one entry of a key set.
    ///
    /// # Panics
    ///
    /// Never: the fixed key writes.
    #[must_use]
    pub fn jwk(self) -> String {
        let public = self
            .private()
            .0
            .public()
            .expect("the pair has a public half");
        let written = public.write(KeyFormat::Jwk).expect("the key writes");
        String::from_utf8(written).expect("a JWK is text")
    }

    /// The token over `header` and `payload` as they are, signed by this pair.
    ///
    /// # Panics
    ///
    /// Never: the fixed key signs.
    #[must_use]
    pub fn token(self, header: &[u8], payload: &[u8]) -> String {
        let input = signing_input(header, payload);
        let signature = pair_signature(self.private().0, input.as_bytes(), "fuzz")
            .expect("the fixed key signs");
        format!("{input}.{signature}")
    }
}

/// `header.payload`, each base64url: the bytes a signature is over.
fn signing_input(header: &[u8], payload: &[u8]) -> String {
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header),
        URL_SAFE_NO_PAD.encode(payload)
    )
}

/// The token over `header` and `payload` as they are, signed with the shared
/// `key` under `HS256`.
#[must_use]
pub fn jwt_shared_token(header: &[u8], payload: &[u8], key: &[u8]) -> String {
    let input = signing_input(header, payload);
    let tag = crate::hash::hmac_sha256(key, input.as_bytes());
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(tag))
}

/// The scheme an RSA key with no `alg` is read under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JwtRsaScheme {
    /// `RS256`.
    Pkcs1,
    /// `PS256`.
    Pss,
}

/// A key set, as `Core\Jwt\KeySet` stores it.
#[derive(Debug, PartialEq, Eq)]
pub struct JwtKeySet(Vec<u8>);

/// One key of a [`JwtKeySet`].
#[derive(Debug, PartialEq, Eq)]
pub struct JwtSetKey {
    /// The name the document gave it.
    pub kid: Option<String>,
    /// The one JWS algorithm it checks.
    pub alg: &'static str,
    /// Its `SubjectPublicKeyInfo`.
    pub spki: Vec<u8>,
}

impl JwtKeySet {
    /// Every key of the set, in the document's order.
    ///
    /// # Panics
    ///
    /// When the stored set does not read back, which is a bug.
    #[must_use]
    pub fn keys(&self) -> Vec<JwtSetKey> {
        keys_in(&self.0)
            .expect("a set reads back what was stored")
            .into_iter()
            .map(|(kid, kind, spki)| JwtSetKey {
                kid: kid.map(str::to_owned),
                alg: pair_alg(kind).expect("a set holds only keys that sign"),
                spki: spki.to_vec(),
            })
            .collect()
    }
}

/// `jwks` read as `Core\Jwt\KeySet::read` reads it, or `None` where it is
/// refused.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn jwt_key_set(jwks: &str, scheme: Option<JwtRsaScheme>) -> Option<JwtKeySet> {
    let scheme = scheme.map(|scheme| match scheme {
        JwtRsaScheme::Pkcs1 => KeyKind::RsaPkcs1,
        JwtRsaScheme::Pss => KeyKind::RsaPss,
    });
    let admitted = verdict(admitted_set(jwks, scheme))?;
    Some(JwtKeySet(
        framed(&admitted).expect("every admitted key can be stored"),
    ))
}

/// The claims of `token` as `Core\Jwt::verifyIssued` reads them with `set`, or
/// `None` where it throws. The call asks for [`JWT_ISSUER`] and
/// [`JWT_AUDIENCE`] at [`JWT_NOW`], with the default leeway and no other option.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn jwt_issued(token: &str, set: &JwtKeySet) -> Option<String> {
    let asked = Issued {
        token,
        issuer: JWT_ISSUER,
        audience: JWT_AUDIENCE,
        leeway: DEFAULT_LEEWAY,
        typ: None,
        nonce: None,
        max_age: None,
        now: JWT_NOW,
    };
    let keys = keys_in(&set.0).expect("a set reads back what was stored");
    verdict(issued_claims(&asked, |kid| found_key(&keys, kid)))
}
