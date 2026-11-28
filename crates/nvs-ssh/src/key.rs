//! A private key a sign-in signs with: read from an OpenSSH or PKCS#8 key file, held as a `ring`
//! key pair, and used for its SSH signature blob.
//!
//! **`ssh-key` parses and `ring` signs.** An OpenSSH key file is parsed by `ssh-key`, and
//! decrypted by it when a passphrase protects it (bcrypt-pbkdf). Its numbers then go into a `ring`
//! key pair, and every signature is made by `ring`. A PKCS#8 file is read by `ring` itself.
//!
//! **An RSA key needs two numbers its OpenSSH file does not have.** `ring` builds an RSA key from
//! `n`, `e`, `d`, `p`, `q`, `d mod (p-1)`, `d mod (q-1)` and `q⁻¹ mod p`, and an OpenSSH file has
//! `n`, `e`, `d`, `iqmp` (which is `q⁻¹ mod p`), `p` and `q`. [`modulo`] computes the other two
//! once, when the key loads, with the same steps for every key of a size, so its running time
//! does not depend on the key's bits. The `rsa` crate would do this, and is not used for
//! RUSTSEC-2023-0071.
//!
//! **An encrypted PKCS#8 file is not read.** Its PBES2 envelope would need a second crate family
//! (`pkcs5`, scrypt and AES-CBC) for a format `ssh-keygen -p -f <file>` turns into an encrypted
//! OpenSSH key, so [`PrivateKey::from_file`] says to run that.
//!
//! **What it spends:** one `ring` key pair and the public key blob per key, for as long as the
//! connection that signs with it.

use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::rsa;
use ring::signature::{self, EcdsaKeyPair, Ed25519KeyPair, KeyPair, RsaKeyPair};
use ssh_key::private::{EcdsaKeypair, KeypairData};

use crate::Error;
use crate::wire::Writer;

const OPENSSH_PEM: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
const PKCS8_PEM: &str = "-----BEGIN PRIVATE KEY-----";
const ENCRYPTED_PKCS8_PEM: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";

enum Pair {
    Ed25519(Ed25519KeyPair),
    /// The key pair, and the width of one coordinate in bytes.
    Ecdsa(EcdsaKeyPair, usize),
    Rsa(RsaKeyPair),
}

/// A private key, ready to sign.
pub struct PrivateKey {
    pair: Pair,
    blob: Vec<u8>,
}

impl std::fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PrivateKey")
            .field(&crate::fingerprint(&self.blob))
            .finish()
    }
}

fn refused(what: &str) -> impl Fn(ring::error::KeyRejected) -> Error + '_ {
    move |why| Error::Key(format!("{what} is not a key this client can use: {why}"))
}

impl PrivateKey {
    /// Reads a key file's text. `passphrase` decrypts an encrypted OpenSSH key; it is an error
    /// beside a key that is not encrypted, since it would never be used.
    pub fn from_file(text: &[u8], passphrase: Option<&[u8]>) -> Result<Self, Error> {
        let text = std::str::from_utf8(text)
            .map_err(|_| Error::Key("the key file is not text".into()))?
            .trim_start();
        if text.starts_with(OPENSSH_PEM) {
            Self::from_openssh(text, passphrase)
        } else if text.starts_with(PKCS8_PEM) {
            if passphrase.is_some() {
                return Err(unencrypted_with_passphrase());
            }
            Self::from_pkcs8(&pem_body(text, "PRIVATE KEY")?)
        } else if text.starts_with(ENCRYPTED_PKCS8_PEM) {
            Err(Error::Key(
                "an encrypted PKCS#8 key is not supported; `ssh-keygen -p -f <file>` rewrites it \
                 as an encrypted OpenSSH key"
                    .into(),
            ))
        } else {
            Err(Error::Key(
                "the key file is neither an OpenSSH nor a PKCS#8 private key".into(),
            ))
        }
    }

