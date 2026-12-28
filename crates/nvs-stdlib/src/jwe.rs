//! `Core\Jwe` — `rule:security/protocol-roster`'s JWE entry: compact JWE with
//! `A256GCM` alone, assembled out of [`crate::crypto`]'s primitives and holding
//! none of its own.
//!
//! `rule:security/jwe-compact-subset` is the rule and states the subset. What
//! belongs here is why a token's key arrives as a named constructor rather than
//! as a value, what the header is allowed to carry, and what a decryption
//! spends.
//!
//! # The static that built the key picks the algorithm
//!
//! `rule:security/algorithm-comes-from-the-key` applied to encryption. There is
//! no `alg` parameter and no inference from a value's type: [`KEY`]'s four
//! statics are the whole choice, and each one *is* an algorithm —
//! `Jwe\Key::shared` is `dir`, `Jwe\Key::password` is `PBES2-HS256+A128KW`, and
//! `Jwe\Key::recipient` and `Jwe\Key::own` are `ECDH-ES` with direct agreement,
//! no key wrap and empty `apu` and `apv`. So the header's `alg` is read only to
//! be **compared** with what the caller already named, exactly as
//! [`crate::jwt`]'s is, and a string out of a token reaches no `match` in this
//! module at all.
//!
//! A named constructor rather than a union parameter, which is the one design
//! question this class had: a union carries no `rule:security/unclassified-parameter-refuses-tainted`
//! classification, so a `secret bytes|Crypto\PublicKey|secret string` parameter
//! would refuse every `tainted` argument — and a password is tainted whether it
//! came off a form or out of `Core\Cli::askSecret`. `Core\Crypto::deriveKey`'s
//! whole-parameter `secret string` takes that same value today, which is what
//! [`KEY`]'s `password` static mirrors.
//!
//! # `Jwe\Key` is material and nothing else
//!
//! An instance holds which static built it, the octets that static was given,
//! and — for the two agreement kinds — the `Crypto\KeyKind` those octets were
//! read as. There is **no accessor**: a key goes in and a token comes out, so
//! the object is a way of naming an algorithm rather than a way of carrying a
//! secret around. That is the same shape `Core\Csrf` has, and it is why a
//! `secret bytes` may be stored in a slot at all — nothing is registered that
//! could read it back out.
//!
//! The stored material is the *same* material `Core\Crypto\PublicKey` and
//! `Core\Crypto\KeyPair` hold — an SPKI and a PKCS#8 — copied out of the key
//! the caller passed rather than reparsed into some second representation, so a
//! key validated at `Core\Crypto\PublicKey::read` is never less validated here.
//!
//! # The protected header is an allow-list, read after a length cap
//!
//! [`ALLOWED`] is every member a token may carry, and anything else is a
//! refusal — an unknown member in a ciphertext header is an extension this
//! class does not implement or an attack, with no third reading. `zip` is a
//! decompression bomb (`rule:core-classes/decompression-bound`), `jku`, `x5u`
//! and `x5c` are fetches the token is talking the program into, and `crit` and
//! a `jwk` other than `epk` ask the verifier to act on what the token brought.
//! The encoded header is capped at [`MAX_HEADER`] characters before anything
//! parses it.
//!
//! `p2s` and `p2c` are attacker-supplied and are held to
//! `Core\Crypto::deriveKey`'s own bounds — [`crypto::MIN_ITERATIONS`],
//! [`crypto::MAX_ITERATIONS`] and [`crypto::MIN_SALT_LEN`] — checked before the
//! first HMAC. Without the ceiling one token buys unbounded CPU on the request
//! path, and the ring rule below is the same bound one layer up.
//!
//! # What it spends
//!
//! Per call: one buffer for the payload and one for the token in `encrypt`, and
//! one for the decoded ciphertext and one for the payload in `decrypt`. Each is
//! asked of `nvs_runtime::affordable` before it is made. A few hundred octets of
//! cipher or curve state are on the stack. A `Jwe\Key` holds one copy of its
//! material for as long as the program holds the object — 32 octets for a
//! shared key, a password's length, and a little under a hundred octets for
//! either curve's key. Nothing is held between calls, so it is O(in-flight).
//!
//! A `dir` decryption is one AES-GCM open per ring entry. An `ECDH-ES` one is
//! one agreement and one SHA-256 per entry. A PBES2 one is a full PBKDF2, which
//! is why a ring carrying a password key carries exactly one key: a ring an
//! attacker can lengthen is the iteration ceiling defeated by multiplying it.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, Nonce, Payload};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;

use nvs_runtime::{Fault, NvsStr, Tag, ThrownClass, Value};

use crate::crypto::{self, KeyFormat, KeyKind, PrivateKey, PublicKey};
use crate::registry::{
    ClassDoc, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// [`crate::fuzz`]'s door to the private reader of this module.
#[path = "fuzz/jwe.rs"]
pub(crate) mod fuzz_door;

/// `Core\Jwe`'s fully-qualified name.
const NAME: &str = r"Core\Jwe";

/// `Core\Jwe\Key`, the class the four named constructors answer.
pub(crate) const KEY_NAME: &str = r"Core\Jwe\Key";

/// The one content-encryption algorithm, in both directions.
const ENC: &str = "A256GCM";

/// `Jwe\Key::shared`'s algorithm: the key is the content-encryption key.
const DIR: &str = "dir";

/// `Jwe\Key::password`'s algorithm: PBKDF2-HMAC-SHA256 down to a 128-bit
/// key-encryption key, and AES Key Wrap over the drawn content key.
const PBES2: &str = "PBES2-HS256+A128KW";

/// `Jwe\Key::recipient`'s and `Jwe\Key::own`'s algorithm: the agreed secret
/// *is* the content-encryption key, through the Concat KDF and no key wrap.
const ECDH_ES: &str = "ECDH-ES";

/// Which static built a key, in [`KEY`]'s first slot.
const USE_SHARED: i64 = 0;
const USE_PASSWORD: i64 = 1;
const USE_RECIPIENT: i64 = 2;
const USE_OWN: i64 = 3;

/// The slot holding one of the four constants above.
const USE_SLOT: usize = 0;

/// The slot holding the octets the static was given: a key, a password, an
/// SPKI or a PKCS#8.
const MATERIAL_SLOT: usize = 1;

/// The slot holding the `Crypto\KeyKind` tag the two agreement kinds were read
/// as, and [`NO_KIND`] for the two that have no key kind at all.
const KIND_SLOT: usize = 2;

/// What [`KIND_SLOT`] holds for a shared key and for a password, neither of
/// which is a key of a *kind* — no `Crypto\KeyKind` case is negative, so this
/// names no case rather than naming the wrong one.
const NO_KIND: i64 = -1;

/// How long an encoded protected header may be before it is parsed, in
/// characters.
///
/// The widest header this class writes is `ECDH-ES` over P-256, whose `epk`
/// carries two base64url coordinates: a little over 150 characters encoded.
/// The margin above that is for a `kid`, a `typ` and a `cty` another
/// implementation wrote, and the cap is what stops a token from being a parse
/// of arbitrary size before a single check has run.
const MAX_HEADER: usize = 4096;

/// Every protected-header member a token may carry —
/// `rule:security/jwe-compact-subset`'s allow-list, and the whole of it.
///
/// Sorted, because that is the order they are written in and the order a reader
/// compares against the rule.
const ALLOWED: &[&str] = &["alg", "cty", "enc", "epk", "kid", "p2c", "p2s", "typ"];

/// AES-GCM's authentication tag, which compact serialization carries as its own
/// segment rather than after the ciphertext.
const TAG_LEN: usize = 16;

/// The PBES2 salt input this class draws, in octets.
///
/// [`crypto::MIN_SALT_LEN`] is the floor both halves are held to, and `encrypt`
/// draws exactly it: a longer salt buys nothing against an attacker who has the
/// token, since the salt is in the header either way.
const P2S_LEN: usize = crypto::MIN_SALT_LEN;

/// The iteration count this class writes: OWASP's number for PBKDF2 with
/// HMAC-SHA256 (`rule:security/jwe-compact-subset`).
///
/// Whoever has the token can guess the password offline, and this count is the
/// whole cost of one guess. It is above the floor [`content_key`] reads down to,
/// because another implementation may write fewer. It spends about 40 ms of one
/// core per seal and per open. A program that opens many tokens derives its key
/// once with `Core\Crypto::deriveKey` and seals under `Jwe\Key::shared`.
const P2C: u32 = 600_000;

/// `Core\Jwe\Key`'s element type, for the ring `decrypt` takes.
const KEY_TY: CoreTy = CoreTy::Instance(KEY_NAME);

/// `rule:security/jwe-compact-subset`'s two members.
///
/// The roster's encryption entry, beside `Core\Jwt` because the two read one
/// wire format from opposite ends: a JWS proves who wrote a payload and this
/// hides one. `rule:security/jwe-compact-subset` is the subset — compact
/// serialization, `A256GCM` and nothing else — and [`crate::jwe`]'s own
/// module doc is the home of why the key arrives as a named constructor,
/// what the protected header is allowed to carry, and why a ring holding a
/// password holds exactly one key.
// rank: 1000
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "encrypt",
            names: &["payload", "key"],
            // The payload is contagious — the token is made of it — and the key
            // is an object, which carries no qualifier for a row to classify.
            params: &[CoreTy::Text(Qual::Contagious), KEY_TY],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_jwe_encrypt",
            doc: Some(&ENCRYPT_DOC),
        },
        CoreMethod {
            name: "decrypt",
            names: &["token", "keys"],
            // The token is neutral on the way in because the payload is `tainted`
            // on the way out whatever it was: contagion has nothing left to carry,
            // and a contagious row would only refuse the token a request handed in
            // — `admits_tainted_argument` takes a `tainted` argument at such a row
            // only where the qualifier has somewhere new to go.
            // `Core\Jwt::verify` reads the same way for the same reason.
            params: &[CoreTy::Text(Qual::Neutral), CoreTy::Array(&KEY_TY)],
            defaults: &[],
            // `rule:security/verification-does-not-launder`: decrypting proves
            // who wrote the payload and never that it is safe for a sink.
            return_ty: CoreTy::TaintedStr,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwe_decrypt",
            doc: Some(&DECRYPT_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Jwe`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Encrypts a text into a JWE token that only the holder of the right key can read. \
            `encrypt` writes the token and `decrypt` reads the text back. The key is a \
            `Jwe\\Key`, and the method that made the key chooses the algorithm.",
};

/// `Core\Jwe::encrypt`'s reference card — `rule:core-api/reference-card`.
const ENCRYPT_DOC: MethodDoc = MethodDoc {
    short: "Encrypts `$payload` with `$key` and returns a compact JWE token. The content is \
            encrypted with `A256GCM`. The method that made `$key` sets the key algorithm.",
    params: &[
        ParamDoc {
            name: "payload",
            desc: "The text to encrypt. `decrypt` returns exactly this text, as a `tainted` \
                   value.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "The key, made by one of the four static methods of `Jwe\\Key`. That method \
                   also sets `alg`. A key made by `Jwe\\Key::own` encrypts to its own public key.",
            shape: &[],
        },
    ],
    ret: "Five base64url parts without padding, joined by dots. They are the protected header, \
          the encrypted key, the 12-byte IV, the ciphertext and the 16-byte tag. The encrypted \
          key is empty for `dir` and `ECDH-ES`. Each call uses a new IV, so the token is \
          different every time.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "The public key or key pair in `$key` has a point that gives no usable \
                   shared secret.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "This process does not have enough memory for a buffer the size of the \
                   token.",
        },
    ],
};

/// `Core\Jwe::decrypt`'s reference card — `rule:core-api/reference-card`.
const DECRYPT_DOC: MethodDoc = MethodDoc {
    short: "Decrypts `$token` with each key in `$keys`, in order, and returns the payload. If no \
            key works, it throws an error. The result is **`tainted`**. Decrypting proves who \
            wrote the payload, but not that its content is safe to use.",
    params: &[
        ParamDoc {
            name: "token",
            desc: "The token text, as it arrived. A `tainted` value is allowed here, because \
                   tokens usually come from outside.",
            shape: &[],
        },
        ParamDoc {
            name: "keys",
            desc: "The keys to try, in order. A token encrypted with any of these keys can be \
                   decrypted. A key made by `Jwe\\Key::password` must be the only key, because \
                   each try is slow. A key made by `Jwe\\Key::recipient` is a public key and \
                   decrypts nothing.",
            shape: &[],
        },
    ],
    ret: "The payload, exactly as it was encrypted, as a `tainted string`.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`$keys` is empty, or it contains a `Jwe\\Key::recipient` key, or it contains \
                   a `Jwe\\Key::password` key together with other keys.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "No key in `$keys` can decrypt `$token`. The token may not have five parts, \
                   or its header has fields this class does not read. Its `alg` may not match \
                   `$keys`, or the token was changed. All cases have the same message, so an \
                   attacker cannot learn which check failed.",
        },
        ErrorDoc {
            error: "ParseError",
            desc: "The token was decrypted, but its payload is not valid UTF-8 text.",
        },
    ],
};

/// `rule:security/jwe-compact-subset`'s named constructors — one per
/// key-management algorithm, and nothing to read a key back out with.
///
/// That constructor itself: four statics, no accessor and no way back out,
/// which is what makes the key-management algorithm a name the caller wrote
/// rather than an inference off a value's type
/// (`rule:security/algorithm-comes-from-the-key`). Registered beside its own
/// class for `Core\Crypto\PublicKey`'s reason — it is the value the class
/// above takes and nothing else produces one.
// rank: 1010
pub(crate) const KEY: CoreClass = CoreClass {
    properties: &[],
    name: KEY_NAME,
    doc: Some(&KEY_CARD),
    methods: &[
        CoreMethod {
            name: "shared",
            names: &["key"],
            // A key, so it refuses `tainted` as every key does
            // (`crate::keyring::KEY`).
            params: &[crate::keyring::KEY],
            defaults: &[],
            return_ty: CoreTy::Instance(KEY_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwe_key_shared",
            doc: Some(&KEY_SHARED_DOC),
        },
        CoreMethod {
            name: "password",
            names: &["password"],
            // `secret string` because that is what a password *is*, and the one
            // spelling that admits `Core\Cli::askSecret`'s `secret tainted string`
            // — which is the whole reason this class is four statics rather
            // than one union parameter.
            params: &[CoreTy::SecretText(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Instance(KEY_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwe_key_password",
            doc: Some(&KEY_PASSWORD_DOC),
        },
        CoreMethod {
            name: "recipient",
            names: &["key"],
            params: &[CoreTy::Instance(crypto::PUBLIC_KEY_NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(KEY_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwe_key_recipient",
            doc: Some(&KEY_RECIPIENT_DOC),
        },
        CoreMethod {
            name: "own",
            names: &["key"],
            params: &[CoreTy::Instance(crypto::KEY_PAIR_NAME)],
            defaults: &[],
            return_ty: CoreTy::Instance(KEY_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwe_key_own",
            doc: Some(&KEY_OWN_DOC),
        },
    ],
    instance: &[],
    slots: &["use", "material", "kind"],
    constants: &[],
};

/// `Core\Jwe\Key`'s class card — `rule:core-api/reference-card`.
const KEY_CARD: ClassDoc = ClassDoc {
    short: "The key for `Core\\Jwe`. Each static method makes one kind of key: `shared` from 32 \
            secret bytes, `password` from a password, `recipient` from another party's public \
            key, and `own` from your own key pair. You cannot read the key back out.",
};

/// `Core\Jwe\Key::shared`'s reference card — `rule:core-api/reference-card`.
const KEY_SHARED_DOC: MethodDoc = MethodDoc {
    short: "Makes a key for `dir`. The shared key itself encrypts the content. No other key is \
            derived or wrapped.",
    params: &[ParamDoc {
        name: "key",
        desc: "32 bytes that both sides already have. `Core\\Crypto::generateKey()` returns \
               such a key.",
        shape: &[],
    }],
    ret: "A key for which `encrypt` writes `\"alg\":\"dir\"`. With this key, `decrypt` accepts \
          only that `alg`.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`$key` is not 32 bytes long, so it is not a valid key.",
    }],
};

