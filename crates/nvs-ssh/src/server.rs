//! The server side of the transport, for tests only (the `test-server` feature).
//!
//! It runs the same state machine as the client, from the other side: it sends its `KEXINIT`
//! as soon as the client's version line arrives, answers `ECDH_INIT` with its host key and a
//! signature of the exchange hash, and can be told to leave out strict key exchange or any
//! algorithm, so a test reaches every branch of the client's negotiation.

use ring::rand::SystemRandom;
use ring::rsa;
use ring::signature::{self, EcdsaKeyPair, Ed25519KeyPair, KeyPair, RsaKeyPair};

use crate::Error;
use crate::cipher::CIPHERS;
use crate::hostkey::{HOST_KEY_ALGORITHMS, key_type_of};
use crate::kex::{KEY_EXCHANGES, Offer, STRICT_SERVER};
use crate::transport::{Config, Role, Transport};
use crate::wire::Writer;

enum Pair {
    Ed25519(Ed25519KeyPair),
    Ecdsa(EcdsaKeyPair, usize),
    Rsa(RsaKeyPair),
}

/// A host key the test server signs with.
pub struct HostKey {
    pair: Pair,
    blob: Vec<u8>,
}

impl std::fmt::Debug for HostKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HostKey")
            .field(&crate::fingerprint(&self.blob))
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

fn rejected<E>(_: E) -> Error {
    Error::Crypto
}

impl HostKey {
    /// A new random Ed25519 key.
    pub fn ed25519() -> Result<Self, Error> {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(rejected)?;
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(rejected)?;
        let mut w = Writer::new();
        w.string(b"ssh-ed25519").string(pair.public_key().as_ref());
        Ok(Self {
            blob: w.0,
            pair: Pair::Ed25519(pair),
        })
    }

    /// A new random ECDSA key on P-256, or on P-384 when `p384`.
    pub fn ecdsa(p384: bool) -> Result<Self, Error> {
        let (alg, curve, width) = if p384 {
            (&signature::ECDSA_P384_SHA384_FIXED_SIGNING, "nistp384", 48)
        } else {
            (&signature::ECDSA_P256_SHA256_FIXED_SIGNING, "nistp256", 32)
        };
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(alg, &rng).map_err(rejected)?;
        let pair = EcdsaKeyPair::from_pkcs8(alg, pkcs8.as_ref(), &rng).map_err(rejected)?;
        let mut w = Writer::new();
        w.string(format!("ecdsa-sha2-{curve}").as_bytes())
            .string(curve.as_bytes());
        w.string(pair.public_key().as_ref());
        Ok(Self {
            blob: w.0,
            pair: Pair::Ecdsa(pair, width),
        })
    }

    /// An RSA key from its PKCS#8 DER form. `ring` cannot make an RSA key, so a test reads a
    /// fixed one.
    pub fn rsa(pkcs8: &[u8]) -> Result<Self, Error> {
        let pair = RsaKeyPair::from_pkcs8(pkcs8).map_err(rejected)?;
        let public = rsa::PublicKeyComponents::<Vec<u8>>::from(pair.public());
        let mut w = Writer::new();
        w.string(b"ssh-rsa").mpint(&public.e).mpint(&public.n);
        Ok(Self {
            blob: w.0,
            pair: Pair::Rsa(pair),
        })
    }

    /// The public key in SSH wire form, as the server sends it.
    pub fn blob(&self) -> &[u8] {
        &self.blob
    }

    fn key_type(&self) -> &str {
        crate::hostkey::blob_type(&self.blob).unwrap_or("")
    }

    /// The signature blob of `message` under `algorithm`.
    pub(crate) fn sign(
        &self,
        algorithm: &str,
        message: &[u8],
        rng: &SystemRandom,
    ) -> Result<Vec<u8>, Error> {
        let body = match &self.pair {
            Pair::Ed25519(pair) => pair.sign(message).as_ref().to_vec(),
            Pair::Ecdsa(pair, width) => {
                let fixed = pair.sign(rng, message).map_err(rejected)?;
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
                    .map_err(rejected)?;
                sig
            }
        };
        let mut w = Writer::new();
        w.string(algorithm.as_bytes()).string(&body);
        Ok(w.0)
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
