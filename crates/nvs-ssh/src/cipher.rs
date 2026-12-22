//! The binary packet protocol of RFC 4253 § 6 under each of the three ciphers this crate
//! offers, and under none, which is how every connection starts.
//!
//! Every cipher is an AEAD, so no MAC is ever computed:
//!
//! - `chacha20-poly1305@openssh.com` (OpenSSH's `PROTOCOL.chacha20poly1305`) encrypts the
//!   length with its own key, so a reader decrypts four bytes before it knows the size.
//!   `ring::aead::chacha20_poly1305_openssh` is that construction.
//! - `aes128-gcm@openssh.com` and `aes256-gcm@openssh.com` (RFC 5647) send the length in the
//!   clear as the additional data, with a 12-byte nonce whose last 8 bytes count packets.
//!
//! A packet's length is judged against [`MAX_PACKET`] as soon as its first four bytes are read,
//! before any buffer for it is made.

use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey, chacha20_poly1305_openssh as openssh};
use ring::rand::{SecureRandom, SystemRandom};

use crate::{Error, MAX_PACKET};

/// The ciphers this crate offers, in the order it offers them.
pub const CIPHERS: [&str; 3] = [
    "chacha20-poly1305@openssh.com",
    "aes256-gcm@openssh.com",
    "aes128-gcm@openssh.com",
];

/// One negotiated cipher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cipher {
    ChaCha,
    Aes256Gcm,
    Aes128Gcm,
}

impl Cipher {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "chacha20-poly1305@openssh.com" => Some(Self::ChaCha),
            "aes256-gcm@openssh.com" => Some(Self::Aes256Gcm),
            "aes128-gcm@openssh.com" => Some(Self::Aes128Gcm),
            _ => None,
        }
    }

    pub(crate) fn key_len(self) -> usize {
        match self {
            Self::ChaCha => openssh::KEY_LEN,
            Self::Aes256Gcm => 32,
            Self::Aes128Gcm => 16,
        }
    }

    pub(crate) fn iv_len(self) -> usize {
        match self {
            Self::ChaCha => 0,
            Self::Aes256Gcm | Self::Aes128Gcm => aead::NONCE_LEN,
        }
    }

    fn gcm_key(self, key: &[u8]) -> Result<Box<LessSafeKey>, Error> {
        let algorithm = if self == Self::Aes256Gcm {
            &aead::AES_256_GCM
        } else {
            &aead::AES_128_GCM
        };
        let key = UnboundKey::new(algorithm, key).map_err(|_| Error::Crypto)?;
        Ok(Box::new(LessSafeKey::new(key)))
    }
}

const TAG_LEN: usize = 16;

/// The cipher state of the sending direction.
pub(crate) enum Sealer {
    Clear,
    ChaCha(Box<openssh::SealingKey>),
    Gcm(Box<LessSafeKey>, [u8; aead::NONCE_LEN]),
}

/// The cipher state of the receiving direction.
pub(crate) enum Opener {
    Clear,
    ChaCha(Box<openssh::OpeningKey>),
    Gcm(Box<LessSafeKey>, [u8; aead::NONCE_LEN]),
}

fn chacha_key(key: &[u8]) -> Result<&[u8; openssh::KEY_LEN], Error> {
    key.try_into().map_err(|_| Error::Crypto)
}

fn gcm_iv(iv: &[u8]) -> Result<[u8; aead::NONCE_LEN], Error> {
    iv.try_into().map_err(|_| Error::Crypto)
}

/// RFC 5647 § 7.1: the last 8 bytes of the nonce count packets, and wrap.
fn next_nonce(iv: &mut [u8; aead::NONCE_LEN]) {
    let mut counter = [0; 8];
    counter.copy_from_slice(&iv[4..]);
    iv[4..].copy_from_slice(&u64::from_be_bytes(counter).wrapping_add(1).to_be_bytes());
}

impl Sealer {
    pub(crate) fn new(cipher: Cipher, key: &[u8], iv: &[u8]) -> Result<Self, Error> {
        Ok(match cipher {
            Cipher::ChaCha => Self::ChaCha(Box::new(openssh::SealingKey::new(chacha_key(key)?))),
            Cipher::Aes256Gcm | Cipher::Aes128Gcm => Self::Gcm(cipher.gcm_key(key)?, gcm_iv(iv)?),
        })
    }