/// `Core\Jwe\Key::password`'s reference card — `rule:core-api/reference-card`.
const KEY_PASSWORD_DOC: MethodDoc = MethodDoc {
    short: "Makes a key from a person's password, to encrypt and decrypt tokens. The algorithm \
            is `PBES2-HS256+A128KW`. For each token, `encrypt` makes a new random key and encrypts the data with it. The key \
            from the password encrypts that random key.",
    params: &[ParamDoc {
        name: "password",
        desc: "The password, of any length. It can come from `Core\\Cli::askSecret` or a form \
               field. This method is not for storing the password of a user account. Use \
               `Core\\Password` for that.",
        shape: &[],
    }],
    ret: "The key from the password, for `encrypt` and `decrypt`. The random key is never \
          returned. Each call to `encrypt` calculates the key with 600,000 rounds of PBKDF2, \
          which takes about 40 milliseconds. PBKDF2 is a slow function that makes a password \
          harder to guess. The number of rounds and the salt (random bytes) are in the token's \
          header, so the other side can calculate the same key from the password.",
    errors: &[],
};

/// `Core\Jwe\Key::recipient`'s reference card — `rule:core-api/reference-card`.
const KEY_RECIPIENT_DOC: MethodDoc = MethodDoc {
    short: "Makes a key for sending with `ECDH-ES`. It is the public key of the other party. Only \
            that party's key pair can decrypt the token.",
    params: &[ParamDoc {
        name: "key",
        desc: "A `P256` or `X25519` public key, already validated by \
               `Core\\Crypto\\PublicKey::read`.",
        shape: &[],
    }],
    ret: "A key for `encrypt`. Each call makes a new temporary key pair and writes its public \
          key into the header as `epk`. This key cannot decrypt, because it is a public key.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`$key` is an `Ed25519` or RSA key. Neither can be used for key agreement.",
    }],
};

/// `Core\Jwe\Key::own`'s reference card — `rule:core-api/reference-card`.
const KEY_OWN_DOC: MethodDoc = MethodDoc {
    short: "Makes a key for receiving with `ECDH-ES`. It is your program's own key pair. It \
            decrypts tokens that other parties encrypted to its public key.",
    params: &[ParamDoc {
        name: "key",
        desc: "A `P256` or `X25519` key pair, read with `Core\\Crypto\\KeyPair::read`.",
        shape: &[],
    }],
    ret: "A key that `decrypt` uses with the `epk` of the token. With this key, `encrypt` \
          encrypts to the pair's own public key.",
    errors: &[ErrorDoc {
        error: "LogicError",
        desc: "`$key` is an `Ed25519` or RSA pair. Neither can be used for key agreement.",
    }],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_jwe_encrypt" => return Some(nvs_core_jwe_encrypt::entry()),
        "nvs_core_jwe_decrypt" => return Some(nvs_core_jwe_decrypt::entry()),
        "nvs_core_jwe_key_shared" => nvs_core_jwe_key_shared::ENTRY,
        "nvs_core_jwe_key_password" => nvs_core_jwe_key_password::ENTRY,
        "nvs_core_jwe_key_recipient" => nvs_core_jwe_key_recipient::ENTRY,
        "nvs_core_jwe_key_own" => nvs_core_jwe_key_own::ENTRY,
        _ => return None,
    }))
}

/// The one refusal `decrypt` has for a token, whatever was wrong with it.
///
/// One sentence for the shape, the header policy, the algorithm and the tag
/// alike, on [`crate::jwt`]'s reasoning: a forger who learns *which* check
/// failed learns which half of the next attempt to change.
fn refused() -> Fault {
    Fault::thrown(
        "Core\\Jwe::decrypt(): $token is not a token any key in $keys opens. Every way of not \
         being one — a shape that is not five base64url segments, a protected header outside \
         the subset this class reads, an `alg` or an `enc` that is not the one $keys names, \
         and an altered token — is this one sentence, so a forgery says nothing about which \
         part of it failed."
            .to_owned(),
    )
}

/// The refusal both agreement constructors give a key that agrees on nothing.
///
/// A `LogicError` rather than a verdict, for `Core\Crypto\KeyPair::read`'s
/// reason: the key is the program's own, so there is nobody a verdict could be
/// about. The sentence names the two kinds that do agree rather than what was
/// wrong with this one, which is what makes it actionable.
fn not_an_agreement_key(member: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "Core\\Jwe\\Key::{member}(): ECDH-ES agrees over P-256 and X25519, and this key is \
             neither. An Ed25519 key signs and an RSA key has no agreement at all, so there is \
             no shared secret for a content key to come out of."
        ),
    )
}

/// `Core\Jwe\Key`'s three slots, read back off `held`.
///
/// # Errors
///
/// A [`Fault::fatal`] for a receiver or a slot of the wrong tag, neither of
/// which compiled code produces: the parameter's declared type is checked at
/// `E0401` and the slots are this module's own.
fn opened(held: Value, member: &str) -> Result<(i64, Value, Option<KeyKind>), Fault> {
    let receiver = crate::instance::receiver(held, &KEY, member)?;
    let slot_fault = |slot: usize, wanted: &str| {
        Fault::fatal(format!(
            "{KEY_NAME}::{member} expected {wanted} in its `{}` slot",
            KEY.slots[slot]
        ))
    };

    // Unreachable from source: a `Jwe\Key` is built by the four members below
    // and by nothing else, so every slot holds what they put in it.
    let picked = crate::instance::slot(receiver, USE_SLOT)
        .as_int()
        .ok_or_else(|| slot_fault(USE_SLOT, "an `int`"))?;
    let material = crate::instance::slot(receiver, MATERIAL_SLOT);
    let tag = crate::instance::slot(receiver, KIND_SLOT)
        .as_int()
        .ok_or_else(|| slot_fault(KIND_SLOT, "an `int`"))?;
    let kind = if tag == NO_KIND {
        None
    } else {
        Some(KeyKind::from_tag(tag).ok_or_else(|| slot_fault(KIND_SLOT, "a `KeyKind` case"))?)
    };
    Ok((picked, material, kind))
}

/// The octets a slot holds.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is not a `bytes`, which [`opened`]'s doc
/// says no program reaches.
fn material_of<'a>(held: &'a Value, member: &str) -> Result<&'a [u8], Fault> {
    // Unreachable from source: the four constructors below each write a
    // `Value::bytes` into this slot, and nothing else writes one at all.
    held.as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "{KEY_NAME}::{member} expected a `bytes` in its `{}` slot, got tag {}",
            KEY.slots[MATERIAL_SLOT],
            held.tag_byte()
        ))
    })
}

