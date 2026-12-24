//! The door to the readers of a passkey's reply, which are private to
//! `crate::passkey`. This module is that one's child, so it reads them without
//! a wider visibility on any of them.
//!
//! A software authenticator with one fixed key of each algorithm signs here, so
//! a check can give the readers a reply whose signature is right.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair as _};
use sha2::{Digest as _, Sha256};

use super::{
    Algorithm, CHALLENGE_LEN, Cbor, Registered, attestation_auth_data, attested, auth_data,
    key_point, registration, sign_in,
};
use crate::crypto::KeyKind;
use crate::fuzz::fixed_pkcs8;

/// The challenge every reply here is checked against.
pub const PASSKEY_CHALLENGE: [u8; CHALLENGE_LEN] = [0x51; CHALLENGE_LEN];

/// The relying-party id every reply here is checked against.
pub const PASSKEY_RP_ID: &str = "example.com";

/// The origin every reply here is checked against.
pub const PASSKEY_ORIGIN: &str = "https://example.com";

/// The credential id of the software authenticator's keys.
pub const PASSKEY_ID: &[u8] = b"fixed-passkey";

/// The longest credential id a reply may have.
pub const PASSKEY_MAX_ID: usize = super::MAX_ID;

/// A signature algorithm a passkey may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasskeyAlgorithm {
    /// ECDSA over P-256 with SHA-256.
    Es256,
    /// Ed25519.
    Ed25519,
}

impl From<Algorithm> for PasskeyAlgorithm {
    fn from(algorithm: Algorithm) -> Self {
        match algorithm {
            Algorithm::Es256 => Self::Es256,
            Algorithm::Ed25519 => Self::Ed25519,
        }
    }
}

/// A new passkey a registration reply gave.
#[derive(Debug, PartialEq, Eq)]
pub struct Passkey {
    /// The credential id.
    pub id: Vec<u8>,
    /// The COSE key, as the reply wrote it.
    pub key: Vec<u8>,
    /// The key's algorithm.
    pub algorithm: PasskeyAlgorithm,
    /// The sign counter.
    pub sign_count: u32,
}

impl PasskeyAlgorithm {
    /// The software authenticator's P-256 pair.
    fn p256() -> EcdsaKeyPair {
        EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            &fixed_pkcs8(KeyKind::P256),
            &SystemRandom::new(),
        )
        .expect("the fixed key reads")
    }

    /// The software authenticator's Ed25519 pair.
    fn ed25519() -> Ed25519KeyPair {
        Ed25519KeyPair::from_pkcs8_maybe_unchecked(&fixed_pkcs8(KeyKind::Ed25519))
            .expect("the fixed key reads")
    }

    /// The software authenticator's public key of this algorithm, COSE-encoded.
    ///
    /// # Panics
    ///
    /// Never: the fixed key writes.
    #[must_use]
    pub fn cose(self) -> Vec<u8> {
        let map = match self {
            Self::Es256 => {
                let pair = Self::p256();
                let point = pair.public_key().as_ref();
                vec![
                    (Cbor::from(1), Cbor::from(2)),
                    (Cbor::from(3), Cbor::from(-7)),
                    (Cbor::from(-1), Cbor::from(1)),
                    (Cbor::from(-2), Cbor::Bytes(point[1..33].to_vec())),
                    (Cbor::from(-3), Cbor::Bytes(point[33..].to_vec())),
                ]
            }
            Self::Ed25519 => vec![
                (Cbor::from(1), Cbor::from(1)),
                (Cbor::from(3), Cbor::from(-8)),
                (Cbor::from(-1), Cbor::from(6)),
                (
                    Cbor::from(-2),
                    Cbor::Bytes(Self::ed25519().public_key().as_ref().to_vec()),
                ),
            ],
        };
        written(&Cbor::Map(map))
    }

    /// The software authenticator's signature over `message`.
    ///
    /// # Panics
    ///
    /// Never: the fixed key signs.
    #[must_use]
    pub fn sign(self, message: &[u8]) -> Vec<u8> {
        match self {
            Self::Es256 => Self::p256()
                .sign(&SystemRandom::new(), message)
                .expect("the fixed key signs")
                .as_ref()
                .to_vec(),
            Self::Ed25519 => Self::ed25519().sign(message).as_ref().to_vec(),
        }
    }
}

/// `value` as CBOR.
fn written(value: &Cbor) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::ser::into_writer(value, &mut out).expect("a map writes");
    out
}

/// The client data JSON a browser writes for the ceremony `kind`
/// (`webauthn.create` or `webauthn.get`), for the fixed challenge and origin.
#[must_use]
pub fn passkey_client_data(kind: &str) -> String {
    serde_json::json!({
        "type": kind,
        "challenge": URL_SAFE_NO_PAD.encode(PASSKEY_CHALLENGE),
        "origin": PASSKEY_ORIGIN,
        "crossOrigin": false,
    })
    .to_string()
}