    fn from_openssh(text: &str, passphrase: Option<&[u8]>) -> Result<Self, Error> {
        let parsed = ssh_key::PrivateKey::from_openssh(text)
            .map_err(|e| Error::Key(format!("the OpenSSH key file does not parse: {e}")))?;
        let parsed = match (parsed.is_encrypted(), passphrase) {
            (true, Some(passphrase)) => parsed
                .decrypt(passphrase)
                .map_err(|_| Error::Key("the key's passphrase is wrong".into()))?,
            (true, None) => {
                return Err(Error::Key(
                    "the key file is encrypted, and no passphrase is set".into(),
                ));
            }
            (false, Some(_)) => return Err(unencrypted_with_passphrase()),
            (false, None) => parsed,
        };
        let rng = SystemRandom::new();
        match parsed.key_data() {
            KeypairData::Ed25519(pair) => {
                let ring = Ed25519KeyPair::from_seed_and_public_key(
                    pair.private.as_ref(),
                    pair.public.as_ref(),
                )
                .map_err(refused("the Ed25519 key"))?;
                Ok(Self::ed25519(ring))
            }
            KeypairData::Ecdsa(pair) => {
                let alg = match pair {
                    EcdsaKeypair::NistP256 { .. } => &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
                    EcdsaKeypair::NistP384 { .. } => &signature::ECDSA_P384_SHA384_FIXED_SIGNING,
                    EcdsaKeypair::NistP521 { .. } => {
                        return Err(Error::Key(
                            "an ECDSA key on P-521 is not supported; use Ed25519, P-256, P-384 \
                             or RSA"
                                .into(),
                        ));
                    }
                };
                let ring = EcdsaKeyPair::from_private_key_and_public_key(
                    alg,
                    pair.private_key_bytes(),
                    pair.public_key_bytes(),
                    &rng,
                )
                .map_err(refused("the ECDSA key"))?;
                Ok(Self::ecdsa(ring, alg))
            }
            KeypairData::Rsa(pair) => {
                let (p, q, d) = (
                    number(&pair.private.p)?,
                    number(&pair.private.q)?,
                    number(&pair.private.d)?,
                );
                let d_p = modulo(d, &minus_one(p)?);
                let d_q = modulo(d, &minus_one(q)?);
                let components = rsa::KeyPairComponents {
                    public_key: rsa::PublicKeyComponents {
                        n: number(&pair.public.n)?,
                        e: number(&pair.public.e)?,
                    },
                    d,
                    p,
                    q,
                    dP: d_p.as_slice(),
                    dQ: d_q.as_slice(),
                    qInv: number(&pair.private.iqmp)?,
                };
                let ring =
                    RsaKeyPair::from_components(&components).map_err(refused("the RSA key"))?;
                Ok(Self::rsa(ring))
            }
            _ => Err(Error::Key(
                "the key is not an Ed25519, ECDSA P-256 or P-384, or RSA key".into(),
            )),
        }
    }

    /// Reads a PKCS#8 DER key: Ed25519, ECDSA on P-256 or P-384, or RSA.
    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<Self, Error> {
        if let Ok(pair) = Ed25519KeyPair::from_pkcs8_maybe_unchecked(der) {
            return Ok(Self::ed25519(pair));
        }
        let rng = SystemRandom::new();
        for alg in [
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &signature::ECDSA_P384_SHA384_FIXED_SIGNING,
        ] {
            if let Ok(pair) = EcdsaKeyPair::from_pkcs8(alg, der, &rng) {
                return Ok(Self::ecdsa(pair, alg));
            }
        }
        RsaKeyPair::from_pkcs8(der)
            .map(Self::rsa)
            .map_err(refused("the PKCS#8 key"))
    }

    fn ed25519(pair: Ed25519KeyPair) -> Self {
        let mut w = Writer::new();
        w.string(b"ssh-ed25519").string(pair.public_key().as_ref());
        Self {
            blob: w.0,
            pair: Pair::Ed25519(pair),
        }
    }

    fn ecdsa(pair: EcdsaKeyPair, alg: &'static signature::EcdsaSigningAlgorithm) -> Self {
        let (name, curve, width) = if std::ptr::eq(alg, &signature::ECDSA_P384_SHA384_FIXED_SIGNING)
        {
            ("ecdsa-sha2-nistp384", "nistp384", 48)
        } else {
            ("ecdsa-sha2-nistp256", "nistp256", 32)
        };
        let mut w = Writer::new();
        w.string(name.as_bytes())
            .string(curve.as_bytes())
            .string(pair.public_key().as_ref());
        Self {
            blob: w.0,
            pair: Pair::Ecdsa(pair, width),
        }
    }

    fn rsa(pair: RsaKeyPair) -> Self {
        let public = rsa::PublicKeyComponents::<Vec<u8>>::from(pair.public());
        let mut w = Writer::new();
        w.string(b"ssh-rsa").mpint(&public.e).mpint(&public.n);
        Self {
            blob: w.0,
            pair: Pair::Rsa(pair),
        }
    }

    /// The public key in SSH wire form.
    pub fn blob(&self) -> &[u8] {
        &self.blob
    }

    /// The signature algorithms this key signs with, in the order a sign-in prefers them.
    pub fn algorithms(&self) -> &'static [&'static str] {
        match &self.pair {
            Pair::Ed25519(_) => &["ssh-ed25519"],
            Pair::Ecdsa(_, 48) => &["ecdsa-sha2-nistp384"],
            Pair::Ecdsa(..) => &["ecdsa-sha2-nistp256"],
            Pair::Rsa(_) => &["rsa-sha2-512", "rsa-sha2-256"],
        }
    }

    /// The signature blob of `message` under `algorithm`: its name, then the signature.
    pub(crate) fn sign(
        &self,
        algorithm: &str,
        message: &[u8],
        rng: &SystemRandom,
    ) -> Result<Vec<u8>, Error> {
        let body = match &self.pair {
            Pair::Ed25519(pair) => pair.sign(message).as_ref().to_vec(),
            Pair::Ecdsa(pair, width) => {
                let fixed = pair.sign(rng, message).map_err(|_| Error::Crypto)?;
                let (r, s) = fixed.as_ref().split_at(*width);
                let mut w = Writer::new();
                w.mpint(r).mpint(s);
                w.0
            }
            Pair::Rsa(pair) => {
                let padding: &dyn signature::RsaEncoding = if algorithm == "rsa-sha2-512" {
                    &signature::RSA_PKCS1_SHA512
                } else {
                    &signature::RSA_PKCS1_SHA256
                };
                let mut sig = vec![0; pair.public().modulus_len()];
                pair.sign(padding, rng, message, &mut sig)
                    .map_err(|_| Error::Crypto)?;
                sig
            }
        };
        let mut w = Writer::new();
        w.string(algorithm.as_bytes()).string(&body);
        Ok(w.0)
    }
}