/// The `string` in argument slot `index`.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member: the slot is a `string` in the row, so
/// another tag is a compiled-code bug rather than anything a program can write.
fn text_at<'a>(
    args: &'a [Value],
    index: usize,
    member: &str,
    param: &str,
) -> Result<&'a str, Fault> {
    // Unreachable from source: `nvs_types` refuses a non-`string` argument at
    // `E0401` before any of this runs.
    args[index].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{NAME}::{member} expected a `string` for {param}, got tag {}",
            args[index].tag_byte()
        ))
    })
}

/// The key-encryption key PBES2 derives, which is `A128KW`'s 16 octets.
///
/// PBKDF2's output is a prefix of itself — the first block is the whole of a
/// 32-octet derivation and the first half of it is the whole of a 16-octet one
/// — so this is [`crypto::pbkdf2_sha256`] truncated rather than a second
/// derivation beside it. The salt is RFC 7518 § 4.8.1.1's, which is the
/// algorithm name, a zero octet, and then the salt input off the wire: two
/// tokens under one password and one salt input still derive different keys if
/// their `alg` differs.
///
/// # Errors
///
/// [`crypto::pbkdf2_sha256`]'s CPU-time `FATAL`, named after `who`, when the
/// request has too little left for `iterations`.
fn pbes2_key(
    ctx: &mut nvs_runtime::Ctx,
    who: &str,
    password: &[u8],
    salt_input: &[u8],
    iterations: u32,
) -> Result<[u8; crypto::KW_128_KEY_LEN], Fault> {
    let mut salt = Vec::with_capacity(PBES2.len() + 1 + salt_input.len());
    salt.extend_from_slice(PBES2.as_bytes());
    salt.push(0);
    salt.extend_from_slice(salt_input);

    let derived = crypto::pbkdf2_sha256(ctx, who, password, &salt, iterations)?;
    let mut kek = [0_u8; crypto::KW_128_KEY_LEN];
    kek.copy_from_slice(&derived[..crypto::KW_128_KEY_LEN]);
    Ok(kek)
}

/// The content-encryption key an `ECDH-ES` agreement answers, through
/// RFC 7518 § 4.6.2's Concat KDF with `A256GCM` as the algorithm identifier and empty
/// `apu` and `apv`.
///
/// Direct agreement, so the derived key *is* the content key and there is no
/// wrapped key segment — which is the shape a browser's WebCrypto produces and
/// the one the frozen vector set holds this class to.
fn agreed_key(mine: &PrivateKey, theirs: &PublicKey) -> Option<[u8; crypto::KEY_LEN]> {
    let shared = crypto::agree(mine, theirs).ok()?;
    let mut cek = [0_u8; crypto::KEY_LEN];
    crypto::concat_kdf(&shared, ENC, &[], &[], &mut cek);
    Some(cek)
}

/// The token's five segments, each still encoded.
///
/// `None` for anything that is not five of them: a compact JWE has exactly four
/// dots, and the JSON serialization has none.
fn segments(token: &str) -> Option<[&str; 5]> {
    let mut parts = token.split('.');
    let found = [
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    ];
    parts.next().is_none().then_some(found)
}

/// The protected header a token carries, parsed and held to the allow-list.
///
/// `None` for a header that is too long, is not base64url, is not a JSON
/// object, carries a member outside [`ALLOWED`], or names an `enc` other than
/// [`ENC`]. The `alg` comparison is the caller's, because only the caller knows
/// which static built the key.
fn header_of(encoded: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    if encoded.len() > MAX_HEADER {
        return None;
    }
    let json = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let serde_json::Value::Object(header) = serde_json::from_slice(&json).ok()? else {
        return None;
    };
    if header.keys().any(|name| !ALLOWED.contains(&name.as_str())) {
        return None;
    }
    (text_member(&header, "enc") == Some(ENC)).then_some(header)
}

/// A header member as text, for the `alg` comparison and for `p2s`.
fn text_member<'a>(
    header: &'a serde_json::Map<String, serde_json::Value>,
    name: &str,
) -> Option<&'a str> {
    header.get(name).and_then(serde_json::Value::as_str)
}

/// The token assembled out of its five segments.
///
/// The limit is asked for the token's exact length, and the ciphertext and the
/// tag at the end of `body` are encoded straight into it. So this takes one
/// block.
///
/// # Errors
///
/// The memory `FATAL` where the request cannot afford the token.
fn compact(protected: &str, encrypted_key: &str, iv: &str, body: &[u8]) -> Result<String, Fault> {
    let (ciphertext, tag) = body.split_at(body.len().saturating_sub(TAG_LEN));
    let short = protected.len() + encrypted_key.len() + iv.len() + 4;
    let len = [ciphertext, tag].iter().try_fold(short, |len, part| {
        len.checked_add(base64::encoded_len(part.len(), false)?)
    });
    nvs_runtime::affordable(len, "Core\\Jwe::encrypt")?;

    let mut token = String::with_capacity(len.unwrap_or_default());
    for part in [protected, encrypted_key, iv] {
        token.push_str(part);
        token.push('.');
    }
    URL_SAFE_NO_PAD.encode_string(ciphertext, &mut token);
    token.push('.');
    URL_SAFE_NO_PAD.encode_string(tag, &mut token);
    Ok(token)
}

/// The token, sealed under `cek` with `iv`: the AEAD half of `encrypt`.
///
/// Every value that has to be random is an argument rather than a draw, so a
/// test reproducing a frozen token hands the vector's own IV in and gets the
/// token the member would have written.
///
/// `protected` is the header as it was **written**, not as it is encoded. The
/// additional data is the encoded form, which is what binds `alg`, `enc` and
/// the `epk` to the ciphertext: editing any of them after sealing makes the tag
/// fail rather than changing how the token is read.
///
/// # Errors
///
/// [`crypto::sealed_in_place`]'s and [`compact`]'s, and a [`Fault::fatal`] for
/// a key no program reaches.
fn sealed(
    cek: &[u8; crypto::KEY_LEN],
    iv: &[u8; crypto::GCM_NONCE_LEN],
    protected: &str,
    encrypted_key: &str,
    payload: &[u8],
) -> Result<String, Fault> {
    let protected = URL_SAFE_NO_PAD.encode(protected);

    // Unreachable from source: every caller answers exactly 32 octets, which is
    // the one length AES-256 has.
    let cipher = crypto::gcm_cipher(cek).ok_or_else(|| {
        Fault::fatal("Core\\Jwe::encrypt built no cipher from a 32-octet key".to_owned())
    })?;
    let sealed = crypto::sealed_in_place(
        &cipher,
        &Nonce::<Aes256Gcm>::from(*iv),
        protected.as_bytes(),
        payload,
        "Core\\Jwe::encrypt",
    )?;

    compact(
        &protected,
        encrypted_key,
        &URL_SAFE_NO_PAD.encode(iv),
        &sealed[crypto::GCM_NONCE_LEN..],
    )
}