/// The authenticator data with the fixed relying party's hash, `flags`,
/// `count` and then `rest` as it is.
#[must_use]
pub fn passkey_auth_data(flags: u8, count: u32, rest: &[u8]) -> Vec<u8> {
    let mut data = Sha256::digest(PASSKEY_RP_ID.as_bytes()).to_vec();
    data.push(flags);
    data.extend_from_slice(&count.to_be_bytes());
    data.extend_from_slice(rest);
    data
}

/// The attestation object around `auth_data`, with the format `none`.
#[must_use]
pub fn passkey_attestation_object(auth_data: &[u8]) -> Vec<u8> {
    written(&Cbor::Map(vec![
        (Cbor::from("fmt"), Cbor::from("none")),
        (Cbor::from("attStmt"), Cbor::Map(Vec::new())),
        (Cbor::from("authData"), Cbor::Bytes(auth_data.to_vec())),
    ]))
}

/// The registration reply a browser sends for these three values.
#[must_use]
pub fn passkey_registration_reply(id: &[u8], client_data: &[u8], attestation: &[u8]) -> String {
    serde_json::json!({
        "id": URL_SAFE_NO_PAD.encode(id),
        "type": "public-key",
        "response": {
            "clientDataJSON": URL_SAFE_NO_PAD.encode(client_data),
            "attestationObject": URL_SAFE_NO_PAD.encode(attestation),
        },
    })
    .to_string()
}

/// The sign-in reply a browser sends for these four values.
#[must_use]
pub fn passkey_sign_in_reply(
    id: &[u8],
    client_data: &[u8],
    auth_data: &[u8],
    signature: &[u8],
) -> String {
    serde_json::json!({
        "id": URL_SAFE_NO_PAD.encode(id),
        "type": "public-key",
        "response": {
            "clientDataJSON": URL_SAFE_NO_PAD.encode(client_data),
            "authenticatorData": URL_SAFE_NO_PAD.encode(auth_data),
            "signature": URL_SAFE_NO_PAD.encode(signature),
        },
    })
    .to_string()
}

/// The bytes an authenticator signs at sign-in: its data, then the SHA-256 of
/// the client data.
#[must_use]
pub fn passkey_signed_bytes(client_data: &[u8], auth_data: &[u8]) -> Vec<u8> {
    let mut message = auth_data.to_vec();
    message.extend_from_slice(&Sha256::digest(client_data));
    message
}

/// The `authData` of an attestation object, or `None` where it is refused.
#[must_use]
pub fn passkey_attestation(object: &[u8]) -> Option<Vec<u8>> {
    attestation_auth_data(object).ok()
}

/// The credential id and the COSE key of a new passkey's authenticator data, or
/// `None` where it is refused.
#[must_use]
pub fn passkey_attested(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let data = auth_data(data).ok()?;
    let new = attested(&data).ok()?;
    Some((new.id.to_vec(), new.key.to_vec()))
}

/// The algorithm of a COSE key and the point a signature check reads, or `None`
/// where it is refused.
#[must_use]
pub fn passkey_key_point(cose: &[u8]) -> Option<(PasskeyAlgorithm, Vec<u8>)> {
    let (algorithm, point) = key_point(cose).ok()?;
    Some((algorithm.into(), point))
}

/// `reply` read as `Core\Passkey::verifyRegistration` reads it, or `None` where
/// it throws.
#[must_use]
pub fn passkey_registration(reply: &str) -> Option<Passkey> {
    let new = registration(reply, &PASSKEY_CHALLENGE, PASSKEY_RP_ID, PASSKEY_ORIGIN).ok()?;
    Some(Passkey {
        id: new.id,
        key: new.key,
        algorithm: new.algorithm.into(),
        sign_count: new.sign_count,
    })
}

/// The sign counter of `reply` as `Core\Passkey::verifySignIn` reads it, or
/// `None` where it throws. The saved passkey is the software authenticator's
/// key of `algorithm`, under [`PASSKEY_ID`] and with the counter `saved`.
#[must_use]
pub fn passkey_sign_in(reply: &str, algorithm: PasskeyAlgorithm, saved: u32) -> Option<u32> {
    let stored = Registered {
        id: PASSKEY_ID.to_vec(),
        key: algorithm.cose(),
        algorithm: match algorithm {
            PasskeyAlgorithm::Es256 => Algorithm::Es256,
            PasskeyAlgorithm::Ed25519 => Algorithm::Ed25519,
        },
        sign_count: saved,
    };
    sign_in(
        reply,
        &PASSKEY_CHALLENGE,
        &stored,
        PASSKEY_RP_ID,
        PASSKEY_ORIGIN,
    )
    .ok()
}