/// An RSA key number's digits, with no leading zero.
fn number(m: &ssh_key::Mpint) -> Result<&[u8], Error> {
    m.as_positive_bytes()
        .ok_or_else(|| Error::Key("an RSA key number is negative".into()))
}

fn unencrypted_with_passphrase() -> Error {
    Error::Key("the key file is not encrypted, so it takes no passphrase".into())
}

/// The DER bytes between a PEM file's `BEGIN` and `END` lines for `label`.
fn pem_body(text: &str, label: &str) -> Result<Vec<u8>, Error> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let body = text
        .split_once(&begin)
        .and_then(|(_, rest)| rest.split_once(&end))
        .map(|(body, _)| body)
        .ok_or_else(|| Error::Key(format!("the key file has no `{end}` line")))?;
    let joined: String = body.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD
        .decode(joined)
        .map_err(|_| Error::Key("the key file's body is not base64".into()))
}

/// `prime - 1`. A prime factor of an RSA key is odd, so only its last byte changes.
fn minus_one(prime: &[u8]) -> Result<Vec<u8>, Error> {
    match prime.last() {
        Some(&last) if last & 1 == 1 => {
            let mut out = prime.to_vec();
            if let Some(byte) = out.last_mut() {
                *byte = last - 1;
            }
            Ok(out)
        }
        _ => Err(Error::Key("an RSA key's prime factor is even".into())),
    }
}

/// `x mod m` for big-endian unsigned numbers, `m` not zero, as big-endian bytes with no leading
/// zero. It shifts `x` in one bit at a time and subtracts `m` whenever the remainder reaches it,
/// choosing the result with a mask and not a branch, so the steps depend only on the sizes.
fn modulo(x: &[u8], m: &[u8]) -> Vec<u8> {
    let limbs = |bytes: &[u8]| -> Vec<u64> {
        bytes
            .rchunks(8)
            .map(|chunk| chunk.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b)))
            .collect()
    };
    let m = limbs(m);
    let width = m.len() + 1;
    let mut r = vec![0u64; width];
    let mut t = vec![0u64; width];
    for byte in x {
        for shift in (0..8).rev() {
            let mut carry = u64::from((byte >> shift) & 1);
            for limb in &mut r {
                let next = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = next;
            }
            let mut borrow = 0u64;
            for (i, out) in t.iter_mut().enumerate() {
                let (a, b1) = r[i].overflowing_sub(m.get(i).copied().unwrap_or(0));
                let (a, b2) = a.overflowing_sub(borrow);
                *out = a;
                borrow = u64::from(b1 | b2);
            }
            // No borrow means r >= m, and the mask is all ones: take r - m.
            let mask = borrow.wrapping_sub(1);
            for (limb, sub) in r.iter_mut().zip(&t) {
                *limb = (sub & mask) | (*limb & !mask);
            }
        }
    }
    let bytes: Vec<u8> = r.iter().rev().flat_map(|l| l.to_be_bytes()).collect();
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    bytes[start..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::{minus_one, modulo};

    fn be(value: u128) -> Vec<u8> {
        let bytes = value.to_be_bytes();
        let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
        bytes[start..].to_vec()
    }

    #[test]
    fn modulo_agrees_with_machine_arithmetic() {
        let cases: [(u128, u128); 6] = [
            (0, 7),
            (6, 7),
            (7, 7),
            (u128::MAX, 0xffff_ffff_ffff_ffc5),
            (
                0x1234_5678_9abc_def0_1122_3344_5566_7788,
                0x1_0000_0000_0000_0001,
            ),
            (0xdead_beef_0000_0001, 0xffff_ffff_ffff_ffff_ffff),
        ];
        for (x, m) in cases {
            assert_eq!(modulo(&be(x), &be(m)), be(x % m), "{x} mod {m}");
        }
    }

    #[test]
    fn minus_one_takes_an_odd_prime_down_and_refuses_an_even_one() {
        assert_eq!(minus_one(&[1, 0, 7]).unwrap(), [1, 0, 6]);
        assert!(minus_one(&[1, 0, 8]).is_err());
    }
}