/// `dir`'s header, which is the whole of that algorithm's key management: the
/// key the caller was already holding is the content key, so there is nothing
/// to draw and nothing to put in the encrypted-key segment.
fn direct() -> String {
    format!(r#"{{"alg":"{DIR}","enc":"{ENC}"}}"#)
}

/// `PBES2-HS256+A128KW`'s header and its encrypted key, over a salt and a
/// content key the caller drew. `encrypt` passes [`P2C`] iterations, and the
/// frozen vectors pass the count they were made with.
///
/// # Errors
///
/// The CPU-time `FATAL` when the request cannot afford the derivation, and a
/// [`Fault::fatal`] where the wrap fails, which no program reaches.
fn wrapped(
    ctx: &mut nvs_runtime::Ctx,
    password: &[u8],
    salt: &[u8; P2S_LEN],
    cek: &[u8; crypto::KEY_LEN],
    iterations: u32,
) -> Result<(String, String), Fault> {
    let kek = pbes2_key(ctx, "Core\\Jwe::encrypt()", password, salt, iterations)?;
    // Unreachable from source: `wrap_key` refuses only a key-encryption key
    // that is neither 16 nor 32 octets, and `pbes2_key` answers exactly 16 of
    // them.
    let encrypted_key = crypto::wrap_key(&kek, cek).ok_or_else(|| {
        Fault::fatal(
            "Core\\Jwe::encrypt could not wrap a content key under a key-encryption key it had \
             just derived"
                .to_owned(),
        )
    })?;
    Ok((
        format!(
            r#"{{"alg":"{PBES2}","enc":"{ENC}","p2c":{iterations},"p2s":"{}"}}"#,
            URL_SAFE_NO_PAD.encode(salt)
        ),
        URL_SAFE_NO_PAD.encode(encrypted_key),
    ))
}

/// `ECDH-ES`'s header and content key, over an ephemeral pair the caller drew
/// as `der` and a recipient key of the same kind.
///
/// There is no encrypted-key segment to answer: the agreement is direct, so the
/// derived key *is* the content key ([`agreed_key`]).
///
/// # Errors
///
/// A `LogicError` for a recipient key that contributes no shared secret, and a
/// [`Fault::fatal`] where the drawn pair does not read back or its public half
/// does not write.
fn ephemeral(theirs: &PublicKey, der: &[u8]) -> Result<(String, [u8; crypto::KEY_LEN]), Fault> {
    // Unreachable from source: the DER was written by the generator over a
    // scalar of the recipient key's own kind.
    let (mine, epk) = PrivateKey::read(der, theirs.kind())
        .and_then(|mine| mine.public().map(|epk| (mine, epk)))
        .ok_or_else(|| {
            Fault::fatal(
                "Core\\Jwe::encrypt could not read back the ephemeral key it had just drawn"
                    .to_owned(),
            )
        })?;
    let cek = agreed_key(&mine, theirs).ok_or_else(|| {
        Fault::thrown_as(
            ThrownClass::Logic,
            "Core\\Jwe::encrypt(): this key agrees on nothing. Its point contributes no shared \
             secret whatever scalar is put against it, so there is no content key to seal under \
             — a key of that shape is not one a peer should have sent."
                .to_owned(),
        )
    })?;
    // Unreachable from source: a JWK is written from a key this module has
    // already read, and it is ASCII by construction.
    let jwk = epk
        .write(KeyFormat::Jwk)
        .ok()
        .and_then(|octets| String::from_utf8(octets).ok())
        .ok_or_else(|| {
            Fault::fatal(
                "Core\\Jwe::encrypt could not write a JWK for the ephemeral key it had just \
                 derived"
                    .to_owned(),
            )
        })?;
    Ok((
        format!(r#"{{"alg":"{ECDH_ES}","enc":"{ENC}","epk":{jwk}}}"#),
        cek,
    ))
}

/// The instance one of the four constructors answers.
fn built(picked: i64, material: &[u8], kind: i64) -> Value {
    crate::instance::build(
        &KEY,
        [
            Value::int(picked),
            Value::bytes(NvsStr::new(material)),
            Value::int(kind),
        ],
    )
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwe\Key::shared(secret bytes $key): Jwe\Key` — the `dir` key.
    ///
    /// The length is checked here rather than at `encrypt`, so a program that
    /// built the wrong thing learns it where it built it. The shared helper
    /// `crate::crypto::wrong_key_length` is the message, which is the same one
    /// every other member of the roster gives a `bytes` that was never a key.
    fn nvs_core_jwe_key_shared(_ctx, args: [1]) {
        // Unreachable from source: the row declares `secret bytes`, so
        // `nvs_types` refuses another tag at `E0401`.
        let key = args[0].as_bytes().ok_or_else(|| {
            Fault::fatal(format!(
                "{KEY_NAME}::shared expected a `bytes` for $key, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        if key.len() != crypto::KEY_LEN {
            return Err(crypto::wrong_key_length(
                "Core\\Jwe\\Key::shared",
                "$key",
                key.len(),
            ));
        }
        Ok(built(USE_SHARED, key, NO_KIND))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwe\Key::password(secret string $password): Jwe\Key` — the
    /// `PBES2-HS256+A128KW` key.
    ///
    /// No length is refused: a password is whatever a person typed, and the
    /// bound that matters is the iteration count, which this class writes
    /// itself and holds a token to on the way back in.
    fn nvs_core_jwe_key_password(_ctx, args: [1]) {
        // Unreachable from source: the row declares `secret string`, so
        // `nvs_types` refuses another tag at `E0401`.
        let password = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{KEY_NAME}::password expected a `string` for $password, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        Ok(built(USE_PASSWORD, password.as_bytes(), NO_KIND))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwe\Key::recipient(Crypto\PublicKey $key): Jwe\Key` — the
    /// `ECDH-ES` key in the sending direction.
    ///
    /// What is stored is the `SubjectPublicKeyInfo` the key object already
    /// holds, so a key validated at `Core\Crypto\PublicKey::read` is exactly as
    /// validated here — the octets are copied, never re-derived.
    fn nvs_core_jwe_key_recipient(_ctx, args: [1]) {
        let (held, kind) = crypto::stored_key(args, 0, &crypto::PUBLIC_KEY, "recipient")?;
        let spki = crypto::stored_octets(&held, &crypto::PUBLIC_KEY, "recipient")?;
        match kind {
            KeyKind::P256 | KeyKind::X25519 => Ok(built(USE_RECIPIENT, spki, kind.tag())),
            KeyKind::Ed25519 | KeyKind::RsaPkcs1 | KeyKind::RsaPss => {
                Err(not_an_agreement_key("recipient"))
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwe\Key::own(Crypto\KeyPair $key): Jwe\Key` — the `ECDH-ES` key in
    /// the receiving direction.
    ///
    /// [`nvs_core_jwe_key_recipient`]'s twin over the private half: the PKCS#8
    /// the pair already holds is what is stored, so the two objects hold one
    /// key between them rather than two encodings of it.
    fn nvs_core_jwe_key_own(_ctx, args: [1]) {
        let (held, kind) = crypto::stored_key(args, 0, &crypto::KEY_PAIR, "own")?;
        let pkcs8 = crypto::stored_octets(&held, &crypto::KEY_PAIR, "own")?;
        match kind {
            KeyKind::P256 | KeyKind::X25519 => Ok(built(USE_OWN, pkcs8, kind.tag())),
            KeyKind::Ed25519 | KeyKind::RsaPkcs1 | KeyKind::RsaPss => {
                Err(not_an_agreement_key("own"))
            }
        }
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwe::encrypt(string $payload, Jwe\Key $key): string` — the write
    /// half of `rule:security/jwe-compact-subset`.
    ///
    /// The header is written **canonically** — members sorted, no whitespace,
    /// at every level, which the `epk` JWK is too because
    /// `Core\Crypto\PublicKey`'s JWK writer answers RFC 7638's required members
    /// in that order. That is what lets a token be held to the frozen vector
    /// set byte for byte rather than only round-tripped against this module.
    ///
    /// **The randomness is drawn here and nowhere below.** The IV, and the
    /// PBES2 salt and content key, and the ephemeral pair come out of
    /// [`crate::random::draw`] in this member; [`wrapped`], [`ephemeral`] and
    /// [`sealed`] take them as arguments, which is what lets a test seal under
    /// a vector's own values and get the token this member would have written.
    ///
    /// There is no `alg` argument to get wrong: which branch below runs is
    /// which static built `$key`, and the header states it rather than being
    /// asked for it.
    fn nvs_core_jwe_encrypt(ctx, args: [2]) -> Value, owns NvsStr {
        let payload = text_at(args, 0, "encrypt", "$payload")?;
        let (picked, held, kind) = opened(args[1], "encrypt")?;
        let material = material_of(&held, "encrypt")?;

        let (protected, encrypted_key, cek) = match picked {
            USE_PASSWORD => {
                let mut salt = [0_u8; P2S_LEN];
                let mut cek = [0_u8; crypto::KEY_LEN];
                crate::random::draw(ctx, |rng| {
                    rng.fill_bytes(&mut salt);
                    rng.fill_bytes(&mut cek);
                });
                let (protected, encrypted_key) = wrapped(ctx, material, &salt, &cek, P2C)?;
                (protected, encrypted_key, cek)
            }
            USE_RECIPIENT | USE_OWN => {
                let theirs = public_half(picked, material, kind, "encrypt")?;
                let der = crypto::generated_pkcs8(ctx, theirs.kind(), "Core\\Jwe::encrypt")?;
                let (protected, cek) = ephemeral(&theirs, &der)?;
                (protected, String::new(), cek)
            }
            _ => {
                // Unreachable from source: the four constructors write the four
                // constants above and a shared key is checked to be 32 octets
                // where it is built.
                let Ok(cek) = <[u8; crypto::KEY_LEN]>::try_from(material) else {
                    return Err(Fault::fatal(
                        "Core\\Jwe::encrypt held a shared key that is not 32 octets".to_owned(),
                    ));
                };
                (direct(), String::new(), cek)
            }
        };

        let mut iv = [0_u8; crypto::GCM_NONCE_LEN];
        crate::random::draw(ctx, |rng| rng.fill_bytes(&mut iv));

        let token = sealed(&cek, &iv, &protected, &encrypted_key, payload.as_bytes())?;
        Ok(Value::text(&token))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwe::decrypt(string $token, array<Jwe\Key> $keys): tainted string`
    /// — the read half, and the allow-list applied before anything is believed.
    ///
    /// The order is load-bearing. The shape, the header's members and its `enc`
    /// and `alg` are settled before a single octet of key material is touched,
    /// and the payload is answered only under a tag that held — so the most
    /// expensive path, a PBES2 derivation, is reached only by a token that
    /// already claims to be one.
    fn nvs_core_jwe_decrypt(ctx, args: [2]) -> Value, owns NvsStr {
        let token = text_at(args, 0, "decrypt", "$token")?;
        // Unreachable from source: the row declares `array<Jwe\Key>`, so
        // `nvs_types` refuses another tag at `E0401`.
        let raw = args[1].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::decrypt expected {:?} for $keys, got tag {}",
                Tag::Array,
                args[1].tag_byte()
            ))
        })?;
        let ring = crate::arr::borrowed(raw);
        let mut keys = Vec::new();
        for (_, entry) in crate::keyring::entries(&ring) {
            keys.push(opened(entry, "decrypt")?);
        }

        // The ring's *shape* is settled before the token is looked at, because
        // all three of these are bugs in the call rather than verdicts on a
        // token: a ring that cannot open anything would otherwise report the
        // one sentence a forgery gets, and a password ring holding a key that
        // happens to open first would hide the rule until the day it rotated.
        if keys.is_empty() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                "Core\\Jwe::decrypt(): $keys is empty, and a key ring needs at least one key \
                 — one of Core\\Jwe\\Key's four statics answers one."
                    .to_owned(),
            ));
        }
        if keys.iter().any(|(picked, _, _)| *picked == USE_RECIPIENT) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                "Core\\Jwe::decrypt(): $keys holds a key built by Core\\Jwe\\Key::recipient, \
                 which is the other party's public key and opens nothing. The half that opens \
                 a token is the pair, through Core\\Jwe\\Key::own."
                    .to_owned(),
            ));
        }
        if keys.len() > 1 && keys.iter().any(|(picked, _, _)| *picked == USE_PASSWORD) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                "Core\\Jwe::decrypt(): $keys holds a key built by Core\\Jwe\\Key::password \
                 beside another key, and a password ring holds exactly one. Every try costs a \
                 full derivation, so a ring whoever sent the token can lengthen is the \
                 iteration ceiling defeated one layer up."
                    .to_owned(),
            ));
        }

        // Each key's octets are borrowed once, because [`plaintext`] walks the
        // ring per token rather than per slot and the material outlives it.
        let mut ring = Vec::new();
        for (picked, held, kind) in &keys {
            ring.push((*picked, material_of(held, "decrypt")?, *kind));
        }

        let Some(plain) = plaintext(ctx, &ring, token)? else {
            return Err(refused());
        };
        // A tag that held proves who sealed the payload, not that it is text:
        // anybody with a recipient's public key seals an `ECDH-ES` token. The
        // octets become a `string` only once they are UTF-8
        // (`rule:types/string-is-utf8`). This is a `ParseError` and not
        // [`refused`]'s sentence, because the token did open, and saying so
        // tells its sealer nothing they did not write.
        // no case can reach this: `encrypt` takes a `string`, so no Novis
        // program seals a payload that is not UTF-8. A third party sealing
        // to the same key does, and
        // `decrypt_throws_for_a_payload_that_opens_and_is_not_utf8` asserts it.
        let Ok(text) = std::str::from_utf8(&plain) else {
            return Err(Fault::thrown_as(
                ThrownClass::Parse,
                "Core\\Jwe::decrypt(): the token opened, and its payload is not valid UTF-8 text."
                    .to_owned(),
            ));
        };
        Ok(Value::text(text))
    } apply(result, _subject) {
        result
    }
}

/// The public key an `ECDH-ES` encryption seals to: the recipient's own, or the
/// public half of the pair a program named as its own.
///
/// # Errors
///
/// A [`Fault::fatal`] for material that does not read back, which [`opened`]'s
/// doc says no program reaches: the octets were copied out of a key object that
/// had already parsed them.
fn public_half(
    picked: i64,
    material: &[u8],
    kind: Option<KeyKind>,
    member: &str,
) -> Result<PublicKey, Fault> {
    // Unreachable from source: the two agreement constructors are the only
    // writers of this slot pair, and each stores a kind beside the material it
    // took out of an already-validated key.
    let fatal = || {
        Fault::fatal(format!(
            "{NAME}::{member} could not read back the key material a Jwe\\Key holds"
        ))
    };
    let kind = kind.ok_or_else(fatal)?;
    if picked == USE_OWN {
        return PrivateKey::read(material, kind)
            .and_then(|mine| mine.public())
            .ok_or_else(fatal);
    }
    PublicKey::read(material, kind, KeyFormat::Spki).map_err(|_| fatal())
}

