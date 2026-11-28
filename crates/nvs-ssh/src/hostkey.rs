//! The server's host key: its five algorithms, the check of its signature over the exchange
//! hash, its `SHA256:` fingerprint, and the operator's pins it must match.
//!
//! **There is no trust on first use.** A connection goes on only when the key the server
//! presents matches a pinned fingerprint or a `known_hosts` key, and no `@revoked` key. The
//! check runs before the signature is checked and before any key is derived, so an unpinned
//! server is refused before a sign-in could start.

use base64::Engine as _;
use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};

use crate::Error;
use crate::wire::Reader;

/// The host-key algorithms this crate offers, in the order it offers them.
pub const HOST_KEY_ALGORITHMS: [&str; 5] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "rsa-sha2-512",
    "rsa-sha2-256",
];

/// The key type a host-key algorithm's key blob names. `rsa-sha2-*` signs with an `ssh-rsa` key.
pub(crate) fn key_type_of(algorithm: &str) -> &str {
    if algorithm.starts_with("rsa-sha2-") {
        "ssh-rsa"
    } else {
        algorithm
    }
}

/// The key type a key blob names, or `None` when the blob is not a key.
pub(crate) fn blob_type(blob: &[u8]) -> Option<&str> {
    Reader::new(blob).utf8().ok()
}

/// `SHA256:` and the unpadded base64 of the SHA-256 of `blob`, as `ssh-keygen -l` prints it.
pub fn fingerprint(blob: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, blob);
    format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
    )
}

/// The keys a server may present: the operator's `host_key` fingerprints, or the keys a
/// `known_hosts` file names for the host, and the keys it revokes.
#[derive(Clone, Debug, Default)]
pub struct HostKeys {
    /// `SHA256:` fingerprints, as [`fingerprint`] writes them.
    pub fingerprints: Vec<String>,
    /// Key blobs in SSH wire form.
    pub keys: Vec<Vec<u8>>,
    /// Key blobs that are refused even when they are also in `keys`.
    pub revoked: Vec<Vec<u8>>,
}

impl HostKeys {
    /// Refuses `blob` unless it is pinned and not revoked.
    pub(crate) fn judge(&self, blob: &[u8]) -> Result<(), Error> {
        let print = fingerprint(blob);
        if self.revoked.iter().any(|k| k == blob) {
            return Err(Error::HostKey(format!(
                "the server's host key {print} is revoked"
            )));
        }
        if self.keys.iter().any(|k| k == blob) || self.fingerprints.contains(&print) {
            return Ok(());
        }
        Err(Error::HostKey(format!(
            "the server's host key {print} is not pinned"
        )))
    }

    /// The host-key algorithms to offer: the ones whose key type a pinned `known_hosts` key has
    /// come first, as OpenSSH orders them, so a server with several keys presents a known one.
    /// A fingerprint does not say its key type, so with fingerprints alone the order is
    /// [`HOST_KEY_ALGORITHMS`]'s.
    pub(crate) fn offered(&self) -> Vec<&'static str> {
        let known: Vec<&str> = self.keys.iter().filter_map(|k| blob_type(k)).collect();
        let (mut first, rest): (Vec<_>, Vec<_>) = HOST_KEY_ALGORITHMS
            .iter()
            .partition(|a| known.contains(&key_type_of(a)));
        first.extend(rest);
        first
    }
}

/// An `ecdsa` signature body is two `mpint`s, and `ring` reads them as fixed-width halves.
fn ecdsa_fixed(body: &[u8], width: usize) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(body);
    let mut fixed = Vec::with_capacity(2 * width);
    for _ in 0..2 {
        let digits = r.mpint()?;
        if digits.len() > width {
            return Err(Error::HostKey(
                "an ECDSA signature is longer than its curve".into(),
            ));
        }
        fixed.resize(fixed.len() + width - digits.len(), 0);
        fixed.extend_from_slice(digits);
    }
    Ok(fixed)
}

/// Checks that `signature` (the server's signature blob) is `algorithm`'s signature of `message`
/// by the key in `blob`.
pub(crate) fn verify(
    algorithm: &str,
    blob: &[u8],
    signature: &[u8],
    message: &[u8],
) -> Result<(), Error> {
    let refused = || {
        Error::HostKey(format!(
            "the server's {algorithm} signature does not verify"
        ))
    };
    let mut key = Reader::new(blob);
    if key.utf8()? != key_type_of(algorithm) {
        return Err(Error::HostKey(format!(
            "the server's host key is not an {algorithm} key"
        )));
    }
    let mut sig = Reader::new(signature);
    if sig.utf8()? != algorithm {
        return Err(Error::HostKey(format!(
            "the server's signature is not {algorithm}"
        )));
    }
    let body = sig.string()?;
    match algorithm {
        "ssh-ed25519" => UnparsedPublicKey::new(&signature::ED25519, key.string()?)
            .verify(message, body)
            .map_err(|_| refused()),
        "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" => {
            let (curve, width, alg) = if algorithm.ends_with("256") {
                ("nistp256", 32, &signature::ECDSA_P256_SHA256_FIXED)
            } else {
                ("nistp384", 48, &signature::ECDSA_P384_SHA384_FIXED)
            };
            if key.utf8()? != curve {
                return Err(Error::HostKey(format!(
                    "the server's key is not on {curve}"
                )));
            }
            UnparsedPublicKey::new(alg, key.string()?)
                .verify(message, &ecdsa_fixed(body, width)?)
                .map_err(|_| refused())
        }
        "rsa-sha2-256" | "rsa-sha2-512" => {
            let e = key.mpint()?;
            let n = key.mpint()?;
            let params = if algorithm.ends_with("256") {
                &signature::RSA_PKCS1_2048_8192_SHA256
            } else {
                &signature::RSA_PKCS1_2048_8192_SHA512
            };
            RsaPublicKeyComponents { n, e }
                .verify(params, message, body)
                .map_err(|_| refused())
        }
        _ => Err(Error::Negotiation(format!(
            "the host-key algorithm {algorithm} is not offered"
        ))),
    }
}