    /// Appends one packet that carries `payload` to `out`.
    pub(crate) fn seal(
        &mut self,
        seq: u32,
        payload: &[u8],
        rng: &SystemRandom,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        // The length field counts towards the block alignment of a clear packet only. Under an
        // AEAD it is additional data, outside the encrypted blocks, so OpenSSH aligns the rest
        // alone: 8 bytes for ChaCha20-Poly1305 and 16 for AES-GCM.
        let (block, counted) = match self {
            Self::Gcm(..) => (16, 1 + payload.len()),
            Self::ChaCha(_) => (8, 1 + payload.len()),
            Self::Clear => (8, 4 + 1 + payload.len()),
        };
        let mut padding = block - counted % block;
        if padding < 4 {
            padding += block;
        }
        let length = 1 + payload.len() + padding;
        if length > MAX_PACKET {
            return Err(Error::PacketTooLarge(length));
        }
        let start = out.len();
        out.extend_from_slice(
            &u32::try_from(length)
                .map_err(|_| Error::Crypto)?
                .to_be_bytes(),
        );
        out.push(u8::try_from(padding).map_err(|_| Error::Crypto)?);
        out.extend_from_slice(payload);
        let pad_start = out.len();
        out.resize(pad_start + padding, 0);
        rng.fill(&mut out[pad_start..]).map_err(|_| Error::Crypto)?;
        match self {
            Self::Clear => {}
            Self::ChaCha(key) => {
                let mut tag = [0; TAG_LEN];
                key.seal_in_place(seq, &mut out[start..], &mut tag);
                out.extend_from_slice(&tag);
            }
            Self::Gcm(key, iv) => {
                let (head, body) = out[start..].split_at_mut(4);
                let tag = key
                    .seal_in_place_separate_tag(
                        Nonce::assume_unique_for_key(*iv),
                        Aad::from(&*head),
                        body,
                    )
                    .map_err(|_| Error::Crypto)?;
                out.extend_from_slice(tag.as_ref());
                next_nonce(iv);
            }
        }
        Ok(())
    }
}

/// The payload of a decrypted packet body: its padding length, the payload, the padding.
///
/// A payload starts with its message number, so it is never empty, and every reader of one takes
/// its first byte without a check. A packet of padding alone is refused here, for every cipher.
fn payload_of(body: &[u8]) -> Result<Vec<u8>, Error> {
    let padding = usize::from(*body.first().ok_or_else(|| bad("an empty packet"))?);
    if padding < 4 || padding + 1 > body.len() {
        return Err(bad("a packet's padding length does not fit the packet"));
    }
    if padding + 1 == body.len() {
        return Err(bad("a packet has no message"));
    }
    Ok(body[1..body.len() - padding].to_vec())
}

fn bad(what: &str) -> Error {
    Error::Protocol(what.into())
}

/// The packet length, judged before anything else is read.
fn judged_length(raw: [u8; 4], block: usize, counts_length: bool) -> Result<usize, Error> {
    let length = u32::from_be_bytes(raw) as usize;
    if length > MAX_PACKET {
        return Err(Error::PacketTooLarge(length));
    }
    let counted = if counts_length { length + 4 } else { length };
    if length < 5 || counted % block != 0 {
        return Err(bad(
            "a packet's length is not a whole number of cipher blocks",
        ));
    }
    Ok(length)
}

impl Opener {
    pub(crate) fn new(cipher: Cipher, key: &[u8], iv: &[u8]) -> Result<Self, Error> {
        Ok(match cipher {
            Cipher::ChaCha => Self::ChaCha(Box::new(openssh::OpeningKey::new(chacha_key(key)?))),
            Cipher::Aes256Gcm | Cipher::Aes128Gcm => Self::Gcm(cipher.gcm_key(key)?, gcm_iv(iv)?),
        })
    }

    /// Reads one packet from the front of `input`: its payload and how many bytes it took,
    /// or `None` when `input` does not yet hold the whole packet.
    pub(crate) fn open(
        &mut self,
        seq: u32,
        input: &[u8],
    ) -> Result<Option<(Vec<u8>, usize)>, Error> {
        let Some(head) = input.first_chunk::<4>() else {
            return Ok(None);
        };
        match self {
            Self::Clear => {
                let length = judged_length(*head, 8, true)?;
                let Some(body) = input.get(4..4 + length) else {
                    return Ok(None);
                };
                Ok(Some((payload_of(body)?, 4 + length)))
            }
            Self::ChaCha(key) => {
                let length = judged_length(key.decrypt_packet_length(seq, *head), 8, false)?;
                let total = 4 + length + TAG_LEN;
                if input.len() < total {
                    return Ok(None);
                }
                let mut packet = input[..4 + length].to_vec();
                let tag: &[u8; TAG_LEN] = input[4 + length..total]
                    .try_into()
                    .map_err(|_| Error::Crypto)?;
                let body = key
                    .open_in_place(seq, &mut packet, tag)
                    .map_err(|_| Error::Mac)?;
                Ok(Some((payload_of(body)?, total)))
            }
            Self::Gcm(key, iv) => {
                let length = judged_length(*head, 16, false)?;
                let total = 4 + length + TAG_LEN;
                if input.len() < total {
                    return Ok(None);
                }
                let mut sealed = input[4..total].to_vec();
                let body = key
                    .open_in_place(
                        Nonce::assume_unique_for_key(*iv),
                        Aad::from(head),
                        &mut sealed,
                    )
                    .map_err(|_| Error::Mac)?;
                let payload = payload_of(body)?;
                next_nonce(iv);
                Ok(Some((payload, total)))
            }
        }
    }
}