/// The content-encryption key this ring entry says the token was sealed under,
/// or `None` for a token this entry does not open at all.
///
/// `None` rather than a refusal per entry, because a ring is *tried*: an entry
/// whose `alg` is not the header's, whose `p2s` is out of bounds or whose `epk`
/// is not a point simply does not open this token, and it is the ring running
/// out that is the one sentence.
///
/// # Errors
///
/// The [`Fault::fatal`] [`public_half`] raises for material that does not read
/// back, and the CPU-time `FATAL` for a request that cannot afford the
/// derivation a token's `p2c` names.
fn content_key(
    ctx: &mut nvs_runtime::Ctx,
    picked: i64,
    material: &[u8],
    kind: Option<KeyKind>,
    header: &serde_json::Map<String, serde_json::Value>,
    encrypted_key: &str,
) -> Result<Option<[u8; crypto::KEY_LEN]>, Fault> {
    let alg = text_member(header, "alg");
    match picked {
        USE_PASSWORD => {
            if alg != Some(PBES2) {
                return Ok(None);
            }
            let (Some(p2s), Some(p2c)) = (
                text_member(header, "p2s"),
                header.get("p2c").and_then(serde_json::Value::as_u64),
            ) else {
                return Ok(None);
            };
            let (Ok(salt), Ok(iterations)) = (URL_SAFE_NO_PAD.decode(p2s), u32::try_from(p2c))
            else {
                return Ok(None);
            };
            // The two bounds `Core\Crypto::deriveKey` holds its own arguments
            // to, held here against a header instead: `p2c` is chosen by
            // whoever sent the token, so the ceiling is what stops one token
            // from buying unbounded CPU.
            if salt.len() < crypto::MIN_SALT_LEN
                || !(crypto::MIN_ITERATIONS..=crypto::MAX_ITERATIONS).contains(&iterations)
            {
                return Ok(None);
            }
            // The sender chose this segment's length too. One of another length
            // is no wrapped key, so it is neither decoded nor derived for.
            if base64::encoded_len(crypto::WRAPPED_LEN, false) != Some(encrypted_key.len()) {
                return Ok(None);
            }
            let Ok(wrapped) = URL_SAFE_NO_PAD.decode(encrypted_key) else {
                return Ok(None);
            };
            // The token chose the count, so the request's CPU time is asked
            // before the first HMAC.
            let kek = pbes2_key(ctx, "Core\\Jwe::decrypt()", material, &salt, iterations)?;
            Ok(crypto::unwrap_key(&kek, &wrapped))
        }
        USE_OWN => {
            if alg != Some(ECDH_ES) || !encrypted_key.is_empty() {
                return Ok(None);
            }
            let Some(epk) = header.get("epk") else {
                return Ok(None);
            };
            // Unreachable from source: `Core\Jwe\Key::own` stores a kind beside
            // the PKCS#8 it took out of a pair that had already parsed it.
            let kind = kind.ok_or_else(|| {
                Fault::fatal(format!(
                    "{NAME}::decrypt held an agreement key with no kind"
                ))
            })?;
            // The kind is **this program's**, never the token's: an `epk` is
            // read as the curve the program's own key is on, so a token naming
            // another one is a key that does not read rather than a second
            // algorithm to select from.
            let Ok(theirs) = PublicKey::read(epk.to_string().as_bytes(), kind, KeyFormat::Jwk)
            else {
                return Ok(None);
            };
            let Some(mine) = PrivateKey::read(material, kind) else {
                return Ok(None);
            };
            Ok(agreed_key(&mine, &theirs))
        }
        _ => {
            if alg != Some(DIR) || !encrypted_key.is_empty() {
                return Ok(None);
            }
            Ok(<[u8; crypto::KEY_LEN]>::try_from(material).ok())
        }
    }
}

/// The payload one key of `ring` opens `token` to, or `None` for a token none
/// of them opens.
///
/// `decrypt`'s whole verdict, held apart from the member so that [`refused`] has
/// exactly one call site: a shape that is not five base64url segments, a header
/// outside the subset, a key that answers no content key and an AEAD that will
/// not open all arrive back here as the same `None`, and there is no branch left
/// where a second sentence could be written by accident. It is also the seam the
/// frozen set is replayed against, so the Rust side of
/// `rule:testing/feature-proofs` reads a token through the member's own path rather
/// than through a copy of it.
///
/// A ring entry is what `Jwe\Key` holds — which static built it, its octets, and
/// the kind those octets were read as — because the key objects themselves are
/// the member's business and a token's verdict does not depend on them.
///
/// # Errors
///
/// A [`Fault`] for a request that cannot afford the plaintext, and the fatals
/// [`content_key`] raises for material that does not read back or a derivation
/// the request cannot afford.
fn plaintext(
    ctx: &mut nvs_runtime::Ctx,
    ring: &[(i64, &[u8], Option<KeyKind>)],
    token: &str,
) -> Result<Option<Vec<u8>>, Fault> {
    let Some([protected, encrypted_key, iv, ciphertext, tag]) = segments(token) else {
        return Ok(None);
    };
    let Some(header) = header_of(protected) else {
        return Ok(None);
    };
    // Two segments have one length each, so another length is refused before
    // anything is decoded.
    if base64::encoded_len(crypto::GCM_NONCE_LEN, false) != Some(iv.len())
        || base64::encoded_len(TAG_LEN, false) != Some(tag.len())
    {
        return Ok(None);
    }
    let Ok(iv) = URL_SAFE_NO_PAD.decode(iv) else {
        return Ok(None);
    };
    let Ok(iv): Result<[u8; crypto::GCM_NONCE_LEN], _> = iv.try_into() else {
        return Ok(None);
    };

    // The AEAD reads the ciphertext and the tag as one buffer, so both segments
    // are decoded into it once, before the ring is walked. The decoder grows a
    // buffer to its estimate, which is a few octets more than it writes. So the
    // limit is asked for the two estimates.
    let room = base64::decoded_len_estimate(ciphertext.len())
        .checked_add(base64::decoded_len_estimate(tag.len()));
    nvs_runtime::affordable(room, "Core\\Jwe::decrypt")?;
    let mut body = Vec::new();
    if body.try_reserve_exact(room.unwrap_or_default()).is_err()
        || URL_SAFE_NO_PAD.decode_vec(ciphertext, &mut body).is_err()
        || URL_SAFE_NO_PAD.decode_vec(tag, &mut body).is_err()
    {
        return Ok(None);
    }

    for (picked, material, kind) in ring {
        let Some(cek) = content_key(ctx, *picked, material, *kind, &header, encrypted_key)? else {
            continue;
        };
        // Unreachable from source: every branch of `content_key` answers 32
        // octets, which is the one length AES-256 has.
        let cipher = crypto::gcm_cipher(&cek).ok_or_else(|| {
            Fault::fatal("Core\\Jwe::decrypt built no cipher from a 32-octet key".to_owned())
        })?;
        // The AEAD copies the whole body and decrypts the copy.
        nvs_runtime::affordable(Some(body.len()), "Core\\Jwe::decrypt")?;
        let Ok(plain) = cipher.decrypt(
            &Nonce::<Aes256Gcm>::from(iv),
            Payload {
                msg: &body,
                aad: protected.as_bytes(),
            },
        ) else {
            continue;
        };
        return Ok(Some(plain));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::vectors as webcrypto;
    use nvs_runtime::OwnedValue;

    /// The one fresh reference a value was built or answered with, owned by
    /// the test.
    fn owned(value: Value) -> OwnedValue {
        #[expect(
            unsafe_code,
            reason = "each test value is built or answered fresh and owned by the test"
        )]
        unsafe {
            OwnedValue::from_raw(value)
        }
    }

    /// [`super::plaintext`] for a request under no CPU limit, which is every
    /// case but the one that asks the limit.
    fn plaintext(
        ring: &[(i64, &[u8], Option<KeyKind>)],
        token: &str,
    ) -> Result<Option<Vec<u8>>, Fault> {
        super::plaintext(&mut nvs_runtime::Ctx::buffered(), ring, token)
    }

    /// [`super::content_key`] for a request under no CPU limit.
    fn content_key(
        picked: i64,
        material: &[u8],
        kind: Option<KeyKind>,
        header: &serde_json::Map<String, serde_json::Value>,
        encrypted_key: &str,
    ) -> Result<Option<[u8; crypto::KEY_LEN]>, Fault> {
        super::content_key(
            &mut nvs_runtime::Ctx::buffered(),
            picked,
            material,
            kind,
            header,
            encrypted_key,
        )
    }

    /// [`super::wrapped`] for a request under no CPU limit.
    fn wrapped(
        password: &[u8],
        salt: &[u8; P2S_LEN],
        cek: &[u8; crypto::KEY_LEN],
        iterations: u32,
    ) -> Result<(String, String), Fault> {
        super::wrapped(
            &mut nvs_runtime::Ctx::buffered(),
            password,
            salt,
            cek,
            iterations,
        )
    }

    /// A password token whose header names `p2c` iterations, with a salt and
    /// a wrapped key of the right sizes and a body no key opens.
    fn naming(p2c: u64) -> String {
        let protected = URL_SAFE_NO_PAD.encode(format!(
            r#"{{"alg":"{PBES2}","enc":"{ENC}","p2c":{p2c},"p2s":"{}"}}"#,
            URL_SAFE_NO_PAD.encode([7_u8; P2S_LEN])
        ));
        compact(
            &protected,
            &URL_SAFE_NO_PAD.encode([0_u8; crypto::KEY_LEN + 8]),
            &URL_SAFE_NO_PAD.encode([0_u8; crypto::GCM_NONCE_LEN]),
            &[0_u8; TAG_LEN + 4],
        )
        .expect("a short token is affordable")
    }

    /// Each buffer that grows with the payload or with a segment of the token
    /// is asked of the limit before it is made, also where the token opens
    /// under no key.
    // covers: Core\Jwe::encrypt, Core\Jwe::decrypt
    #[cfg_attr(miri, ignore = "it seals megabytes under many limits")]
    #[test]
    fn a_token_stops_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit;

        let ring_of = |key: Value| {
            let mut ring = nvs_runtime::NvsArray::new();
            ring.append(key);
            OwnedValue::from(ring)
        };
        let payload = OwnedValue::text(&"p".repeat(3 << 20));
        let key = owned(built(USE_SHARED, &[7_u8; crypto::KEY_LEN], NO_KIND));
        let sealing = [payload.get(), key.get()];
        let token = owned(
            nvs_runtime::call(
                nvs_core_jwe_encrypt::HELPER,
                &mut nvs_runtime::Ctx::buffered(),
                &sealing,
            )
            .expect("the payload seals under no limit"),
        );

        let long = "A".repeat(4 << 20);
        let with = |at: usize, segment: &str| {
            let token = naming(u64::from(crypto::MIN_ITERATIONS));
            let mut parts = segments(&token).expect("five segments");
            parts[at] = segment;
            OwnedValue::text(&parts.join("."))
        };
        let (long_key, long_iv, long_tag) = (with(1, &long), with(2, &long), with(4, &long));

        let shared = ring_of(built(USE_SHARED, &[7_u8; crypto::KEY_LEN], NO_KIND));
        let password = ring_of(built(USE_PASSWORD, b"correct horse", NO_KIND));
        let decrypt = nvs_core_jwe_decrypt::HELPER;
        let past = [
            most_past_the_limit(nvs_core_jwe_encrypt::HELPER, &sealing),
            most_past_the_limit(decrypt, &[token.get(), shared.get()]),
            most_past_the_limit(decrypt, &[long_key.get(), password.get()]),
            most_past_the_limit(decrypt, &[long_iv.get(), password.get()]),
            most_past_the_limit(decrypt, &[long_tag.get(), password.get()]),
        ];
        assert!(
            past.iter().all(|most| *most < 256 << 10),
            "bytes past the limit in `encrypt`, `decrypt`, and `decrypt` of a long key, IV and \
             tag: {past:?}"
        );
    }

    /// The header's reader recurses, and the sender of the token chooses the
    /// depth. The deepest header `serde_json` reads runs here on the stack that
    /// a member may start with. An `epk` is also written as text and read a
    /// second time.
    #[test]
    fn the_deepest_header_is_read_on_a_small_stack() {
        // The header itself is one more level than `levels`.
        let token = |levels: usize| {
            let mut deep = "7".to_owned();
            for level in 0..levels {
                deep = if level % 2 == 0 {
                    format!("[{deep}]")
                } else {
                    format!(r#"{{"k":{deep}}}"#)
                };
            }
            let protected = URL_SAFE_NO_PAD.encode(format!(
                r#"{{"alg":"{ECDH_ES}","enc":"{ENC}","epk":{deep}}}"#
            ));
            assert!(protected.len() <= MAX_HEADER, "the cap is not what refuses");
            compact(
                &protected,
                "",
                &URL_SAFE_NO_PAD.encode([0_u8; crypto::GCM_NONCE_LEN]),
                &[0_u8; TAG_LEN + 4],
            )
            .expect("a short token is affordable")
        };
        let (deepest, past) = (token(126), token(127));

        crate::tests::on_the_reserve(move || {
            let header = |token: &str| header_of(segments(token).expect("five segments")[0]);
            assert!(header(&deepest).is_some(), "the limit itself is read");
            assert!(header(&past).is_none(), "one level more is refused");
            for token in [&deepest, &past] {
                let opened = plaintext(&[(USE_OWN, b"", Some(KeyKind::P256))], token)
                    .expect("nothing is derived");
                assert_eq!(opened, None);
            }
        });
    }

    /// `p2c` is chosen by whoever sent the token, so the derivation it names
    /// is checked against the request's CPU time before the first HMAC. A
    /// request with none left is stopped with the CPU-time `FATAL`, and a count
    /// past the ceiling never reaches the check: it opens nothing.
    #[test]
    fn a_token_chosen_iteration_count_is_checked_against_the_cpu_time_left() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        crate::tests::out_of_cpu(&mut ctx);
        let ring = [(USE_PASSWORD, b"correct horse".as_slice(), None)];

        for p2c in [crypto::MIN_ITERATIONS, crypto::MAX_ITERATIONS] {
            let fault = super::plaintext(&mut ctx, &ring, &naming(u64::from(p2c)))
                .expect_err("no CPU time is left for the derivation");
            let Fault::Fatal(message) = fault else {
                panic!("{p2c} iterations: a CPU-time stop is fatal, got {fault:?}");
            };
            assert!(
                message.starts_with("Core\\Jwe::decrypt(): ")
                    && message.contains(nvs_runtime::Ctx::CPU_TIME_EXCEEDED),
                "{p2c} iterations: {message}"
            );
        }

        assert_eq!(
            super::plaintext(
                &mut ctx,
                &ring,
                &naming(u64::from(crypto::MAX_ITERATIONS) + 1)
            )
            .expect("a count past the ceiling derives nothing"),
            None
        );
    }

    /// One of the set's octet strings as the fixed-width array a seam takes.
    fn fixed<const N: usize>(octets: &[u8], what: &str) -> [u8; N] {
        <[u8; N]>::try_from(octets)
            .unwrap_or_else(|_| panic!("the set's {what} is {N} octets, not {}", octets.len()))
    }

    /// The kind a vector's curve name stands for.
    fn curve(name: &str) -> KeyKind {
        match name {
            "P-256" => KeyKind::P256,
            "X25519" => KeyKind::X25519,
            curve => panic!("the set agrees over {curve}, which ECDH-ES here does not"),
        }
    }

    /// Whether `vector` is left out under Miri. There, PBKDF2 at the iteration
    /// floor takes hours and one P-256 multiplication about a minute and a
    /// half, so a `password` key and a P-256 pair are left to the other
    /// builds. The `dir` and X25519 vectors still run every path.
    fn too_slow_for_miri(vector: &serde_json::Value) -> bool {
        cfg!(miri)
            && (webcrypto::text(vector, "/key/kind") == "password"
                || vector
                    .pointer("/key/curve")
                    .and_then(serde_json::Value::as_str)
                    == Some("P-256"))
    }

    /// The key kinds `ECDH-ES` agrees over that a test draws: both, or under
    /// Miri X25519 alone, for [`too_slow_for_miri`]'s reason.
    fn agreeing_kinds() -> Vec<KeyKind> {
        [KeyKind::P256, KeyKind::X25519]
            .into_iter()
            .filter(|kind| !(cfg!(miri) && *kind == KeyKind::P256))
            .collect()
    }

    /// A token's protected header as the text it was encoded from, which is
    /// the form [`sealed`] takes and the form a header is canonical in.
    fn protected_of(token: &str) -> String {
        let encoded = segments(token).expect("the set writes compact tokens")[0];
        String::from_utf8(
            URL_SAFE_NO_PAD
                .decode(encoded)
                .expect("a header is base64url"),
        )
        .expect("a JOSE header is text")
    }

    /// The key ring a case names, in the form [`plaintext`] walks: which static
    /// would have built it, its octets, and the kind those octets read as.
    ///
    /// Every case in the set carries exactly one key, which is what makes the
    /// ring here one entry long — the rules about rings holding more than one
    /// are `decrypt`'s own and are a `.nvst` case's, since they are refusals of
    /// the *call* rather than of a token.
    fn ring_of(case: &serde_json::Value) -> (i64, Vec<u8>, Option<KeyKind>) {
        match webcrypto::text(case, "/key/kind") {
            "shared" => (USE_SHARED, webcrypto::octets(case, "/key/key"), None),
            "password" => (
                USE_PASSWORD,
                webcrypto::text(case, "/key/password").as_bytes().to_vec(),
                None,
            ),
            "keyPair" => (
                USE_OWN,
                webcrypto::octets(case, "/key/pkcs8"),
                Some(curve(webcrypto::text(case, "/key/curve"))),
            ),
            kind => panic!("the set keys a token with a {kind}, which Jwe\\Key does not build"),
        }
    }

    /// Every token the frozen set holds, opened under the key its own case
    /// names, to the payload another implementation sealed into it.
    ///
    /// This is the browser → Novis direction of
    /// `rule:security/jwe-compact-subset`, and all three algorithms of the
    /// subset run through one loop: `dir` reads the content key, `PBES2` derives
    /// it and unwraps it, and `ECDH-ES` agrees it out of the token's own `epk`.
    /// A payload that came back as text at all is not the assertion — the
    /// assertion is that it is *this* text, because an AEAD that opened under
    /// the wrong content key answers nothing rather than something else.
    #[test]
    fn webcrypto_jwe_vectors_decrypt_to_their_payloads() {
        for vector in webcrypto::vectors("jwe")
            .iter()
            .filter(|vector| !too_slow_for_miri(vector))
        {
            let name = webcrypto::text(vector, "/name");
            let (picked, material, kind) = ring_of(vector);
            let opened = plaintext(
                &[(picked, &material, kind)],
                webcrypto::text(vector, "/token"),
            )
            .expect("a vector's payload is affordable")
            .expect("a vector's token opens under its own key");
            assert_eq!(
                String::from_utf8(opened).expect("the set's payloads are text"),
                webcrypto::text(vector, "/payload"),
                "{name}"
            );
        }
    }

    /// Every `dir` token in the frozen set, written again out of the vector's
    /// own key, IV and payload, and compared to the last character.
    ///
    /// This is the assertion a `.nvst` case cannot make. `encrypt` draws its
    /// own IV, so a case can only open a token this module has just written —
    /// which holds whatever the module does. Holding the whole string to
    /// another implementation's pins the header's canonical order, the empty
    /// encrypted-key segment, and the split of the AEAD's output into a
    /// ciphertext and a tag, none of which a round trip can tell apart from
    /// its own mirror image.
    ///
    /// One of the set's `dir` vectors carries a `kid`, which this class does
    /// not write: `rule:security/jwe-compact-subset` gives `Jwe\Key`'s
    /// constructors one parameter each and none of them is a key name, so that
    /// token is one this class opens and cannot produce. What holds for it is
    /// the rest of its header — strike the member, and it is character for
    /// character the one written here.
    #[test]
    fn webcrypto_jwe_vectors_reencrypt_to_the_same_token_from_the_same_randomness_under_dir() {
        let mut written = 0;
        for vector in webcrypto::vectors("jwe") {
            if webcrypto::text(vector, "/key/kind") != "shared" {
                continue;
            }
            let name = webcrypto::text(vector, "/name");
            let token = webcrypto::text(vector, "/token");
            let header = header_of(segments(token).expect("the set writes compact tokens")[0])
                .expect("the set's header is one this class admits");

            if let Some(kid) = text_member(&header, "kid") {
                assert_eq!(
                    protected_of(token),
                    format!("{},\"kid\":\"{kid}\"}}", direct().trim_end_matches('}')),
                    "{name}, which is this header and the one member this class does not write"
                );
                continue;
            }

            assert_eq!(protected_of(token), direct(), "{name}, the header");
            assert_eq!(
                sealed(
                    &fixed(&webcrypto::octets(vector, "/key/key"), "content key"),
                    &fixed(&webcrypto::octets(vector, "/randomness/iv"), "IV"),
                    &direct(),
                    "",
                    webcrypto::text(vector, "/payload").as_bytes(),
                )
                .expect("a vector's token is affordable"),
                token,
                "{name}"
            );
            written += 1;
        }
        assert!(
            written > 0,
            "the set seals `dir` tokens, and this is the loop that writes them again"
        );
    }

    /// The set's PBES2 token, written again out of the password, the salt, the
    /// content key and the IV it was sealed under.
    ///
    /// Three things are in that one string: PBKDF2 over RFC 7518 § 4.8.1.1's
    /// prefixed salt, AES Key Wrap under the derivation truncated to 128 bits,
    /// and a header whose `p2c` is a number rather than text. The count is the
    /// vector's own.
    #[cfg_attr(
        miri,
        ignore = "PBKDF2 at the iteration floor takes hours under Miri, and the vector is \
                  frozen at that count"
    )]
    #[test]
    fn webcrypto_jwe_vectors_reencrypt_to_the_same_token_from_the_same_randomness_under_pbes2() {
        let vector = webcrypto::vectors("jwe")
            .iter()
            .find(|vector| webcrypto::text(vector, "/key/kind") == "password")
            .expect("the set seals one token under a password");
        let name = webcrypto::text(vector, "/name");
        let token = webcrypto::text(vector, "/token");
        let iterations = vector
            .pointer("/randomness/p2c")
            .and_then(serde_json::Value::as_u64)
            .and_then(|count| u32::try_from(count).ok())
            .expect("the set writes its iteration count as a number");

        let cek = fixed(&webcrypto::octets(vector, "/randomness/cek"), "content key");
        let (protected, encrypted_key) = wrapped(
            webcrypto::text(vector, "/key/password").as_bytes(),
            &fixed(&webcrypto::octets(vector, "/randomness/p2s"), "PBES2 salt"),
            &cek,
            iterations,
        )
        .expect("a derived key is one of the two widths the wrap takes");
        assert_eq!(protected, protected_of(token), "{name}, the header");

        assert_eq!(
            sealed(
                &cek,
                &fixed(&webcrypto::octets(vector, "/randomness/iv"), "IV"),
                &protected,
                &encrypted_key,
                webcrypto::text(vector, "/payload").as_bytes(),
            )
            .expect("a vector's token is affordable"),
            token,
            "{name}"
        );
    }

    /// Both `ECDH-ES` tokens in the set, written again out of the recipient's
    /// own public key and the ephemeral pair WebCrypto drew.
    ///
    /// The randomness here is a key pair rather than a value, which is why
    /// [`ephemeral`] takes a PKCS#8 instead of drawing one: handed the
    /// vector's pair, the `epk` is the set's `epk`, and the token then holds
    /// the Concat KDF, the JWK writer's member order and the empty
    /// encrypted-key segment to another implementation's answer at once.
    #[test]
    fn webcrypto_jwe_vectors_reencrypt_to_the_same_token_from_the_same_randomness_under_ecdh_es() {
        let mut written = 0;
        for vector in webcrypto::vectors("jwe") {
            if webcrypto::text(vector, "/key/kind") != "keyPair" || too_slow_for_miri(vector) {
                continue;
            }
            let name = webcrypto::text(vector, "/name");
            let token = webcrypto::text(vector, "/token");
            let kind = curve(webcrypto::text(vector, "/key/curve"));
            let theirs = PublicKey::read(
                &webcrypto::octets(vector, "/key/public"),
                kind,
                KeyFormat::Raw,
            )
            .unwrap_or_else(|_| panic!("{name}, whose recipient key is a point on its curve"));

            let (protected, cek) = ephemeral(
                &theirs,
                &webcrypto::octets(vector, "/randomness/ephemeralPkcs8"),
            )
            .expect("the set's ephemeral pair agrees with its recipient");
            assert_eq!(protected, protected_of(token), "{name}, the header");
            assert_eq!(
                sealed(
                    &cek,
                    &fixed(&webcrypto::octets(vector, "/randomness/iv"), "IV"),
                    &protected,
                    "",
                    webcrypto::text(vector, "/payload").as_bytes(),
                )
                .expect("a vector's token is affordable"),
                token,
                "{name}"
            );

            // The read half against the write half's own answer: the ring
            // entry holding the recipient's pair agrees on the content key
            // with the agreement that sealed under it, which is what makes
            // the refusals below `None` for the reason they say.
            let parts = segments(token).expect("the set writes compact tokens");
            let header = header_of(parts[0]).expect("the set's header passes the allow-list");
            assert!(
                matches!(
                    content_key(
                        USE_OWN,
                        &webcrypto::octets(vector, "/key/pkcs8"),
                        Some(kind),
                        &header,
                        parts[1],
                    ),
                    Ok(Some(found)) if found == cek
                ),
                "{name}, agreed again by the pair it was sealed for"
            );
            written += 1;
        }
        assert!(
            written > 0,
            "the set seals `ECDH-ES` tokens, and this is the loop that writes them again"
        );
    }

    /// One call of the member, as compiled code makes it, answering the token.
    fn encrypted(ctx: &mut nvs_runtime::Ctx, payload: Value, key: Value) -> String {
        let answer = owned(
            nvs_runtime::call(nvs_core_jwe_encrypt::HELPER, ctx, &[payload, key])
                .expect("every key here agrees on something and every payload is affordable"),
        );
        String::from_utf8(
            answer
                .get()
                .as_str_bytes()
                .expect("encrypt answers a string")
                .to_vec(),
        )
        .expect("a compact token is ASCII")
    }

    /// The member as a program calls it, under each of the three algorithms a
    /// key can name: the branch is the one the key's first slot picked, the
    /// token opens under a ring holding that same key, and two seals of one
    /// payload are two tokens because every call draws its own IV.
    ///
    /// The re-encryption tests above hold the seams to another implementation
    /// from fixed randomness. This is the half they cannot reach: the member
    /// drawing that randomness itself and choosing the seam from the key.
    // covers: Core\Jwe::encrypt
    #[test]
    fn encrypt_seals_under_the_algorithm_its_key_names_and_draws_a_fresh_iv_per_call() {
        let pair = webcrypto::vectors("jwe")
            .iter()
            .find(|vector| {
                webcrypto::text(vector, "/key/kind") == "keyPair" && !too_slow_for_miri(vector)
            })
            .expect("the set seals a token under a key pair");
        let kind = curve(webcrypto::text(pair, "/key/curve"));
        let cases = [
            (USE_SHARED, vec![7_u8; crypto::KEY_LEN], None, DIR),
            (USE_PASSWORD, b"correct horse".to_vec(), None, PBES2),
            (
                USE_OWN,
                webcrypto::octets(pair, "/key/pkcs8"),
                Some(kind),
                ECDH_ES,
            ),
        ];

        let mut ctx = nvs_runtime::Ctx::buffered();
        let text = "id=42; role=admin";
        let payload = OwnedValue::text(text);
        // Under Miri the `PBES2` case is left out, for `too_slow_for_miri`'s
        // reason. The `ECDH-ES` case seals once there: the IV is drawn after
        // the algorithm's branch, so `dir`'s two seals already test it, and a
        // second agreement and its opening are most of this test's Miri time.
        let cases = cases
            .iter()
            .filter(|(picked, ..)| !(cfg!(miri) && *picked == USE_PASSWORD));
        for (picked, material, kind, alg) in cases {
            let key = owned(built(*picked, material, kind.map_or(NO_KIND, KeyKind::tag)));
            let mut tokens = vec![encrypted(&mut ctx, payload.get(), key.get())];
            if !(cfg!(miri) && *picked == USE_OWN) {
                tokens.push(encrypted(&mut ctx, payload.get(), key.get()));
                assert_ne!(tokens[0], tokens[1], "{alg}: two seals drew one IV");
            }
            drop(key);

            for token in &tokens {
                let parts = segments(token).expect("encrypt writes five segments");
                assert!(
                    protected_of(token).starts_with(&format!(r#"{{"alg":"{alg}","enc":"{ENC}""#)),
                    "{alg}: {}",
                    protected_of(token)
                );
                assert_eq!(
                    parts[1].is_empty(),
                    *picked != USE_PASSWORD,
                    "{alg}: only PBES2 wraps a content key"
                );
                let opened = plaintext(&[(*picked, material.as_slice(), *kind)], token)
                    .expect("the payload is affordable")
                    .unwrap_or_else(|| panic!("{alg}: the key that sealed it does not open it"));
                assert_eq!(opened, text.as_bytes(), "{alg}");
            }
        }

        // A shared key one octet away opens nothing, so the round trip above is
        // the key's doing and not a token every ring opens.
        let key = owned(built(USE_SHARED, &[7_u8; crypto::KEY_LEN], NO_KIND));
        let token = encrypted(&mut ctx, payload.get(), key.get());
        let mut other = [7_u8; crypto::KEY_LEN];
        other[0] = 8;
        assert!(
            plaintext(&[(USE_SHARED, other.as_slice(), None)], &token)
                .expect("the payload is affordable")
                .is_none()
        );
        drop(key);
        drop(payload);
    }

    /// Every token the set refuses, refused here — the policy half and the
    /// authenticity half alike, and each one held against the key its own case
    /// names rather than against a key that opens nothing anyway.
    ///
    /// The assertion is `None` rather than a sentence because `None` is what
    /// the one sentence is made of: [`plaintext`] is the whole verdict and
    /// [`refused`] is its single call site, so every way of not being a token
    /// this ring opens reaches the caller as the same `RuntimeError` by
    /// construction rather than by each branch remembering to say the same
    /// thing (`rule:security/verification-throws-and-compares-in-constant-time`).
    /// `tests/conformance/core/jwe-refuses-every-unopenable-token-with-one-sentence.nvst`
    /// is the side that reads the sentence itself.
    #[test]
    fn webcrypto_jwe_refusal_vectors_are_all_refused_with_one_runtime_error() {
        for case in webcrypto::refusals("jwe") {
            let name = webcrypto::text(case, "/name");
            let (picked, material, kind) = ring_of(case);
            assert!(
                plaintext(
                    &[(picked, &material, kind)],
                    webcrypto::text(case, "/token")
                )
                .expect("a refusal is refused rather than charged for a plaintext")
                .is_none(),
                "{name}"
            );
        }
    }

    /// One call of `decrypt` over a ring of `keys`, answering the payload or
    /// the sentence the member left pending.
    ///
    /// The ring takes over each key's reference, so dropping it frees them;
    /// the token is borrowed and dropped here too.
    fn decrypted(
        ctx: &mut nvs_runtime::Ctx,
        token: &str,
        keys: Vec<Value>,
    ) -> Result<Vec<u8>, String> {
        let mut ring = nvs_runtime::NvsArray::new();
        for key in keys {
            ring.append(key);
        }
        let ring = owned(Value::array(ring));
        let token = OwnedValue::text(token);
        let answer = nvs_runtime::call(
            nvs_core_jwe_decrypt::HELPER,
            ctx,
            &[token.get(), ring.get()],
        );
        match answer {
            Ok(plain) => Ok(owned(plain)
                .get()
                .as_str_bytes()
                .expect("decrypt answers a string")
                .to_vec()),
            Err(_) => Err(ctx
                .take_pending()
                .map(std::borrow::Cow::into_owned)
                .expect("a refusal leaves its sentence pending")),
        }
    }

    /// The member as a program calls it: the ring is tried in order, so a
    /// token sealed under a key that is second in the ring still opens, and a
    /// ring without that key throws the one `RuntimeError` sentence.
    ///
    /// The three `LogicError`s are the ring's *shape*, and each is thrown
    /// before the token is read: every refusal below is handed a text that is
    /// no token at all, so a check that ran after the token was parsed would
    /// read the forgery sentence instead. The classes are pinned by
    /// `tests/hostile/core/Jwe/decrypt/01-forged-tokens-and-bad-rings.nvs`,
    /// which catches each by name.
    // covers: Core\Jwe::decrypt
    #[test]
    fn decrypt_tries_the_ring_in_order_and_refuses_a_ring_of_the_wrong_shape_first() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let old = [3_u8; crypto::KEY_LEN];
        let new = [4_u8; crypto::KEY_LEN];
        let shared = |octets: &[u8]| built(USE_SHARED, octets, NO_KIND);

        let payload = OwnedValue::text("id=42");
        let sealer = owned(shared(&new));
        let token = encrypted(&mut ctx, payload.get(), sealer.get());
        drop(sealer);
        drop(payload);

        // The key that sealed it is second; the first one does not open it,
        // and the ring goes on to the next.
        assert_eq!(
            decrypted(&mut ctx, &token, vec![shared(&old), shared(&new)]),
            Ok(b"id=42".to_vec())
        );
        let forged = decrypted(&mut ctx, &token, vec![shared(&old)])
            .expect_err("a ring without the sealing key opens nothing");
        assert!(
            forged.contains("is not a token any key in $keys opens"),
            "{forged}"
        );

        let not_a_token = "not a token";
        let empty = decrypted(&mut ctx, not_a_token, Vec::new()).expect_err("an empty ring");
        assert!(empty.contains("$keys is empty"), "{empty}");

        let recipient = built(USE_RECIPIENT, &[9_u8; 32], KeyKind::X25519.tag());
        let public = decrypted(&mut ctx, not_a_token, vec![shared(&new), recipient])
            .expect_err("a public key in the ring");
        assert!(public.contains("Core\\Jwe\\Key::recipient"), "{public}");

        let password = built(USE_PASSWORD, b"correct horse", NO_KIND);
        let crowded = decrypted(&mut ctx, not_a_token, vec![password, shared(&new)])
            .expect_err("a password beside another key");
        assert!(
            crowded.contains("a password ring holds exactly one"),
            "{crowded}"
        );

        // A password alone is a ring of the right shape, so the same text
        // reaches the token check and reads the forgery sentence.
        let password = built(USE_PASSWORD, b"correct horse", NO_KIND);
        let alone =
            decrypted(&mut ctx, not_a_token, vec![password]).expect_err("a text that is no token");
        assert!(
            alone.contains("is not a token any key in $keys opens"),
            "{alone}"
        );
    }

    /// A token whose tag holds and whose payload is not UTF-8 throws the
    /// `ParseError`, never a `string` built from those octets. `FF` never
    /// appears in UTF-8, and `C0 BC` is the overlong form of `<`. The member
    /// sees no other way in, because `encrypt` takes a `string`: this is a
    /// third party sealing to the same key. The next call on the same context
    /// opens a good token, so nothing was left broken.
    // covers: Core\Jwe::decrypt
    #[test]
    fn decrypt_throws_for_a_payload_that_opens_and_is_not_utf8() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let key = [6_u8; crypto::KEY_LEN];
        let iv = [7_u8; crypto::GCM_NONCE_LEN];
        let shared = || built(USE_SHARED, &key, NO_KIND);

        for payload in [&[0x61_u8, 0xFF][..], &[0xC0, 0xBC]] {
            let token = sealed(&key, &iv, &direct(), "", payload).expect("the seal fits");
            let thrown = decrypted(&mut ctx, &token, vec![shared()])
                .expect_err("octets that are not UTF-8 do not become a string");
            assert!(thrown.contains("is not valid UTF-8"), "{thrown}");
        }

        let token = sealed(&key, &iv, &direct(), "", b"id=42").expect("the seal fits");
        assert_eq!(
            decrypted(&mut ctx, &token, vec![shared()]),
            Ok(b"id=42".to_vec())
        );
    }

    /// One call of a one-argument constructor, answering the key or the
    /// sentence it left pending. The argument is freed here.
    fn constructed(
        ctx: &mut nvs_runtime::Ctx,
        member: nvs_runtime::Helper,
        argument: Value,
    ) -> Result<Value, String> {
        let answer = nvs_runtime::call(member, ctx, &[argument]);
        drop(owned(argument));
        answer.map_err(|_| {
            ctx.take_pending()
                .map(std::borrow::Cow::into_owned)
                .expect("a refusal leaves its sentence pending")
        })
    }

    /// `shared` takes exactly a key's length: the key it builds seals a token
    /// its own octets open, and a length one short, one long or empty throws a
    /// `LogicError` whose sentence names the length and never the octets.
    // covers: Core\Jwe\Key::shared
    #[test]
    fn shared_builds_a_dir_key_of_exactly_the_key_length_and_never_quotes_a_wrong_one() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let octets = [5_u8; crypto::KEY_LEN];
        let key = owned(
            constructed(
                &mut ctx,
                nvs_core_jwe_key_shared::HELPER,
                Value::bytes(NvsStr::new(&octets)),
            )
            .expect("a key of the right length builds"),
        );
        let payload = OwnedValue::text("cart=3");
        let token = encrypted(&mut ctx, payload.get(), key.get());
        drop(key);
        drop(payload);
        assert!(protected_of(&token).starts_with(&format!(r#"{{"alg":"{DIR}""#)));
        assert_eq!(
            plaintext(&[(USE_SHARED, octets.as_slice(), None)], &token)
                .expect("the payload is affordable"),
            Some(b"cart=3".to_vec())
        );

        for len in [0, crypto::KEY_LEN - 1, crypto::KEY_LEN + 1] {
            let wrong = vec![b'Z'; len];
            let refused = constructed(
                &mut ctx,
                nvs_core_jwe_key_shared::HELPER,
                Value::bytes(NvsStr::new(&wrong)),
            )
            .expect_err("a key of the wrong length");
            assert!(
                refused.contains(&format!("$key is {len} octets")),
                "{refused}"
            );
            assert!(
                !refused.contains("ZZ"),
                "the sentence quotes the key: {refused}"
            );
        }
    }

    /// `password` takes any text, the empty one and one outside ASCII
    /// included: the key it builds seals a `PBES2` token that the same text
    /// opens, and a text one character away does not.
    // covers: Core\Jwe\Key::password
    #[cfg_attr(
        miri,
        ignore = "PBKDF2 at the iteration floor takes hours under Miri, and every seal and \
                  open here runs it"
    )]
    #[test]
    fn password_builds_a_pbes2_key_from_any_text_and_only_that_text_opens_it() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let payload = OwnedValue::text("note");
        for password in ["", "correct horse", "pässwört 🔑"] {
            let key = owned(
                constructed(
                    &mut ctx,
                    nvs_core_jwe_key_password::HELPER,
                    Value::text(password),
                )
                .expect("every text is a password"),
            );
            let token = encrypted(&mut ctx, payload.get(), key.get());
            drop(key);
            assert!(
                protected_of(&token).starts_with(&format!(r#"{{"alg":"{PBES2}""#)),
                "{password:?}"
            );
            assert_eq!(
                plaintext(&[(USE_PASSWORD, password.as_bytes(), None)], &token)
                    .expect("the payload is affordable"),
                Some(b"note".to_vec()),
                "{password:?}"
            );
            let other = format!("{password}!");
            assert!(
                plaintext(&[(USE_PASSWORD, other.as_bytes(), None)], &token)
                    .expect("the payload is affordable")
                    .is_none(),
                "{password:?} opened under {other:?}"
            );
        }
        drop(payload);
    }

    /// Whoever has a password token can guess the password offline. The count in
    /// the header is the cost of one guess, and no round trip shows a low one.
    #[cfg_attr(miri, ignore = "PBKDF2 at this count takes hours under Miri")]
    #[test]
    fn a_password_token_is_written_at_owasps_count() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let key = owned(
            constructed(
                &mut ctx,
                nvs_core_jwe_key_password::HELPER,
                Value::text("correct horse"),
            )
            .expect("every text is a password"),
        );
        let payload = OwnedValue::text("note");
        let token = encrypted(&mut ctx, payload.get(), key.get());
        let header: serde_json::Value =
            serde_json::from_str(&protected_of(&token)).expect("the header is JSON");
        let count = header["p2c"].as_u64().expect("the count is a number");
        assert!(count >= 600_000, "{count} iterations");
    }

    /// A fresh `Core\Crypto\KeyPair` object of `kind`, and the PKCS#8 it holds.
    fn pair(ctx: &mut nvs_runtime::Ctx, kind: KeyKind) -> (Value, Vec<u8>) {
        let der = crypto::generated_pkcs8(ctx, kind, "test").expect("the kind generates");
        let der = der.to_vec();
        let object = crate::instance::build(
            &crypto::KEY_PAIR,
            [Value::bytes(NvsStr::new(&der)), Value::int(kind.tag())],
        );
        (object, der)
    }

    /// The public half of `pair`, as `$pair->publicKey()` answers it.
    fn public_of(ctx: &mut nvs_runtime::Ctx, pair: Value) -> Value {
        nvs_runtime::call(
            crypto::nvs_core_crypto_key_pair_public_key::HELPER,
            ctx,
            &[pair],
        )
        .expect("every generated pair has a public half")
    }

    /// `recipient` takes the public half of a `P256` or `X25519` pair: the key
    /// it builds seals an `ECDH-ES` token that this pair's PKCS#8 opens and
    /// another pair of the same curve does not. An `Ed25519` public key throws
    /// the `LogicError` naming `recipient`.
    // covers: Core\Jwe\Key::recipient
    #[test]
    fn recipient_seals_to_one_public_key_and_refuses_a_key_that_only_signs() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let payload = OwnedValue::text("card=4111");
        for kind in agreeing_kinds() {
            let (mine, der) = pair(&mut ctx, kind);
            let (theirs, other) = pair(&mut ctx, kind);
            let public = public_of(&mut ctx, mine);
            let key = constructed(&mut ctx, nvs_core_jwe_key_recipient::HELPER, public)
                .expect("an agreement key builds");
            let token = encrypted(&mut ctx, payload.get(), key);
            drop(owned(key));
            drop(owned(mine));
            drop(owned(theirs));
            assert!(
                protected_of(&token).starts_with(&format!(r#"{{"alg":"{ECDH_ES}""#)),
                "{kind:?}"
            );
            assert_eq!(
                plaintext(&[(USE_OWN, &der, Some(kind))], &token)
                    .expect("the payload is affordable"),
                Some(b"card=4111".to_vec()),
                "{kind:?}"
            );
            assert!(
                plaintext(&[(USE_OWN, &other, Some(kind))], &token)
                    .expect("the payload is affordable")
                    .is_none(),
                "{kind:?}: another pair opened the token"
            );
        }
        drop(payload);

        // `ring` derives an Ed25519 public key in C and assembly, which Miri
        // cannot interpret, so there the test ends before the refusal.
        if cfg!(miri) {
            return;
        }
        let (signing, _) = pair(&mut ctx, KeyKind::Ed25519);
        let public = public_of(&mut ctx, signing);
        drop(owned(signing));
        let refused = constructed(&mut ctx, nvs_core_jwe_key_recipient::HELPER, public)
            .expect_err("an Ed25519 key agrees on nothing");
        assert!(
            refused
                .starts_with("Core\\Jwe\\Key::recipient(): ECDH-ES agrees over P-256 and X25519"),
            "{refused}"
        );
    }

    /// `own` takes a `P256` or `X25519` pair: the key it builds holds that
    /// pair's PKCS#8, so it opens a token sealed to the pair's public half and
    /// seals one only this pair opens. An `Ed25519` pair throws the
    /// `LogicError` naming `own`.
    // covers: Core\Jwe\Key::own
    #[test]
    fn own_opens_what_was_sealed_to_its_pair_and_refuses_a_pair_that_only_signs() {
        let mut ctx = nvs_runtime::Ctx::buffered();
        let payload = OwnedValue::text("order=1042");
        for kind in agreeing_kinds() {
            let (mine, der) = pair(&mut ctx, kind);
            let (theirs, other) = pair(&mut ctx, kind);
            let public = public_of(&mut ctx, mine);
            let sending = constructed(&mut ctx, nvs_core_jwe_key_recipient::HELPER, public)
                .expect("an agreement key builds");
            let received = encrypted(&mut ctx, payload.get(), sending);
            let key = constructed(&mut ctx, nvs_core_jwe_key_own::HELPER, mine)
                .expect("an agreement pair builds");
            let sealed = encrypted(&mut ctx, payload.get(), key);
            drop(owned(sending));
            drop(owned(key));
            drop(owned(theirs));
            for token in [&received, &sealed] {
                assert_eq!(
                    plaintext(&[(USE_OWN, &der, Some(kind))], token)
                        .expect("the payload is affordable"),
                    Some(b"order=1042".to_vec()),
                    "{kind:?}"
                );
                assert!(
                    plaintext(&[(USE_OWN, &other, Some(kind))], token)
                        .expect("the payload is affordable")
                        .is_none(),
                    "{kind:?}: another pair opened the token"
                );
            }
        }
        drop(payload);

        let (signing, _) = pair(&mut ctx, KeyKind::Ed25519);
        let refused = constructed(&mut ctx, nvs_core_jwe_key_own::HELPER, signing)
            .expect_err("an Ed25519 pair agrees on nothing");
        assert!(
            refused.starts_with("Core\\Jwe\\Key::own(): ECDH-ES agrees over P-256 and X25519"),
            "{refused}"
        );
    }
}
