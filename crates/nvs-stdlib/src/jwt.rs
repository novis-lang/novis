//! `Core\Jwt` — `rule:security/protocol-roster`
//! 's fourth roster entry, and the one whose historical failures are all
//! failures of *choice*: an algorithm chosen by the token, an expiry chosen by
//! a flag, a verdict chosen by a falsy return.
//!
//! `rule:security/protocol-roster` places the class, and three rules hold it:
//! `rule:security/algorithm-comes-from-the-key`,
//! `rule:security/jwt-expiry-is-mandatory` and
//! `rule:security/verification-throws-and-compares-in-constant-time`. What belongs here
//! is why each of them ends up as a property of a signature rather than as a
//! check inside a body, what a claim is on the way in and on the way out, and
//! what this entry deliberately refuses to carry.
//!
//! # The algorithm comes from the key, and the key is the only thing that names it
//!
//! `rule:security/algorithm-comes-from-the-key` asks that `alg` be "checked against the key's
//! algorithm and rejected on mismatch; never consulted to select one". This
//! class holds it by having no `alg` parameter at all: the value in
//! [`nvs_core_jwt_sign`]'s `$key` slot **is** the choice, and there is no
//! second argument that could disagree with it. A `secret bytes` is
//! HMAC-SHA-256 through [`crate::hash::hmac_sha256`], under the key
//! `Core\Crypto::generateKey()` already answers; a `Core\Crypto\KeyPair` is
//! the one JWS algorithm its kind can carry, which [`pair_alg`] is the whole
//! of — a total function of a kind settled when the pair was read, rather
//! than a lookup a call site steers.
//!
//! [`nvs_core_jwt_verify`] reads a header's `alg` only to **compare** it
//! against [`ALG`], and the comparison's failure is a refusal. There is no
//! code path in which a string out of a token reaches a `match`, so `alg:
//! none` and the RS256→HS256 confusion are not defended against here, they
//! are unwritable. That member takes a shared key alone, so a token signed
//! under a pair is not one it reads at all; [`nvs_core_jwt_verify_issued`] is
//! the asymmetric half of the same rule, comparing a header's `alg` against
//! [`pair_alg`] of the kind the key it *found* was read as.
//!
//! That is also why no member takes a `Digest`. `Core\Hash::hmac` takes one
//! because a program choosing a digest for its own protocol is choosing
//! nothing an attacker supplied; a JWT's algorithm field is attacker-supplied
//! by construction, and a member that accepted the caller's choice would have
//! put the same string back within one call site of the token it came from.
//!
//! # The header is written, sorted, and four members wide at most
//!
//! [`header_of`] writes `{alg, jwk?, kid?, typ}` — members sorted, no
//! whitespace — so a token this class signs is reproducible byte for byte
//! wherever the signature algorithm is itself deterministic, and can be held
//! to a frozen interoperability vector rather than only round-tripped against
//! this module. [`HEADER`] is what that function answers for a shared key and
//! an empty bag, written out so the bytes this class signs are visible in the
//! file, and `the_default_header_is_the_written_constant` holds the two
//! together.
//!
//! The trailing bag is the whole of what a caller may put in a header. `kid`
//! names the key for a recipient holding several, `typ` is the member RFC 9068
//! spells `at+jwt`, and `embedKey` writes the pair's public half as RFC 7638's
//! minimal JWK under `jwk` — what a DPoP proof carries. There is no option for
//! `alg`, none for a header member the two halves of the roster do not read,
//! and `embedKey` under a shared key is a `LogicError`: a shared secret has no
//! public half, and a member that wrote one anyway would be inventing exactly
//! the key-in-the-token shape `rule:security/algorithm-comes-from-the-key` removes.
//!
//! # Expiry is not optional at either end
//!
//! `rule:security/jwt-expiry-is-mandatory` makes a token without `exp`, or past it, fail
//! verification with no flag to disable the check. This class holds it twice.
//! [`nvs_core_jwt_verify`] refuses a payload carrying no `exp`, and every
//! member that signs takes the lifetime as a **positional `Duration`** and
//! writes `exp` itself through [`registered_pair`] — so a caller cannot forget
//! it, cannot pass it as an option they leave out, and cannot supply their own:
//! `exp` and `iat` among the claims are a `LogicError` naming the parameter
//! that owns them, whichever shape those claims arrived in. A token
//! this class signs is one this class verifies, which is not true of a design
//! where the caller assembles the registered claims.
//!
//! `nbf` is not written and not checked. It is a *third* clock rule to reason
//! about for the one case `exp` does not already cover — a token minted early
//! — and `rule:security/algorithm-comes-from-the-key` names only expiry. A program that needs it can put a
//! claim of its own in and compare it.
//!
//! # Verification returns claims or throws
//!
//! [`crate::csrf::nvs_core_csrf_verify`] answers `bool`, and this member
//! throws. The two are not inconsistent: a CSRF check asks a question whose
//! interesting answer is `false` on an ordinary request, while a JWT
//! verification's only useful continuation is *with the claims*, and a member
//! answering `?array` would put the entire failure surface behind a `??` that
//! a loose comparison can flatten.
//! `rule:security/verification-throws-and-compares-in-constant-time` says so directly, and it
//! is the same reasoning `rule:core-classes/regex-two-tiers` applies to a budget exhaustion.
//!
//! Every way of not being a token this key signed is **one sentence**: three
//! dot-separated parts or not, a header that is not JSON, an `alg` that is not
//! ours, a signature under another key, a tampered payload. A forger learns
//! nothing from which half failed. Expiry is the deliberate exception, and it
//! is safe to distinguish precisely because it is checked *after* the
//! signature: only the holder of a genuinely signed token ever sees it, and
//! telling them to log in again rather than that they are being attacked is
//! the whole reason an application catches this at all.
//!
//! # A claim is text, and that is what this entry spends
//!
//! [`nvs_core_jwt_verify`] answers `array<tainted string>` — `rule:security/verification-does-not-launder`'s
//! qualifier, spelled in the row itself as
//! [`crate::registry::CoreTy::TaintedStr`] rather than left to a
//! `Qual::Contagious` that would only have tainted the claims when the *token*
//! was already tainted. Whether the token was written as a literal has nothing
//! to do with whether the issuer is trusted, which is
//! `rule:security/verification-does-not-launder`'s point.
//!
//! The qualifier is what fixes the element type. `nvs_types` defines
//! `tainted` over `string` and `bytes` and over nothing else, so there is no
//! `tainted array<mixed>` to answer with; an `array<mixed>` of claims would
//! hand the program a value that had visibly been verified and invisibly been
//! laundered. So every claim comes back as text: a JSON string as itself, a
//! number in its own spelling, `true`/`false` as those words. **A claim whose
//! value is `null`, an object or an array is refused**, per
//! `rule:errors/ambiguous-input-refused`
//! — rendering a nested object as its JSON text would invent a spelling
//! nothing else in this crate reads back, and `null` and `""` have no honest
//! distinction once both are text.
//!
//! **What that spends** is interoperability with issuers whose tokens carry
//! structured claims — a directory server's role table is the usual one. It
//! buys a surface on which a claim cannot reach a sink unlaundered, which is
//! the security half of the trade and so the one that wins here. The
//! widening is a qualifier that survives a shape: a decoder carrying `tainted`
//! through into a declared shape lets a member answer that shape and keep
//! `rule:security/verification-does-not-launder`, which is the ground
//! `Core\Json::decodeAs<T>` already stands on and which a reader of a
//! third-party token is written onto rather than this member.
//!
//! **The two members that sign are split on exactly that promise.**
//! [`nvs_core_jwt_sign`] takes `array<string>` for the reason above read from
//! the other side: both halves of the shared-key round trip agree about what a
//! claim is, so a token this class signs under a shared key never trips the
//! refusal above. [`nvs_core_jwt_sign_object`] takes an `object` and a key
//! pair, which is a token for somebody else's verifier — its claims are
//! written as `Core\Json::encode` writes them, and what that party accepts is
//! not this module's to promise. The split is what keeps the agreement in the
//! one direction it is about: a structured payload cannot be signed under a
//! shared key at all, so the member that reads a token back still only ever
//! meets the text claims `sign` wrote.
//!
//! `$claims` there is spelled `object` rather than `mixed`, so a value that is
//! not structured is refused where the call is written and the body owes no
//! sentence about one — [`crate::registry::CoreTy::Object`] is the home of
//! that choice. A claims shape built out of a request reaches it carrying the
//! per-field qualifiers `rule:security/tainted-qualifier` distributed onto it,
//! which is why a parameter that is neither `string` nor `bytes` needs no
//! classification of its own.
//!
//! # A token another party issued is checked in one order, and the line is the signature
//!
//! [`nvs_core_jwt_verify_issued`] is the member for a token this program did
//! not sign, and every rule it holds is a rule about *order*. Shape, header
//! policy, key, signature — and then the clock and the registered claims, which
//! are reached only under a signature that held. Everything before that line
//! answers with [`not_issued`]'s one sentence, because a forger chooses all of
//! it and telling one forgery from another is an oracle; everything after it
//! may name the claim, because the only reader who gets there is holding a
//! token the issuer really signed.
//!
//! **The header is read to refuse and to compare, never to choose.**
//! [`REFUSED_HEADER`] is a deny-list rather than an allow-list, and that is the
//! one place this member is deliberately looser than [`crate::jwe`]: an issuer
//! sends hints a verifier does not read, and refusing what is merely unknown
//! refuses real ID tokens. What is refused is what a verifier would have to
//! *act* on — a key or a fetch the token brought, an extension it would have to
//! understand, a payload that is not the one segment it looks like.
//!
//! **A key is found, never tried.** A `kid` is a lookup into the set and selects
//! nothing else, and a token carrying none is answered only by a set holding
//! exactly one key. So a token costs at most one signature check whatever the
//! set holds, which is what keeps an RSA verification off a request's budget
//! however many keys an issuer publishes.
//!
//! **The claims come back as a type, not as a table.** The payload is handed to
//! [`crate::json::decode_as`], so what a token may say is exactly what a JSON
//! document may say, and `rule:security/derived-codec-qualifiers` has already
//! made the call site declare `tainted` on every text field reachable from the
//! written type. That is how
//! `rule:security/verification-does-not-launder` survives a structured answer
//! without flattening every claim to text, which is the trade [`CLAIM`] makes
//! for the member above it.
//!
//! **`leeway` widens the window and never removes it.** It is bounded at
//! [`MAX_LEEWAY`] and refused below zero, because it is the one option here that
//! makes an expired token verify and `rule:security/jwt-expiry-is-mandatory`
//! leaves no room for a flag that removes the check.
//!
//! # A key set is an admission, and the two ways a document fails are not one
//!
//! [`KEY_SET`] is the second class here: the keys another party publishes, read
//! once out of a JWKS document and held so a token can be checked against the
//! one key its `kid` names. Reading it is where every decision about those keys
//! is made, so nothing downstream ever asks a question about a key again.
//!
//! A document fails in two ways that are deliberately different answers. A key
//! this roster has no use for — one marked for encryption, one of a kind or
//! under an algorithm outside `rule:security/protocol-roster`'s closed set — is
//! **skipped**, because a real JWKS carries keys for purposes we do not serve
//! and refusing the set over one of them would make every rotation an outage. A
//! document that is *wrong* — a private member where a public key goes, an RSA
//! key under [`crypto::MIN_RSA_BITS`], two keys under one name, an algorithm a
//! key's kind cannot carry — is **refused whole**, because it means the program
//! is pointed at something it should not be reading keys from at all.
//!
//! That refusal names what was wrong, where [`refused`] names nothing. The
//! reader of one is the operator who configured the URL, not a forger: a
//! document is fetched by this program, so there is no attacker on the other
//! end of the message to learn which check failed.
//!
//! **An RSA key is the one kind whose algorithm the key does not carry.** RS256
//! and PS256 are one key type under two schemes, so a key with no `alg` is read
//! under the `rsaScheme` option or refused — never guessed, which is
//! `rule:security/algorithm-comes-from-the-key` at the one place a kind is
//! genuinely ambiguous. A key's own `alg` always wins over the option.
//!
//! **What a set holds** is one slot, and a slot holds one value, so the
//! admitted keys are written into a single `bytes` in [`framed`]'s layout and
//! read back by [`keys_in`]. What is stored is each key's
//! `SubjectPublicKeyInfo` — a little over a kilobyte for RSA at
//! [`crypto::MAX_RSA_BITS`] and under a hundred octets for a curve — under the
//! `kid` the document gave it, so at [`MAX_KEYS`] keys a set is a few kilobytes
//! held for as long as the program holds the object, and nothing is held
//! between calls.
//!
//! # Constant time
//!
//! The signature comparison is `subtle::ConstantTimeEq` over the whole tag, on
//! [`crate::hash`]'s reasoning, which is that module's own doc. No member here
//! hands back a tag, a key or a signing input, which is `rule:security/algorithm-comes-from-the-key`'s "no API
//! exposes the raw value for the caller to compare themselves" for this entry.

use std::borrow::Cow;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use subtle::ConstantTimeEq as _;

use nvs_runtime::budget::ByteWriter;
use nvs_runtime::{Fault, NvsArray, NvsStr, Tag, ThrownClass, Value};

use crate::crypto::{self, KeyFormat, KeyKind, PrivateKey, PublicKey};
use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

/// [`crate::fuzz`]'s door to the private readers of this module.
#[path = "fuzz/jwt.rs"]
pub(crate) mod fuzz_door;

/// The class name, once, for the messages that all name it.
const NAME: &str = r"Core\Jwt";

/// The one algorithm, in JWS's own spelling.
///
/// A constant rather than a match arm because it is only ever *compared*: the
/// module doc's own section is the home of why a `match` over this field is
/// the thing `rule:security/algorithm-comes-from-the-key` exists to prevent.
const ALG: &str = "HS256";

/// The JWS algorithm a pair of each kind carries, and `None` for the one kind
/// that signs nothing.
///
/// A function of the kind alone, which is the kind the pair was *read* as: the
/// module doc's first section is the home of why that is the whole of
/// `rule:security/algorithm-comes-from-the-key` for the asymmetric half. RSA's
/// two spellings are two kinds rather than one kind and a scheme argument, for
/// the reason [`crate::crypto::KeyKind`] gives.
const fn pair_alg(kind: KeyKind) -> Option<&'static str> {
    match kind {
        KeyKind::P256 => Some("ES256"),
        KeyKind::Ed25519 => Some("EdDSA"),
        KeyKind::RsaPkcs1 => Some("RS256"),
        KeyKind::RsaPss => Some("PS256"),
        KeyKind::X25519 => None,
    }
}

/// The `typ` a token carries unless the bag names another.
///
/// Written because RFC 7519 § 5.1 recommends it, and **not** checked on the way
/// in, because RFC 9068's access tokens spell it `at+jwt` and refusing those
/// would be this class inventing a rule `rule:security/protocol-roster` does not have.
const TYP: &str = "JWT";

/// The header a token signed under a shared key with an empty bag carries, byte
/// for byte.
///
/// Written out rather than assembled, so the bytes that get signed and the
/// bytes a reader of this file sees are the same bytes. [`header_of`] is what
/// actually writes one, and `the_default_header_is_the_written_constant` holds
/// this spelling and that function's answer together.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the written spelling is the pin, and the pin is what the test reads"
    )
)]
const HEADER: &str = r#"{"alg":"HS256","typ":"JWT"}"#;

/// The shortest key HS256 accepts — RFC 7518 § 3.2's "a key of the same size
/// as the hash output", which is 256 bits.
///
/// A *minimum* rather than [`crate::crypto`]'s exact length, and that is the
/// one place this class parts company with the rest of the roster. Every other
/// entry keys a construction of ours, so it may insist on the 32 octets
/// `Core\Crypto::generateKey()` answers; a JWT is an interchange format, and
/// the shared secret on the other side of it belongs to a service that was
/// never going to ask us what length to make it.
const MIN_KEY_LEN: usize = 32;

/// The key `verify` takes: a shared secret and nothing else.
const KEY: CoreTy = crate::keyring::KEY;

/// The key `sign` takes, which is the whole of its algorithm choice.
///
/// The secret arm is written [`CoreTy::SecretBlob`] rather than
/// `CoreTy::SecretBytes` because the registry's unclassified-parameter audit
/// walks a union's members and reads the bare spelling as unclassified.
const SIGN_KEY: CoreTy = CoreTy::Union(&[KEY, CoreTy::Instance(crypto::KEY_PAIR_NAME)]);

/// `sign`'s trailing bag — the whole of what a caller may put in a header, and
/// the module doc's *the header is written* section is the home of each.
const SIGN_OPTIONS: &[CoreOption] = &[
    // Neutral for the claims' reason: a header member is base64 and a dot by
    // the time it leaves, so it carries no argument's `tainted` into a sink.
    CoreOption {
        name: "kid",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "typ",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "embedKey",
        ty: CoreTy::Bool,
        default: Const::Bool(false),
    },
];

/// One verified claim, as `rule:security/verification-does-not-launder` requires it back.
const CLAIM: CoreTy = CoreTy::TaintedStr;

/// The keys `verifyIssued` checks a token against: a set to find one in by
/// `kid`, or the single key the program was handed directly.
///
/// Both arms are a key that has already been read, so the algorithm is settled
/// before the token is looked at — `rule:security/algorithm-comes-from-the-key`
/// crossing into this member as a type rather than as an argument.
const VERIFY_KEYS: CoreTy = CoreTy::Union(&[
    CoreTy::Instance(KEY_SET_NAME),
    CoreTy::Instance(crypto::PUBLIC_KEY_NAME),
]);

/// The longest token `verifyIssued` looks at, in octets, checked before the
/// first segment is decoded.
///
/// An ID token carrying a name, an email and a handful of registered claims is
/// a few hundred octets, and the header parameters that make a real token large
/// — a certificate chain under `x5c` — are refused outright by
/// [`REFUSED_HEADER`]. So the cap is reached only by something that is not a
/// token, and reaching it costs one length comparison rather than a base64
/// decode and a parse.
const MAX_TOKEN_LEN: usize = 8 * 1024;

/// The header parameters a token another party issued may not carry.
///
/// A key or a fetch the token brings with it (`jwk`, `jku`, `x5u`, `x5c`), an
/// extension a verifier would have to understand to be safe (`crit`), and a
/// payload that is not the one segment it looks like (`b64`, `zip`, `cty`).
/// `zip` is a decompression bomb and the URL-bearing ones are outbound
/// requests a token got this program to make.
///
/// Every other member is **ignored**, which is looser than
/// [`crate::jwe`]'s allow-list on purpose: an issuer sends hints such as `x5t`
/// and `nonce`, and a verifier refusing what it does not read refuses real ID
/// tokens.
const REFUSED_HEADER: &[&str] = &["jku", "x5u", "x5c", "jwk", "crit", "b64", "zip", "cty"];

/// The `leeway` a call that names none gets, in seconds — RFC 7519 § 4.1.4's
/// "small leeway, no more than a few minutes", at the small end of it.
const DEFAULT_LEEWAY: i64 = 60;

/// The widest `leeway` a call may ask for, in seconds.
///
/// A bound rather than a caller's choice because leeway is the one knob here
/// that makes an expired token verify, and five minutes is already wider than
/// any clock a server has business disagreeing with. A caller wanting more is
/// asking for the check `rule:security/jwt-expiry-is-mandatory` refuses to have
/// a flag for.
const MAX_LEEWAY: i64 = 300;

/// `verifyIssued`'s trailing bag — what a verifier may relax, and what it may
/// additionally require.
///
/// Nothing here selects an algorithm or a key, which is the whole of why the
/// bag is safe to widen later: every option is a bound on a claim the token
/// already carries.
const VERIFY_ISSUED_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "leeway",
        ty: CoreTy::Instance(crate::time::DURATION_NAME),
        default: Const::Null,
    },
    // Neutral for the header bag's reason: each of these is *compared* against
    // a claim and written into nothing, so no byte of an argument crosses back
    // out in the answer.
    CoreOption {
        name: "typ",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "nonce",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "maximumAge",
        ty: CoreTy::Instance(crate::time::DURATION_NAME),
        default: Const::Null,
    },
];

/// `rule:security/protocol-roster`'s fourth roster entry: the two ways of
/// signing a token, and the one way of reading back a token this program
/// signed under a shared key.
///
/// `rule:security/protocol-roster`'s fourth roster entry, and the only one
/// of the five whose wire format was designed elsewhere, so [`crate::jwt`]
/// is the one class here that reads a field an attacker wrote. Its own
/// module doc is the home of why `alg` is only ever compared, why the
/// expiry is a positional `Duration` rather than a claim, and why a claim
/// comes back as `tainted string`.
// rank: 980
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "sign",
            names: &["claims", "lifetime", "key"],
            // The claims are neutral: the token is base64 and a dot, so it
            // carries no argument's `tainted` into any sink, exactly as
            // `Core\Csrf::issue`'s answer does not.
            params: &[
                CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
                CoreTy::Instance(crate::time::DURATION_NAME),
                SIGN_KEY,
                CoreTy::Options(SIGN_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_jwt_sign",
            doc: Some(&SIGN_DOC),
        },
        CoreMethod {
            name: "signObject",
            names: &["claims", "lifetime", "key"],
            // `object` rather than `mixed`, which is the whole of the
            // difference between this member and a `sign` widened by a union:
            // a value that is not structured is refused where the call is
            // written. The claims are neutral for the row above's reason, and
            // the shape they arrive in carries its own fields' qualifiers,
            // which is `rule:security/tainted-qualifier`'s distribution rather
            // than anything this row says.
            params: &[
                CoreTy::Object,
                CoreTy::Instance(crate::time::DURATION_NAME),
                CoreTy::Instance(crypto::KEY_PAIR_NAME),
                CoreTy::Options(SIGN_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Derived,
            symbol: "nvs_core_jwt_sign_object",
            doc: Some(&SIGN_OBJECT_DOC),
        },
        CoreMethod {
            name: "verify",
            names: &["token", "key"],
            // The token is neutral on the way in and the claims are `tainted`
            // on the way out whatever it was — the module doc's *a claim is
            // text* section is the home of why that is a promise rather than a
            // classification, and `rule:security/verification-does-not-launder` is the rule.
            params: &[CoreTy::Text(Qual::Neutral), KEY],
            defaults: &[],
            return_ty: CoreTy::Array(&CLAIM),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwt_verify",
            doc: Some(&VERIFY_DOC),
        },
        CoreMethod {
            name: "verifyIssued",
            names: &["token", "keys", "issuer", "audience"],
            // Every parameter is neutral, and for `verify`'s reason rather than
            // because nothing of the token reaches the answer: the claims come
            // back inside a `T` whose text fields the call site has already been
            // made to declare `tainted`
            // (`rule:security/derived-codec-qualifiers`), so the qualifier is
            // carried by the written type and not by this row. `$issuer`,
            // `$audience` and the bag's two strings are compared and written
            // into nothing at all.
            params: &[
                CoreTy::Text(Qual::Neutral),
                VERIFY_KEYS,
                CoreTy::Text(Qual::Neutral),
                CoreTy::Text(Qual::Neutral),
                CoreTy::Options(VERIFY_ISSUED_OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Written("T"),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_jwt_verify_issued",
            doc: Some(&VERIFY_ISSUED_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\Jwt`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Signs and checks JSON Web Tokens (JWT). `sign` and `signObject` write a token that \
            always expires. `verify` checks a token your own program signed, and `verifyIssued` \
            checks a token from another service. Both throw an error when the token is not valid.",
};

/// `Core\Jwt::sign`'s reference card — `rule:core-api/reference-card`.
const SIGN_DOC: MethodDoc = MethodDoc {
    short: "Signs `$claims` into a JWT that expires `$lifetime` from now. `$key` signs the token, \
            and the key decides the algorithm. This method always writes the expiry, so every \
            token it returns has one.",
    params: &[
        ParamDoc {
            name: "claims",
            desc: "The claims for the token, by name. This method writes `exp` and `iat`, so \
                   `$claims` may not contain them. Every other claim goes into the token \
                   unchanged.",
            shape: &[],
        },
        ParamDoc {
            name: "lifetime",
            desc: "How long the token is valid, such as `15m`, `1h` or `7d`. It must be greater \
                   than zero. A token that is already expired is a bug in the program.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "A shared secret of at least 32 bytes, which signs with HS256. \
                   `Core\\Crypto::generateKey()` returns one. A longer secret that you share with \
                   another service also works. The key can also be a `Core\\Crypto\\KeyPair`. It \
                   signs with ES256, EdDSA, RS256 or PS256, depending on its kind. There is no \
                   algorithm parameter, because the key decides the algorithm.",
            shape: &[],
        },
        ParamDoc {
            name: "kid",
            desc: "The key's name, written into the header. Use it when the receiver has several \
                   keys. By default there is no `kid`. The value is written exactly as given. It \
                   does not choose which key signs the token.",
            shape: &[],
        },
        ParamDoc {
            name: "typ",
            desc: "The header's `typ`. It is `JWT` if you leave it out. RFC 9068's access tokens \
                   use `at+jwt`.",
            shape: &[],
        },
        ParamDoc {
            name: "embedKey",
            desc: "Writes the public key of the pair into the header, as a minimal JWK (RFC \
                   7638). A DPoP proof needs this. It is off by default. With a shared secret it \
                   throws an error, because a secret has no public key.",
            shape: &[],
        },
    ],
    ret: "The token as a string: a header, a payload and a signature in base64url, joined by two \
          dots. You can put it in a header, a query string or a JSON body without escaping.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`$key` is a secret shorter than 32 bytes, or an `X25519` pair, which cannot \
                   sign. `{ embedKey: true }` is used with a shared secret. `$lifetime` is zero or \
                   negative. `$claims` contains `exp` or `iat`, or an entry without a name.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The process does not have enough memory for the token.",
        },
    ],
};

/// `Core\Jwt::signObject`'s reference card — `rule:core-api/reference-card`.
const SIGN_OBJECT_DOC: MethodDoc = MethodDoc {
    short: "Signs a shape or an object `$claims` into a JWT that expires `$lifetime` from now. \
            A key pair signs it, and the pair decides the algorithm. The claims are written the \
            way `Core\\Json::encode` writes them, with `iat` and `exp` added at the end.",
    params: &[
        ParamDoc {
            name: "claims",
            desc: "A shape, or an object of a class with `#[Core\\Json\\Derive]`. It is encoded as \
                   a JSON object. This method writes `exp` and `iat`, so `$claims` may not \
                   contain them. A value that cannot be encoded as JSON is a bug in the program.",
            shape: &[],
        },
        ParamDoc {
            name: "lifetime",
            desc: "How long the token is valid, such as `15m`, `1h` or `7d`. It must be greater \
                   than zero. A token that is already expired is a bug in the program.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "A `Core\\Crypto\\KeyPair`. It signs with ES256, EdDSA, RS256 or PS256, \
                   depending on its kind. A shared secret is not allowed here. A token with these \
                   claims is for another service, and `Core\\Jwt::verify` reads only the string \
                   claims that `sign` writes.",
            shape: &[],
        },
        ParamDoc {
            name: "kid",
            desc: "The key's name, written into the header. Use it when the receiver has several \
                   keys. By default there is no `kid`. The value is written exactly as given. It \
                   does not choose which key signs the token.",
            shape: &[],
        },
        ParamDoc {
            name: "typ",
            desc: "The header's `typ`. It is `JWT` if you leave it out. RFC 9068's access tokens \
                   use `at+jwt`.",
            shape: &[],
        },
        ParamDoc {
            name: "embedKey",
            desc: "Writes the public key of the pair into the header, as a minimal JWK (RFC \
                   7638). A DPoP proof needs this. It is off by default.",
            shape: &[],
        },
    ],
    ret: "The token as a string, in the same format that `sign` returns. The payload is the \
          claims object, with `iat` and `exp` as its last two fields.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`$claims` contains `exp` or `iat`. `$claims` cannot be encoded as JSON, for \
                   example a class without `#[Core\\Json\\Derive]`, a `secret` value, a `bytes` \
                   value or a cycle. `$key` is an `X25519` pair, which cannot sign. `$lifetime` \
                   is zero or negative.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The process does not have enough memory for the token.",
        },
    ],
};

/// `Core\Jwt::verify`'s reference card — `rule:core-api/reference-card`.
const VERIFY_DOC: MethodDoc = MethodDoc {
    short: "Checks that `$key` signed `$token`, that the token has not expired and that its \
            start time is not in the future. Then it returns the token's claims (the named \
            values in it). If a check fails, it throws an error and returns nothing.",
    params: &[
        ParamDoc {
            name: "token",
            desc: "The token as the request sent it, in its three-part form.",
            shape: &[],
        },
        ParamDoc {
            name: "key",
            desc: "The secret key that signed the token. It is the key you gave to `sign`, or the \
                   key you share with the program that made the token. This method always uses \
                   the algorithm `HS256`. A token whose header names another algorithm throws an \
                   error.",
            shape: &[],
        },
    ],
    ret: "Every claim in the token, by name, and each one is `tainted` (text from outside the \
          program). A signature shows who wrote a value, but not that the value is safe to use. \
          The result includes `exp` and `iat` as strings of decimal digits.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`$key` is shorter than 32 bytes, so it cannot be a signing key.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The token was not signed with this key. The message is the same for every \
                   reason the signature check fails. It also throws when the token has \
                   expired, has no `exp`, or has a claim that is `null`, an array or an \
                   object. A token whose `nbf` is more \
                   than 60 seconds in the future throws too. So does a token whose header has \
                   `jku`, `jwk`, `x5u`, `x5c`, `crit`, `b64`, `zip` or `cty`.",
        },
    ],
};

/// `Core\Jwt::verifyIssued`'s reference card — `rule:core-api/reference-card`.
const VERIFY_ISSUED_DOC: MethodDoc = MethodDoc {
    short: "Checks a token from another service and returns its claims as the type you wrote. \
            It checks the header, finds the one key that may have signed the token, and checks \
            the signature. Then it checks the time and the registered claims, in that order. If \
            a check fails, it throws an error. It never returns an empty value.",
    params: &[
        ParamDoc {
            name: "token",
            desc: "The token as the request sent it, in its three-part form. A token longer than \
                   8 KiB throws an error and is not read.",
            shape: &[],
        },
        ParamDoc {
            name: "keys",
            desc: "The issuer's key set, in which the header's `kid` names exactly one key. It \
                   can also be one public key. The method checks the token against one key only. \
                   A token without a `kid` works only with a set that has exactly one key. The \
                   method \
                   compares the token's `alg` with the key's algorithm. It never uses `alg` to \
                   choose the algorithm.",
            shape: &[],
        },
        ParamDoc {
            name: "issuer",
            desc: "What the token's `iss` must equal, exactly.",
            shape: &[],
        },
        ParamDoc {
            name: "audience",
            desc: "What the token's `aud` must be, or must contain. A token with more than one \
                   audience must also have an `azp` equal to this value.",
            shape: &[],
        },
        ParamDoc {
            name: "leeway",
            desc: "The leeway: how far the issuer's clock and your clock may differ. A token is \
                   accepted this long before its start time and this long after its expiry time. \
                   It is 60 seconds if you leave it out. A negative value or more than 5 minutes \
                   throws an error. It makes the expiry check less strict, but never turns it off.",
            shape: &[],
        },
        ParamDoc {
            name: "typ",
            desc: "The `typ` the header must have. The comparison ignores case and an \
                   `application/` prefix. RFC 9068's access tokens use `at+jwt`. If you leave it \
                   out, any `typ` is allowed.",
            shape: &[],
        },
        ParamDoc {
            name: "nonce",
            desc: "The value the token's `nonce` claim must equal. It is compared in constant \
                   time. If you give it, a token without a `nonce` throws an error.",
            shape: &[],
        },
        ParamDoc {
            name: "maximumAge",
            desc: "How old the token's `auth_time` may be. If you give it, a token without an \
                   `auth_time` throws an error.",
            shape: &[],
        },
    ],
    ret: "An object of the type you wrote, decoded from the payload the way \
          `Core\\Json::decodeAs` decodes a document. Its string properties must be declared \
          `tainted`, or the call does not compile. A valid signature means that the issuer wrote \
          the claims. The values in the claims can still be unsafe to use without a check.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`leeway` is negative or more than 5 minutes. The type you wrote is a list, \
                   and a token's payload is never a list. The key is an `X25519` key, which \
                   cannot verify a signature.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The token was not signed with this issuer's key. Its header has a parameter \
                   that is not allowed, or no key matches it. These three cases give the same \
                   error message. It also throws when a valid token is outside its valid time. A \
                   registered claim with the wrong value throws too, and the message names the \
                   claim.",
        },
    ],
};

/// The second class this module registers: the keys another party publishes.
pub(crate) const KEY_SET_NAME: &str = r"Core\Jwt\KeySet";

/// Which slot of a set holds its keys, which is the frame [`framed`] wrote and
/// [`keys_in`] reads back.
const KEY_SET_KEYS_SLOT: usize = 0;

/// The most keys one set holds, which is what keeps a verification's cost a
/// property of this program rather than of the document it fetched.
const MAX_KEYS: usize = 16;

/// The longest key set document, in bytes, that [`admitted_set`] parses.
///
/// [`MAX_KEYS`] keys of the largest kind this roster reads are a few
/// kilobytes each, so a real document is far below this. A longer one throws
/// [`not_a_key_set`], which a program can catch. Without it, a document from
/// a hostile URL builds a parse tree many times its own size.
const MAX_KEY_SET: usize = 1024 * 1024;

/// The members a *public* key never carries, any one of which means the
/// document handed over a private one.
///
/// `k` is the symmetric case and the rest are RSA's and EC's private halves.
/// Checked by presence alone, before anything reads the key: what makes it a
/// refusal is that the document is publishing them, whatever else is true of
/// them.
const PRIVATE_MEMBERS: &[&str] = &["d", "p", "q", "dp", "dq", "qi", "k"];

/// `read`'s trailing bag, which is one option wide: the scheme an RSA key
/// carrying no `alg` is read under.
const READ_OPTIONS: &[CoreOption] = &[CoreOption {
    name: "rsaScheme",
    ty: CoreTy::Enum(crypto::KEY_KIND_NAME),
    default: Const::Null,
}];

/// The set a token is verified against, as one row.
///
/// The keys the class above verifies another party's token against, beside
/// it for `crate::jwe::KEY`'s reason: it is the value that member takes and
/// nothing else produces one. Every rule about which keys a document may
/// publish is applied at its one member, so a verification is a lookup by
/// `kid` and a signature check — `rule:security/algorithm-comes-from-the-key`
/// is why that is a lookup and never a try, and [`crate::jwt`]'s own module
/// doc is the home of why a key this roster has no use for is skipped where
/// a document that is wrong is refused whole.
// rank: 990
pub(crate) const KEY_SET: CoreClass = CoreClass {
    properties: &[],
    name: KEY_SET_NAME,
    doc: Some(&KEY_SET_CARD),
    methods: &[CoreMethod {
        name: "read",
        names: &["jwks"],
        // `Text` rather than `CoreTy::TaintedStr`, which in parameter position
        // demands nothing: what this row needs is to *accept* a `tainted`
        // argument, since a JWKS document is a fetch, and that is a
        // classification. `Neutral` because what crosses back out is an
        // object, which carries no qualifier at all.
        params: &[CoreTy::Text(Qual::Neutral), CoreTy::Options(READ_OPTIONS)],
        defaults: &[],
        return_ty: CoreTy::Instance(KEY_SET_NAME),
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_jwt_key_set_read",
        doc: Some(&KEY_SET_READ_DOC),
    }],
    instance: &[],
    slots: &["keys"],
    constants: &[],
};

/// `Core\Jwt\KeySet`'s class card — `rule:core-api/reference-card`.
const KEY_SET_CARD: ClassDoc = ClassDoc {
    short: "The public keys another service uses to sign its tokens. `read` reads them from the \
            JWKS document that service publishes. `Core\\Jwt::verifyIssued` then checks a token \
            with the one key its `kid` names.",
};

/// `Core\Jwt\KeySet::read`'s reference card — `rule:core-api/reference-card`.
const KEY_SET_READ_DOC: MethodDoc = MethodDoc {
    short: "Reads the signing keys from a JWKS document. A token can then be checked with the \
            one key its `kid` names. A key of a kind this class does not use is skipped. A \
            document with an error throws an error, and no key from it is used.",
    params: &[
        ParamDoc {
            name: "jwks",
            desc: "The document as the issuer published it. This method only reads it. Fetching, \
                   caching and replacing the keys is the job of a package. The method keeps no \
                   state between calls.",
            shape: &[],
        },
        ParamDoc {
            name: "rsaScheme",
            desc: "The scheme for an RSA key that has no `alg`: `RsaPkcs1` for RS256 or `RsaPss` \
                   for PS256. A key's own `alg` always wins. An RSA key with neither is not \
                   allowed, and the method does not guess. Other kinds of key have their own \
                   algorithm, so this option does not change them.",
            shape: &[],
        },
    ],
    ret: "A set of at most 16 public keys, each with the name the document gave it. A key is \
          found in it by its `kid`. The set is never searched by trying every key.",
    errors: &[
        ErrorDoc {
            error: "LogicError",
            desc: "`{ rsaScheme: … }` names a kind that is not one of the two RSA kinds. No other \
                   kind has two schemes to choose from.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "`$jwks` is not a valid key document. It is not JSON, or it has no `keys` \
                   array. A key has a private field, or a `kid` that is not a string. A key does \
                   not match its kind, such as an RSA modulus outside 2048 to 8192 bits. An \
                   `alg` does not fit its key's kind. Two keys have the same `kid`. The document \
                   has more than 16 keys that can be used. The document is longer than 1 MiB.",
        },
    ],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::symbols`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_jwt_sign" => nvs_core_jwt_sign::ENTRY,
        "nvs_core_jwt_sign_object" => nvs_core_jwt_sign_object::ENTRY,
        "nvs_core_jwt_verify" => nvs_core_jwt_verify::ENTRY,
        "nvs_core_jwt_verify_issued" => nvs_core_jwt_verify_issued::ENTRY,
        "nvs_core_jwt_key_set_read" => nvs_core_jwt_key_set_read::ENTRY,
        _ => return None,
    }))
}

/// The one sentence every failed verification produces before the signature
/// has been believed.
///
/// One function so the four call sites cannot drift into four sentences, which
/// is the whole of what makes them indistinguishable.
fn refused() -> Fault {
    Fault::thrown(format!(
        "{NAME}::verify(): $token is not a token this key signed. Every way of not being one — \
         a shape that is not three base64url parts, a header this class did not write, an `alg` \
         that is not {ALG}, a signature under another key, and an altered payload — is this one \
         sentence, so a forgery says nothing about which half of it failed."
    ))
}

/// The most bytes `serde_json` builds for one value of the JSON it reads,
/// beside the text of its strings.
///
/// A value is a 32-byte `serde_json::Value`, which a list holds in a `Vec`
/// that doubles, so up to 64 bytes. An object entry adds its key's `String`
/// and its share of a `BTreeMap` node, which stays under 128. The reallocation
/// that holds the old list and the new one at once reaches 1.5 times the list,
/// which is inside the memory limit's own bound.
const PARSE_PER_VALUE: usize = 128;

/// The bytes `serde_json` builds for an object beside its values: the first
/// node of its `BTreeMap`, which has room for eleven entries of 56 bytes
/// however few the object has.
const PARSE_PER_OBJECT: usize = 640;

/// An upper bound on the bytes a parse of `json` builds: its text, for the
/// strings it copies, [`PARSE_PER_VALUE`] for each value and
/// [`PARSE_PER_OBJECT`] for each object. The longest string with an escape is
/// counted twice more, because `serde_json` decodes such a string in a buffer
/// that doubles, and keeps the buffer until the parse ends.
///
/// Every value after the first follows a `,`, a `[`, a `{` or a `:` outside a
/// string, so counting those is a bound on the values. One pass, no
/// allocation. A document of one long string costs its own length, and a
/// list of two million numbers costs 256 MB.
///
/// A flat factor of the text was declined: a factor large enough for a list
/// of small numbers refused `sign`'s own round trip of a 32 MB single claim.
/// A visitor that builds no tree was declined as more code for the same bound.
pub(crate) fn parse_bound(json: &[u8]) -> usize {
    let mut values = 1_usize;
    let mut objects = 0_usize;
    // Where the open string starts, and whether it has an escape so far.
    let mut string: Option<usize> = None;
    let mut decoded = false;
    let mut escaped = false;
    let mut longest = 0_usize;
    for (at, &byte) in json.iter().enumerate() {
        if let Some(start) = string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => {
                    escaped = true;
                    decoded = true;
                }
                b'"' => {
                    if decoded {
                        longest = longest.max(at - start);
                    }
                    string = None;
                }
                _ => {}
            }
        } else {
            match byte {
                b'"' => {
                    string = Some(at + 1);
                    decoded = false;
                }
                b'{' => {
                    values = values.saturating_add(1);
                    objects = objects.saturating_add(1);
                }
                b',' | b'[' | b':' => values = values.saturating_add(1),
                _ => {}
            }
        }
    }
    // A string with no end is decoded up to the end of the document.
    if let Some(start) = string
        && decoded
    {
        longest = longest.max(json.len() - start);
    }
    json.len()
        .saturating_add(longest.saturating_mul(2))
        .saturating_add(values.saturating_mul(PARSE_PER_VALUE))
        .saturating_add(objects.saturating_mul(PARSE_PER_OBJECT))
}

/// The longest header, in bytes of JSON, either verifying member reads.
///
/// A header is read before its signature is checked, so a forger chooses its
/// size, and its parse builds many times that ([`parse_bound`]). The members
/// a header may carry here are `alg`, `kid` and `typ`, because
/// [`REFUSED_HEADER`] refuses the ones that carry a key or a chain, so a real
/// header is a few hundred bytes. A longer one is the ordinary refusal, which
/// a program can catch, and never a parse.
const MAX_HEADER: usize = 8 * 1024;

/// The length of an HS256 signature in a token: 32 octets in base64url with no
/// padding.
const TAG_TEXT_LEN: usize = 43;

/// Whether a header's base64url text is short enough to be one of
/// [`MAX_HEADER`]'s, read before it is decoded.
fn header_fits(header_b64: &str) -> bool {
    header_b64.len() <= MAX_HEADER.div_ceil(3).saturating_mul(4)
}

/// Asks the request's memory limit for the tree a parse of `json` may build,
/// before the parse starts. A payload and a key set are each parsed whole, so
/// a document many times larger than its use is refused here and never built.
///
/// **What it spends:** one pass over the document per parse, which is cheaper
/// than the parse it comes before.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s: the memory limit's `FATAL`.
fn affords_parse(json: &[u8], member: &str) -> Result<(), Fault> {
    nvs_runtime::affordable(Some(parse_bound(json)), member).map(|_| ())
}

/// `base64url(header) . base64url(payload)`, the bytes a token's signature is
/// over, written once into a string sized for it.
///
/// The size is asked of the request's memory limit first, because a payload
/// of claims that share one long text is many times larger than the claims.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s: the memory limit's `FATAL`.
fn signing_input_of(header: &[u8], payload: &[u8], member: &str) -> Result<String, Fault> {
    let encoded = |len: usize| len.div_ceil(3).saturating_mul(4);
    let len = encoded(header.len())
        .saturating_add(1)
        .saturating_add(encoded(payload.len()));
    nvs_runtime::affordable(Some(len), member)?;
    let mut input = String::with_capacity(len);
    URL_SAFE_NO_PAD.encode_string(header, &mut input);
    input.push('.');
    URL_SAFE_NO_PAD.encode_string(payload, &mut input);
    Ok(input)
}

/// The signing key at `slot`, checked for length.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is not a `bytes`, and a `LogicError` for
/// one shorter than [`MIN_KEY_LEN`] — reachable from source despite the
/// parameter's `secret bytes`, because a qualifier says nothing about length.
fn key_at<'a>(args: &'a [Value], slot: usize, member: &str) -> Result<&'a [u8], Fault> {
    let key = args[slot].as_bytes().ok_or_else(|| {
        Fault::fatal(format!(
            "{NAME}::{member} expected a `bytes` for $key, got tag {}",
            args[slot].tag_byte()
        ))
    })?;
    if key.len() < MIN_KEY_LEN {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::{member}(): $key is {} octets, and {ALG} needs at least {MIN_KEY_LEN} \
                 (RFC 7518 § 3.2) — Core\\Crypto::generateKey() answers one. The value is not \
                 quoted here, because a key does not belong in a log.",
                key.len()
            ),
        ));
    }
    Ok(key)
}

/// The `string` at `slot`.
///
/// # Errors
///
/// A [`Fault::fatal`] naming the member: the slot is a `string` in the row, so
/// another tag is a compiled-code bug rather than anything a program can
/// write.
fn text_at<'a>(
    args: &'a [Value],
    slot: usize,
    member: &str,
    param: &str,
) -> Result<&'a str, Fault> {
    args[slot].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{NAME}::{member} expected a `string` for {param}, got tag {}",
            args[slot].tag_byte()
        ))
    })
}

/// The wall clock in whole seconds, which is the only resolution JWT has.
///
/// # Errors
///
/// A [`Fault::fatal`] for a clock outside the representable range, on
/// [`crate::time`]'s reasoning: both writers of the fixed clock prove the
/// value representable before storing it, so there is no program to write
/// against this.
fn now_seconds(ctx: &nvs_runtime::Ctx, member: &str) -> Result<i64, Fault> {
    crate::time::wall_clock(ctx)
        .map(|at| at.as_second())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::{member} found a fixed clock outside the representable range"
            ))
        })
}

/// Writes `text` as a JSON string literal, escaped, straight into `out`. A
/// control character takes six bytes there, so the literal is never built
/// outside the writer, which asks the memory limit for each growth.
fn put_quoted(out: &mut ByteWriter, text: &str) {
    serde_json::to_writer(out, text)
        .expect("a string is always JSON, and the writer never returns an error");
}

/// The bytes `out` has, or the memory limit's `FATAL` where it refused one.
fn finished(out: ByteWriter, member: &str) -> Result<Vec<u8>, Fault> {
    out.finish().map_err(|_| {
        Fault::fatal(format!(
            "{member}: the token does not fit in the request's memory limit"
        ))
    })
}

/// The protected header a token carries: `{alg, jwk?, kid?, typ}`, members
/// sorted, no whitespace.
///
/// Assembled in that order by hand rather than through a `serde_json::Map`, for
/// [`payload_of`]'s reason turned the other way round — a map would sort these
/// too, and the point is that the sorting is a property a reader of this file
/// can check rather than one a serializer happens to have. `jwk` arrives
/// already written by `Core\Crypto\PublicKey`, which answers RFC 7638's
/// required members in the same order.
///
/// # Errors
///
/// The memory limit's `FATAL`, for a `kid` or a `typ` the request cannot
/// afford to write.
fn header_of(
    alg: &str,
    jwk: Option<&str>,
    kid: Option<&str>,
    typ: &str,
    member: &str,
) -> Result<Vec<u8>, Fault> {
    let mut header = ByteWriter::new();
    header.put(br#"{"alg":"#);
    put_quoted(&mut header, alg);
    if let Some(jwk) = jwk {
        header.put(br#","jwk":"#);
        header.put(jwk.as_bytes());
    }
    if let Some(kid) = kid {
        header.put(br#","kid":"#);
        put_quoted(&mut header, kid);
    }
    header.put(br#","typ":"#);
    put_quoted(&mut header, typ);
    header.put_byte(b'}');
    finished(header, member)
}

/// The key `sign` was handed, as one of the two things it is allowed to be.
///
/// The algorithm rides on the variant rather than beside it, so there is no
/// arrangement of this value in which a shared secret is about to be signed
/// with under an asymmetric `alg` — `rule:security/algorithm-comes-from-the-key`
/// held as a type, the way [`crate::crypto::SigningKey`] holds it one layer
/// down.
///
/// The two variants are different sizes — an RSA pair against a borrowed slice
/// — and boxing the larger would buy an allocation on the request path to save
/// a few hundred bytes of stack that live for one call, which is latency
/// spent on memory footprint. [`crate::crypto`]'s own `Keyed` turns the same trade
/// down for the same reason.
#[allow(clippy::large_enum_variant)]
enum Signer<'a> {
    /// A shared secret, [`MIN_KEY_LEN`] octets or longer: [`ALG`].
    Shared(&'a [u8]),
    /// A pair, and the one algorithm [`pair_alg`] gives its kind.
    Pair(PrivateKey, &'static str),
}

/// The key at `slot`, read as whichever arm of the row's union it is.
///
/// # Errors
///
/// A `LogicError` for a secret shorter than [`MIN_KEY_LEN`] and for an `X25519`
/// pair, which signs nothing. A [`Fault::fatal`] for a pair whose stored DER no
/// longer parses, which is unreachable from source: the octets are the ones
/// `Core\Crypto\KeyPair::read` already parsed under the same kind.
fn signer_at(args: &[Value], slot: usize) -> Result<Signer<'_>, Fault> {
    if args[slot].as_bytes().is_some() {
        return Ok(Signer::Shared(key_at(args, slot, "sign")?));
    }

    let (pair, alg) = pair_at(args, slot, "sign")?;
    Ok(Signer::Pair(pair, alg))
}

/// The pair at `slot` and the one algorithm its kind signs — `sign`'s
/// asymmetric arm, and the whole of `signObject`'s key.
///
/// One function so the two members cannot come to disagree about which kinds
/// sign: `rule:security/algorithm-comes-from-the-key` is held by [`pair_alg`]
/// being the only thing either one asks.
///
/// # Errors
///
/// A `LogicError` for an `X25519` pair, which signs nothing, and a
/// [`Fault::fatal`] for octets that no longer parse — unreachable from source,
/// since they are the ones `Core\Crypto\KeyPair::read` already parsed under
/// this very kind.
fn pair_at(args: &[Value], slot: usize, member: &str) -> Result<(PrivateKey, &'static str), Fault> {
    let (held, kind) = crypto::stored_key(args, slot, &crypto::KEY_PAIR, member)?;
    let alg = pair_alg(kind).ok_or_else(|| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::{member}(): an `X25519` pair signs nothing — it is a key for \
                 Core\\Crypto::agree alone. A `P256` pair signs ES256, an `Ed25519` pair EdDSA, \
                 and the two RSA kinds RS256 and PS256."
            ),
        )
    })?;
    let der = crypto::stored_octets(&held, &crypto::KEY_PAIR, member)?;
    let pair = PrivateKey::read(der, kind).ok_or_else(|| {
        Fault::fatal(format!(
            "{NAME}::{member} held a `{}` that is no longer a private key of its own kind",
            crypto::KEY_PAIR_NAME
        ))
    })?;
    Ok((pair, alg))
}

/// The header `jwk` a `{ embedKey: true }` call writes: the pair's public half as
/// RFC 7638's minimal JWK.
///
/// # Errors
///
/// A [`Fault::fatal`] either way. Every kind that reaches this has a public half
/// and a JWK spelling for it, so both refusals are about this program's own
/// octets rather than about anything a call site wrote.
fn embedded_jwk(pair: &PrivateKey, member: &str) -> Result<String, Fault> {
    let broken = || {
        Fault::fatal(format!(
            "{NAME}::{member} held a pair with no public half to embed"
        ))
    };
    let public = pair.public().ok_or_else(broken)?;
    let written = public.write(KeyFormat::Jwk).map_err(|_| broken())?;
    String::from_utf8(written).map_err(|_| broken())
}

/// The payload `sign` signs: the caller's claims in the order they were
/// written, then the two registered ones this class owns.
///
/// Assembled as text rather than through a `serde_json::Map`, so the claims
/// keep the array's insertion order — a map would sort them, and a token whose
/// claim order depends on the serializer's collation is one nobody can pin in
/// a test.
///
/// # Errors
///
/// A `LogicError` for a positional entry or for either registered name, and a
/// [`Fault::fatal`] for a claim that is not a `string`, which the row's
/// `array<string>` has already refused.
fn payload_of(claims: &NvsArray, now: i64, exp: i64) -> Result<Vec<u8>, Fault> {
    // The payload grows through the budget's byte writer, so claims that share
    // one long text stop at the memory limit and not past it.
    let mut payload = ByteWriter::new();
    payload.put_byte(b'{');
    let mut from = 0_usize;
    while let Some(slot) = claims.next_slot(from) {
        if payload.stopped().is_some() {
            break;
        }
        from = slot + 1;
        let key = claims
            .key_at(slot)
            .expect("next_slot only names live entries");
        let name = std::str::from_utf8(key.as_bytes()).map_err(|_| {
            Fault::fatal(format!(
                "{NAME}::sign found an array key that is not UTF-8, which no source can write"
            ))
        })?;
        if matches!(name, "exp" | "iat") {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{NAME}::sign(): $claims names `{name}`, which this member writes from \
                     $lifetime — expiry is not the caller's to set, so that a token this member \
                     produces always carries one it will accept."
                ),
            ));
        }
        if name.parse::<i64>().is_ok() {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{NAME}::sign(): $claims[{name}] has a positional key, and a claim has a \
                     name — write `[\"sub\" => \"ada\"]` rather than a list."
                ),
            ));
        }
        let held = claims
            .value_at(slot)
            .expect("next_slot only names live entries");
        let value = held.as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::sign expected a `string` for $claims[{name}], got tag {}",
                held.tag_byte()
            ))
        })?;
        put_quoted(&mut payload, name);
        payload.put_byte(b':');
        put_quoted(&mut payload, value);
        payload.put_byte(b',');
    }
    payload.put(format!(r#""iat":{now},"exp":{exp}}}"#).as_bytes());
    finished(payload, "Core\\Jwt::sign")
}

/// One pair's signature over a signing input, base64url with no padding.
///
/// # Errors
///
/// A [`Fault::fatal`] twice over, and each is the machine rather than the
/// program: `signing` answers `None` only for the kind [`pair_at`] already
/// refused, and `sign` only where `ring`'s generator has failed under the two
/// randomized algorithms. Both are unreachable from source.
fn pair_signature(pair: PrivateKey, input: &[u8], member: &str) -> Result<String, Fault> {
    let key = pair.signing().ok_or_else(|| {
        Fault::fatal(format!(
            "{NAME}::{member} held a pair of a kind that signs nothing"
        ))
    })?;
    let written = crypto::sign(&key, input).ok_or_else(|| {
        Fault::fatal(format!(
            "{NAME}::{member} could not draw the randomness a signature needs"
        ))
    })?;
    Ok(URL_SAFE_NO_PAD.encode(written))
}

/// The two claims every signing member writes: the second it is issued in, and
/// that second plus `$lifetime`.
///
/// Whole seconds, and the truncation is deliberate: `exp` is a second count by
/// RFC 7519 § 4.1.4, so a `500ms` lifetime is not a token that lives half a
/// second — it is a token that has already expired, and it is refused as one
/// rather than silently rounded up.
///
/// One function so the members that sign cannot come to disagree about what a
/// lifetime buys, which is the bound
/// `rule:security/jwt-expiry-is-mandatory` is held by.
///
/// # Errors
///
/// A `LogicError` for a lifetime under one whole second and for one that runs
/// past the end of the representable range.
fn registered_pair(
    ctx: &nvs_runtime::Ctx,
    lifetime: i64,
    member: &str,
) -> Result<(i64, i64), Fault> {
    let seconds = lifetime / 1_000_000_000;
    if seconds <= 0 {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::{member}(): $lifetime is {lifetime}ns, and a token has to be valid for \
                 at least one whole second — `exp` counts seconds (RFC 7519 § 4.1.4), so \
                 anything shorter signs a token that is already past it."
            ),
        ));
    }

    let now = now_seconds(ctx, member)?;
    let exp = now.checked_add(seconds).ok_or_else(|| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::{member}(): $lifetime of {seconds}s runs past the end of the \
                 representable range from now."
            ),
        )
    })?;
    Ok((now, exp))
}

/// Which registered claims an encoded claims object already has. The read
/// keeps no name and no value, so it allocates nothing for either.
#[derive(serde::Deserialize)]
struct Registered {
    /// Whether the object has an `iat`.
    #[serde(default, deserialize_with = "present")]
    iat: bool,
    /// Whether the object has an `exp`.
    #[serde(default, deserialize_with = "present")]
    exp: bool,
}

/// `true` for a member that is there, whatever its value is, `null` included.
fn present<'de, D: serde::Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    <serde::de::IgnoredAny as serde::Deserialize>::deserialize(value)?;
    Ok(true)
}

/// The payload `signObject` signs: the claims object as `Core\Json::encode`
/// writes it, then the two registered claims this class owns.
///
/// [`payload_of`]'s twin, and the same assembly by text for a related reason:
/// what is signed is the encoder's own output, so the members keep the order
/// that encoder chose — a deriving class's declaration order, a shape's sorted
/// field list — rather than whatever collation a parsed copy would be written
/// back out in. The parse here is [`Registered`]'s, because the one question
/// left is whether the object already carries a claim this member writes.
///
/// # Errors
///
/// A `LogicError` for a claims object with no JSON encoding and for one
/// carrying `iat` or `exp`, and a [`Fault::fatal`] for encoder output that is
/// not a JSON object and for a payload past the memory limit.
fn object_payload_of(
    ctx: &mut nvs_runtime::Ctx,
    claims: Value,
    now: i64,
    exp: i64,
) -> Result<String, Fault> {
    let written = crate::json::document(ctx, claims, |why| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::signObject(): $claims is written as `Core\\Json::encode` writes it, \
                 and {why}."
            ),
        )
    })?;
    // Unreachable from source: `object` admits a class instance and a shape and
    // nothing else, and `Core\Json`'s encoder writes each of those as a JSON
    // object or refuses it above. A derived struct also reads a JSON list, so
    // the brace is checked here.
    let named: Registered = Some(&written)
        .filter(|written| written.starts_with('{'))
        .and_then(|written| serde_json::from_str(written).ok())
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::signObject encoded $claims as a document that is not a JSON object"
            ))
        })?;
    for (registered, carried) in [("iat", named.iat), ("exp", named.exp)] {
        if carried {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "{NAME}::signObject(): $claims carries a field named `{registered}`, which \
                     this member writes from $lifetime — the clock is not the caller's to set, \
                     so that a token this member produces always carries an expiry it will \
                     accept."
                ),
            ));
        }
    }

    let registered = format!(r#""iat":{now},"exp":{exp}}}"#);
    let len = written.len() + registered.len() + 1;
    nvs_runtime::affordable(Some(len), "Core\\Jwt::signObject")?;
    let mut payload = String::with_capacity(len);
    // The encoder's text without its closing brace, which the registered pair
    // carries instead. An object that wrote no member of its own needs no comma
    // before them, and the encoder writes such an object as `{}`.
    payload.push_str(&written[..written.len() - 1]);
    if written != "{}" {
        payload.push(',');
    }
    payload.push_str(&registered);
    Ok(payload)
}

/// One JSON value as the text a claim comes back as, borrowed where the claim
/// is text already.
///
/// `None` for the three shapes that have no honest text — the module doc's *a
/// claim is text* section is the home of why they are refused rather than
/// rendered.
fn claim_text(value: &serde_json::Value) -> Option<Cow<'_, str>> {
    match value {
        serde_json::Value::String(text) => Some(Cow::Borrowed(text)),
        serde_json::Value::Number(number) => Some(Cow::Owned(number.to_string())),
        serde_json::Value::Bool(flag) => Some(Cow::Owned(flag.to_string())),
        serde_json::Value::Null | serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            None
        }
    }
}

/// What a call to `sign` has settled by the time a token is written, the clock
/// included.
///
/// The clock is two fields rather than something [`signed_token`] reads off a
/// `Ctx`, which is [`Issued`]'s reason in the write direction: the frozen
/// WebCrypto set records the second each of its tokens was signed at, and a
/// token signed at the wall clock carries an `iat` and an `exp` that no
/// recorded token's bytes can be compared against. A program gets the same
/// thing from `Core\Time`'s fixed clock; this is the form a `#[test]` with no
/// program in it can use.
struct Signing<'a> {
    /// The caller's claims, written in their own order ahead of the registered
    /// pair.
    claims: &'a NvsArray,
    /// The key, which is what chooses the algorithm
    /// (`rule:security/algorithm-comes-from-the-key`).
    signer: Signer<'a>,
    /// `{ kid: … }`, written into the header when a call names one.
    kid: Option<&'a str>,
    /// `{ typ: … }`, [`TYP`] when a call names none.
    typ: &'a str,
    /// `{ embedKey: … }`, which writes the pair's public half under `jwk`.
    embed: bool,
    /// The second the token is signed at, written as `iat`.
    now: i64,
    /// The second it expires at, written as `exp`.
    exp: i64,
}

/// The compact token `sign` answers with — or the refusal saying the call
/// cannot be signed as asked.
///
/// All of `sign` but its two ends: what a call site wrote is a [`Signing`] by
/// the time it gets here, and what the member answers with is the text this
/// returns.
///
/// **The order is what makes a token reproducible.** The header is settled
/// before anything is encoded, so every byte that gets signed is fixed by the
/// key, the bag and the clock and by nothing read later.
///
/// # Errors
///
/// A `LogicError` for `{ embedKey: true }` under a shared secret, which has no
/// public half to embed, and whatever [`embedded_jwk`], [`payload_of`] and
/// [`pair_signature`] refuse. A resource refusal for a token larger than the
/// request can still afford.
fn signed_token(asked: Signing<'_>) -> Result<String, Fault> {
    let Signing {
        claims,
        signer,
        kid,
        typ,
        embed,
        now,
        exp,
    } = asked;

    let (alg, jwk) = match &signer {
        Signer::Shared(_) => {
            if embed {
                return Err(Fault::thrown_as(
                    ThrownClass::Logic,
                    format!(
                        "{NAME}::sign(): {{ embedKey: true }} writes the signing key's public \
                         half into the header, and a shared secret has no public half — it \
                         is the key the recipient already holds. Sign under a \
                         `Core\\Crypto\\KeyPair` to embed one."
                    ),
                ));
            }
            (ALG, None)
        }
        Signer::Pair(pair, alg) => {
            let jwk = if embed {
                Some(embedded_jwk(pair, "sign")?)
            } else {
                None
            };
            (*alg, jwk)
        }
    };
    let header = header_of(alg, jwk.as_deref(), kid, typ, "Core\\Jwt::sign")?;
    let payload = payload_of(claims, now, exp)?;
    let signing_input = signing_input_of(&header, &payload, "Core\\Jwt::sign")?;
    let signature = match signer {
        Signer::Shared(key) => {
            URL_SAFE_NO_PAD.encode(crate::hash::hmac_sha256(key, signing_input.as_bytes()))
        }
        Signer::Pair(pair, _) => pair_signature(pair, signing_input.as_bytes(), "sign")?,
    };

    // Asked once with the real number, as `crate::crypto::seal_under` does: the
    // answer's size is known exactly here.
    let len = signing_input.len() + 1 + signature.len();
    nvs_runtime::affordable(Some(len), "Core\\Jwt::sign")?;
    let mut token = String::with_capacity(len);
    token.push_str(&signing_input);
    token.push('.');
    token.push_str(&signature);
    Ok(token)
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwt::sign(array<string> $claims, Duration $lifetime, secret bytes|Crypto\KeyPair $key, {kid?, typ?, embedKey?}): string`
    /// — the write half of `rule:security/protocol-roster`'s fourth entry, replacing the
    /// hand-rolled `base64_encode` + `hash_hmac` + `rtrim` triple and the
    /// several userland libraries that wrap it.
    ///
    /// `$lifetime` is positional and not an option, which is the member's
    /// whole answer to `rule:security/jwt-expiry-is-mandatory`'s "there is no
    /// flag to disable the check": a caller
    /// cannot leave out an argument that is not optional. The module doc's own
    /// section is the home of why `exp` is refused in `$claims` as well.
    ///
    /// **What is left here is the call.** The token itself is written by
    /// [`signed_token`], which takes the clock as an argument and owns the order
    /// that makes a token reproducible; this arm reads the arguments and turns
    /// `$lifetime` and the `Ctx`'s clock into the one `iat`/`exp` pair
    /// [`registered_pair`] bounds.
    fn nvs_core_jwt_sign(ctx, args: [6]) {
        let raw = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::sign expected {:?} for $claims, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        let claims = crate::arr::borrowed(raw);
        let lifetime = crate::time::nanos_of(args, 1, "sign")?;
        let signer = signer_at(args, 2)?;
        let kid = args[3].as_text();
        let typ = args[4].as_text().unwrap_or(TYP);
        let embed = args[5].as_bool().unwrap_or(false);

        let (now, exp) = registered_pair(ctx, lifetime, "sign")?;
        let token = signed_token(Signing {
            claims: &claims,
            signer,
            kid,
            typ,
            embed,
            now,
            exp,
        })?;
        Ok(Value::text(&token))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwt::signObject(object $claims, Duration $lifetime, Crypto\KeyPair $key, {kid?, typ?, embedKey?}): string`
    /// — `sign` for a payload that is a structure rather than a table of text.
    ///
    /// A second member rather than a union arm on `sign`, because the two
    /// differ in their key as well as in their claims: this one takes a pair
    /// alone. `Core\Jwt::verify` reads back the text claims `sign` writes and
    /// refuses anything else, so a structured payload is a token issued to
    /// another party — and the key that signs one is the key that party can
    /// check, never the shared secret this program verifies with itself.
    ///
    /// The order is `sign`'s, for `sign`'s reason: the header is settled before
    /// anything is encoded, so every byte that gets signed is fixed by the key,
    /// the bag and the clock and by nothing read later.
    fn nvs_core_jwt_sign_object(ctx, args: [6]) {
        let claims = args[0];
        let lifetime = crate::time::nanos_of(args, 1, "signObject")?;
        let (pair, alg) = pair_at(args, 2, "signObject")?;
        let kid = args[3].as_text();
        let typ = args[4].as_text().unwrap_or(TYP);
        let embed = args[5].as_bool().unwrap_or(false);

        // No shared-key arm to refuse `embedKey` for: the row takes a pair, so
        // the public half the option writes always exists.
        let jwk = if embed {
            Some(embedded_jwk(&pair, "signObject")?)
        } else {
            None
        };
        let header = header_of(alg, jwk.as_deref(), kid, typ, "Core\\Jwt::signObject")?;
        let (now, exp) = registered_pair(ctx, lifetime, "signObject")?;
        let payload = object_payload_of(ctx, claims, now, exp)?;

        let signing_input =
            signing_input_of(&header, payload.as_bytes(), "Core\\Jwt::signObject")?;
        let signature = pair_signature(pair, signing_input.as_bytes(), "signObject")?;

        // Asked once with the real number, as `sign` does: the answer's size is
        // known exactly here.
        let len = signing_input.len() + 1 + signature.len();
        nvs_runtime::affordable(Some(len), "Core\\Jwt::signObject")?;
        let mut token = String::with_capacity(len);
        token.push_str(&signing_input);
        token.push('.');
        token.push_str(&signature);
        Ok(Value::text(&token))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwt::verify(string $token, secret bytes $key): array<tainted string>`
    /// — the read half, and `rule:security/algorithm-comes-from-the-key`'s three rules in one body.
    ///
    /// The order is load-bearing. `alg` is compared before anything is
    /// believed, the signature is checked before the payload is looked at at
    /// all, and expiry is checked last — so the only failure that gets its own
    /// sentence is the one whose message a forger can never provoke. The
    /// module doc's *verification returns claims or throws* section is the
    /// home of why.
    fn nvs_core_jwt_verify(ctx, args: [2]) {
        let token = text_at(args, 0, "verify", "$token")?;
        let key = key_at(args, 1, "verify")?;

        let mut parts = token.split('.');
        let (Some(header_b64), Some(payload_b64), Some(signature_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(refused());
        };

        // The header is read to *compare*, never to choose. Anything other
        // than an object whose `alg` is the one algorithm this class has is
        // the same refusal as a bad signature.
        if !header_fits(header_b64) {
            return Err(refused());
        }
        let header_json = URL_SAFE_NO_PAD.decode(header_b64).map_err(|_| refused())?;
        let header: serde_json::Value =
            serde_json::from_slice(&header_json).map_err(|_| refused())?;
        if header.get("alg").and_then(serde_json::Value::as_str) != Some(ALG)
            || REFUSED_HEADER.iter().any(|name| header.get(*name).is_some())
        {
            return Err(refused());
        }

        // A forger chooses the signature's length, and no other length can be
        // right, so a long one is refused before it is decoded.
        if signature_b64.len() != TAG_TEXT_LEN {
            return Err(refused());
        }
        let signature = URL_SAFE_NO_PAD.decode(signature_b64).map_err(|_| refused())?;
        let signing_input = &token[..header_b64.len() + 1 + payload_b64.len()];
        let tag = crate::hash::hmac_sha256(key, signing_input.as_bytes());
        if !bool::from(signature.ct_eq(&tag)) {
            return Err(refused());
        }

        // Past here the token is authentic, so a message may say what is
        // wrong with it: the only reader who can reach one of these already
        // holds a token this key signed.
        nvs_runtime::affordable(
            Some(base64::decoded_len_estimate(payload_b64.len())),
            "Core\\Jwt::verify",
        )?;
        let payload_json = URL_SAFE_NO_PAD.decode(payload_b64).map_err(|_| refused())?;
        affords_parse(&payload_json, "Core\\Jwt::verify")?;
        let payload: serde_json::Value =
            serde_json::from_slice(&payload_json).map_err(|_| refused())?;
        let Some(claims) = payload.as_object() else {
            return Err(refused());
        };

        let exp = claims
            .get("exp")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(|| {
                Fault::thrown(format!(
                    "{NAME}::verify(): the token carries no `exp`. Expiry is not optional, and \
                     no option accepts a token without one."
                ))
            })?;
        let now = now_seconds(ctx, "verify")?;
        if now >= exp {
            return Err(Fault::thrown(format!(
                "{NAME}::verify(): the token expired at {exp} and it is now {now}. This is the \
                 one refusal with its own sentence: it is reached only after the signature has \
                 been checked, so nobody but the holder of a real token ever sees it."
            )));
        }
        // Another program's clock may be a little ahead, and many write `nbf` as the second of
        // the signature, so the start has [`DEFAULT_LEEWAY`]. The end has none.
        if let Some(nbf) = claims.get("nbf") {
            let nbf = nbf.as_i64().ok_or_else(|| {
                Fault::thrown(format!(
                    "{NAME}::verify(): the token's `nbf` is not a whole number of seconds."
                ))
            })?;
            if now < nbf.saturating_sub(DEFAULT_LEEWAY) {
                return Err(Fault::thrown(format!(
                    "{NAME}::verify(): the token is not valid before {nbf}, and it is now {now}."
                )));
            }
        }

        let mut out = NvsArray::new();
        for (name, value) in claims {
            let text = claim_text(value).ok_or_else(|| {
                Fault::thrown(format!(
                    "{NAME}::verify(): the claim `{name}` is not a string, a number or a \
                     boolean. Every claim is returned as a `tainted string`. A null, an \
                     object or an array has no text form, so this token is not accepted.",
                    name = nvs_runtime::quoted(name)
                ))
            })?;
            out.set(
                NvsStr::new(name.as_bytes()),
                Value::text(&text),
            );
        }
        Ok(Value::array(out))
    }
}

/// The one sentence every token `verifyIssued` will not verify gets.
///
/// [`refused`]'s twin, and separate from it because the ways of not being
/// verifiable are not the same set: a header carrying a parameter a verifier may
/// not honour, a `kid` naming no key in the set, and an algorithm that is not
/// the one the found key carries. What the two share is the reason they are one
/// sentence — a forger picks every one of them, so telling them apart is an
/// oracle.
fn not_issued() -> Fault {
    Fault::thrown(format!(
        "{NAME}::verifyIssued(): $token is not a token this issuer's key signed. Every way of \
         not being one — a shape that is not three base64url parts, a header carrying a \
         parameter a verifier may not honour, a `kid` that names no key in the set, an `alg` \
         that is not the one that key carries, a signature under another key, and an altered \
         payload — is this one sentence, so a forgery says nothing about which half of it \
         failed."
    ))
}

/// The refusal a token that is outside its own validity window gets, saying
/// which end of it and by how much.
///
/// Its own sentence rather than [`refused`]'s, for the reason `verify`'s expiry
/// message has one: it is reached only under a signature that held, so the only
/// reader who ever sees it is holding a token the issuer really signed.
fn outside_the_window(said: &str) -> Fault {
    Fault::thrown(format!(
        "{NAME}::verifyIssued(): the token {said}. Expiry is not optional. `leeway` makes the \
         time window wider at both ends, but it does not remove the window."
    ))
}

/// The refusal a registered claim that is not what was asked for gets, naming
/// the claim.
///
/// Safe for [`outside_the_window`]'s reason and no other: it is reached past the
/// signature check, so it tells a forger nothing it could not have written
/// itself.
fn claim_refused(said: &str) -> Fault {
    Fault::thrown(format!(
        "{NAME}::verifyIssued(): the token is authentic and {said}. A claim this member checks \
         is one the issuer and this program had to agree on beforehand, so a mismatch is a \
         token meant for somebody else rather than a forgery."
    ))
}

/// A `Duration` option in whole seconds, and [`None`] for one the call omitted.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot holding something that is not a `Duration`,
/// which [`crate::time::nanos_of`]'s own doc says no program reaches.
fn seconds_option(args: &[Value], slot: usize, member: &str) -> Result<Option<i64>, Fault> {
    if matches!(args[slot].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    Ok(Some(
        crate::time::nanos_of(args, slot, member)? / 1_000_000_000,
    ))
}

/// `{ leeway: … }` in whole seconds, bounded on both sides.
///
/// # Errors
///
/// A `LogicError` for a negative leeway — a window that closes before it opens
/// — and for one wider than [`MAX_LEEWAY`], which is the bound that keeps this
/// option from becoming the flag `rule:security/jwt-expiry-is-mandatory`
/// refuses to have.
fn leeway_of(args: &[Value], slot: usize) -> Result<i64, Fault> {
    let Some(seconds) = seconds_option(args, slot, "verifyIssued")? else {
        return Ok(DEFAULT_LEEWAY);
    };
    if !(0..=MAX_LEEWAY).contains(&seconds) {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::verifyIssued(): {{ leeway: … }} is {seconds}s, and it is a clock \
                 disagreement rather than an extension of the token's life — it is refused \
                 below zero and above {MAX_LEEWAY}s."
            ),
        ));
    }
    Ok(seconds)
}

/// The one key that may have signed this token, and the JWS algorithm its kind
/// carries — found in whichever of the two things argument 4 may be.
///
/// The argument-shaped half of [`found_key`]: a `Core\Jwt\KeySet` is a frame to
/// read a set out of, and a `Core\Crypto\PublicKey` is that same rule with the
/// set of one written by the program instead.
///
/// # Errors
///
/// [`found_key`]'s and [`key_of`]'s, and a [`Fault::fatal`] for a set whose own
/// frame will not read back — unreachable from source, since it is what
/// `Core\Jwt\KeySet::read` wrote into the slot.
fn verifying_key(
    args: &[Value],
    slot: usize,
    kid: Option<&str>,
) -> Result<(PublicKey, &'static str), Fault> {
    if crate::instance::is_instance(args[slot], &KEY_SET) {
        let receiver = crate::instance::receiver(args[slot], &KEY_SET, "verifyIssued")?;
        let held = crate::instance::slot(receiver, KEY_SET_KEYS_SLOT);
        // Unreachable from source: `Core\Jwt\KeySet::read` is the only writer of
        // this slot and what it writes is the frame `framed` answered.
        let blob = held.as_bytes().ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::verifyIssued expected a `bytes` in the set's `keys` slot, got tag {}",
                held.tag_byte()
            ))
        })?;
        let keys = keys_in(blob).ok_or_else(|| {
            Fault::fatal(format!(
                "{NAME}::verifyIssued held a `{KEY_SET_NAME}` whose frame it cannot read back"
            ))
        })?;
        found_key(&keys, kid)
    } else {
        let (held, kind) = crypto::stored_key(args, slot, &crypto::PUBLIC_KEY, "verifyIssued")?;
        let spki = crypto::stored_octets(&held, &crypto::PUBLIC_KEY, "verifyIssued")?;
        key_of(spki, kind)
    }
}

/// The key a token asks a set for, and the JWS algorithm its kind carries.
///
/// **A key is found, never tried.** A `kid` is a lookup into the set and selects
/// nothing else, and a token carrying none is answered only by a set holding
/// exactly one key — so a token costs at most one signature check whatever the
/// set holds.
///
/// # Errors
///
/// [`not_issued`]'s one sentence where the set names no such key, and
/// [`key_of`]'s for the key it does name.
fn found_key(keys: &[Held<'_>], kid: Option<&str>) -> Result<(PublicKey, &'static str), Fault> {
    let found = match kid {
        Some(kid) => keys.iter().find(|(named, _, _)| *named == Some(kid)),
        None => keys.first().filter(|_| keys.len() == 1),
    };
    let Some((_, kind, spki)) = found else {
        return Err(not_issued());
    };
    key_of(spki, *kind)
}

/// One key's `SubjectPublicKeyInfo` as the key it is, with the JWS algorithm its
/// kind carries — which is the whole of `rule:security/algorithm-comes-from-the-key`
/// for this member, since the header's `alg` is only ever compared against what
/// this answers.
///
/// # Errors
///
/// A `LogicError` for an `X25519` key, which verifies nothing, and a
/// [`Fault::fatal`] for material that no longer parses — unreachable from
/// source, since it is what a reader of this module already read once.
fn key_of(spki: &[u8], kind: KeyKind) -> Result<(PublicKey, &'static str), Fault> {
    let alg = pair_alg(kind).ok_or_else(|| {
        Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{NAME}::verifyIssued(): an `X25519` key verifies nothing — it is a key for \
                 Core\\Crypto::agree alone. A `P256` key checks ES256, an `Ed25519` key EdDSA, \
                 and the two RSA kinds RS256 and PS256."
            ),
        )
    })?;
    let key = PublicKey::read(spki, kind, KeyFormat::Spki).map_err(|_| {
        Fault::fatal(format!(
            "{NAME}::verifyIssued held key material that is no longer a public key of its kind"
        ))
    })?;
    Ok((key, alg))
}

/// Whether a token's `typ` is the one a call asked for — RFC 7519 § 5.1's
/// comparison, which is case-insensitive with any `application/` prefix
/// dropped, so `at+jwt`, `AT+JWT` and `application/at+jwt` are one value.
/// Nothing is copied, because a program may ask for a `typ` of any length.
fn same_typ(got: &str, want: &str) -> bool {
    fn bare(value: &str) -> &[u8] {
        const PREFIX: &[u8] = b"application/";
        let value = value.as_bytes();
        match value.split_at_checked(PREFIX.len()) {
            Some((first, rest)) if first.eq_ignore_ascii_case(PREFIX) => rest,
            _ => value,
        }
    }
    bare(got).eq_ignore_ascii_case(bare(want))
}

/// Whether `aud` names this audience, and whether an `azp` is owed for it.
///
/// A token addressed to more than one audience requires `azp` to equal the one
/// this program is: OpenID Connect's own rule, and the case where a token
/// issued for a different party's use would otherwise be accepted here.
fn addressed_to(claims: &serde_json::Map<String, serde_json::Value>, audience: &str) -> bool {
    match claims.get("aud") {
        Some(serde_json::Value::String(one)) => one == audience,
        Some(serde_json::Value::Array(many)) => {
            let named = many
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|one| one == audience);
            let authorized = many.len() == 1
                || claims.get("azp").and_then(serde_json::Value::as_str) == Some(audience);
            named && authorized
        }
        _ => false,
    }
}

/// What a call to `verifyIssued` asks of a token, the clock included.
///
/// The clock is a field rather than something [`issued_claims`] reads off a
/// `Ctx`, because the frozen WebCrypto set records the instant each of its
/// tokens is judged at, and a token with an `exp` replayed against the wall
/// clock stops asserting anything the day it passes. A program gets the same
/// thing from `Core\Time`'s fixed clock; this is the form a `#[test]` with no
/// program in it can use.
struct Issued<'a> {
    /// The compact token, as it arrived.
    token: &'a str,
    /// The issuer this call named, which `iss` must equal.
    issuer: &'a str,
    /// The audience this call named, which `aud` must name.
    audience: &'a str,
    /// `{ leeway: … }` in seconds, already bounded by [`leeway_of`].
    leeway: i64,
    /// `{ typ: … }`, compared by [`same_typ`] when a call asks for one.
    typ: Option<&'a str>,
    /// `{ nonce: … }`, compared in constant time when a call asks for one.
    nonce: Option<&'a str>,
    /// `{ maximumAge: … }` in seconds, which asks the token for an `auth_time`.
    max_age: Option<i64>,
    /// The second the token is judged at.
    now: i64,
}

/// The claims of a token this issuer's key really signed, as the JSON document
/// they arrived in — or the refusal saying it is not one.
///
/// All of `verifyIssued` but its two ends: what a call site wrote is an
/// [`Issued`] and a callable by the time it gets here, and what `T` is decoded
/// from is the document this answers with.
///
/// **The order is the whole design.** Shape, header policy, key, signature —
/// and then the clock and the claims, which are reached only under a signature
/// that held. `key` is asked for the one the header's `kid` names, after the
/// policy and before the signature, so a set's lookup rule sits exactly where
/// that order puts it.
///
/// # Errors
///
/// [`not_issued`]'s one sentence for everything up to and including the
/// signature, because a forger chooses what it sees and telling one forgery from
/// another is an oracle. Past it, [`outside_the_window`] for the clock and
/// [`claim_refused`] for a registered claim, each saying what is wrong, because
/// the only reader who gets there is holding a token the issuer really signed.
fn issued_claims(
    asked: &Issued<'_>,
    key: impl FnOnce(Option<&str>) -> Result<(PublicKey, &'static str), Fault>,
) -> Result<String, Fault> {
    let token = asked.token;
    if token.len() > MAX_TOKEN_LEN {
        return Err(not_issued());
    }

    let mut parts = token.split('.');
    let (Some(header_b64), Some(payload_b64), Some(signature_b64), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(not_issued());
    };

    // The header is read to *compare* and to refuse, never to choose.
    if !header_fits(header_b64) {
        return Err(not_issued());
    }
    let header_json = URL_SAFE_NO_PAD
        .decode(header_b64)
        .map_err(|_| not_issued())?;
    let header: serde_json::Value =
        serde_json::from_slice(&header_json).map_err(|_| not_issued())?;
    let Some(header) = header.as_object() else {
        return Err(not_issued());
    };
    if REFUSED_HEADER.iter().any(|name| header.contains_key(*name)) {
        return Err(not_issued());
    }
    let Some(alg) = header.get("alg").and_then(serde_json::Value::as_str) else {
        return Err(not_issued());
    };

    let kid = header.get("kid").and_then(serde_json::Value::as_str);
    let (found, want_alg) = key(kid)?;
    if alg != want_alg {
        return Err(not_issued());
    }

    let signature = URL_SAFE_NO_PAD
        .decode(signature_b64)
        .map_err(|_| not_issued())?;
    let signing_input = &token[..header_b64.len() + 1 + payload_b64.len()];
    let verifying = found.verifying().ok_or_else(not_issued)?;
    crypto::verify_signature(&verifying, signing_input.as_bytes(), &signature)
        .ok_or_else(not_issued)?;

    // Past here the token is authentic.
    let payload_json = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| not_issued())?;
    let document = String::from_utf8(payload_json).map_err(|_| not_issued())?;
    affords_parse(document.as_bytes(), "Core\\Jwt::verifyIssued")?;
    let payload: serde_json::Value = serde_json::from_str(&document).map_err(|_| not_issued())?;
    let Some(claims) = payload.as_object() else {
        return Err(not_issued());
    };

    let (now, leeway) = (asked.now, asked.leeway);
    let exp = claims
        .get("exp")
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| outside_the_window("carries no `exp`"))?;
    if now >= exp.saturating_add(leeway) {
        return Err(outside_the_window(&format!(
            "expired at {exp}, and it is now {now} with {leeway}s of leeway"
        )));
    }
    // An `nbf` that does not read as whole seconds is refused, as such an `exp`
    // is. Ignoring it would accept the token before its start.
    if let Some(nbf) = claims.get("nbf") {
        let nbf = nbf.as_i64().ok_or_else(|| {
            outside_the_window("carries an `nbf` that is not a whole number of seconds")
        })?;
        if now < nbf.saturating_sub(leeway) {
            return Err(outside_the_window(&format!(
                "is not valid before {nbf}, and it is now {now} with {leeway}s of leeway"
            )));
        }
    }

    let (issuer, audience) = (asked.issuer, asked.audience);
    if claims.get("iss").and_then(serde_json::Value::as_str) != Some(issuer) {
        return Err(claim_refused(&format!(
            "its `iss` is not `{issuer}`, which is the issuer this call named",
            issuer = nvs_runtime::quoted(issuer)
        )));
    }
    if !addressed_to(claims, audience) {
        return Err(claim_refused(&format!(
            "its `aud` does not name `{audience}` — or it names several audiences and its \
             `azp` is not this one",
            audience = nvs_runtime::quoted(audience)
        )));
    }
    if let Some(want) = asked.typ {
        let got = header.get("typ").and_then(serde_json::Value::as_str);
        if !got.is_some_and(|got| same_typ(got, want)) {
            return Err(claim_refused(&format!(
                "its header's `typ` is not `{want}`",
                want = nvs_runtime::quoted(want)
            )));
        }
    }
    if let Some(want) = asked.nonce {
        let got = claims.get("nonce").and_then(serde_json::Value::as_str);
        let matched = got.is_some_and(|got| bool::from(got.as_bytes().ct_eq(want.as_bytes())));
        if !matched {
            return Err(claim_refused(
                "its `nonce` is not the one this call asked for",
            ));
        }
    }
    if let Some(oldest) = asked.max_age {
        let authenticated = claims
            .get("auth_time")
            .and_then(serde_json::Value::as_i64)
            .ok_or_else(|| {
                claim_refused("carries no `auth_time`, which is what a `maximumAge` is asked of")
            })?;
        if now.saturating_sub(authenticated) > oldest.saturating_add(leeway) {
            return Err(claim_refused(&format!(
                "was authenticated at {authenticated}, which is older than the {oldest}s \
                 this call allows"
            )));
        }
    }

    Ok(document)
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwt::verifyIssued<T>(string $token, Jwt\KeySet|Crypto\PublicKey $keys, string $issuer, string $audience, {leeway?, typ?, nonce?, maximumAge?}): T`
    /// — the read half for a token this program did not sign.
    ///
    /// **Arguments 0 to 2 are what the call site wrote as its type argument**,
    /// not values: `crate::registry::WRITTEN_CLASS_MEMBERS` puts this member on
    /// the roster whose helper is handed a `nvs_runtime::ClassDesc`, the
    /// `array<...>` flag and an inline shape's wire contract ahead of its
    /// declared parameters, and that roster's docs own why. So the arity here is
    /// three more than the registry row's.
    ///
    /// **What is left here is the call.** The token itself is judged by
    /// [`issued_claims`], which takes the clock as an argument and owns the
    /// order that judgement runs in; this arm reads the arguments, asks the
    /// shape question — which is about the program rather than about the token —
    /// reads the clock off `ctx`, and hands over the key lookup for whichever of
    /// the two things argument 4 may be.
    ///
    /// The claims are handed to `T` by [`crate::json::decode_as`] and not by a
    /// second decoder written here, so what a token's payload may say is exactly
    /// what a JSON document may say. `rule:security/derived-codec-qualifiers`
    /// has already made the call site declare `tainted` on every text field
    /// reachable from `T`, which is how
    /// `rule:security/verification-does-not-launder` survives a structured
    /// answer.
    fn nvs_core_jwt_verify_issued(ctx, args: [11]) {
        // Unreachable from source, on `Core\Json::decodeAs`'s reasoning:
        // arguments 0 to 2 are not a program's values but the constants
        // `nvs_ir::lower` writes out of the type argument, and a call naming
        // none is `E0442` before any of this runs.
        let class = args[0].as_class_desc().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Jwt::verifyIssued` was called with no class in argument 0",
        ))?;
        // Unreachable from source for the same reason and refused by the same
        // `E0442`: slot 1 is the `ConstBool` the lowering emits beside the
        // descriptor, so a call that has one has the other.
        let list = args[1].as_bool().ok_or_else(|| Fault::fatal(
            "internal error: `Core\\Jwt::verifyIssued` was called with no list flag in argument 1",
        ))?;
        let shape = args[2].as_shape_codec();
        let token = text_at(args, 3, "verifyIssued", "$token")?;
        let issuer = text_at(args, 5, "verifyIssued", "$issuer")?;
        let audience = text_at(args, 6, "verifyIssued", "$audience")?;
        let leeway = leeway_of(args, 7)?;
        let want_typ = args[8].as_text();
        let want_nonce = args[9].as_text();
        let max_age = seconds_option(args, 10, "verifyIssued")?;

        // The shape question, asked first because it is a question about the
        // program rather than about the token: a payload is one JSON object, so
        // there is no document a list could have decoded from.
        if list {
            return Err(Fault::thrown_as(ThrownClass::Logic, format!(
                "{NAME}::verifyIssued(): a token carries one payload object, so `<array<…>>` \
                 names a document no token has. Write the type one token's claims decode into."
            )));
        }
        let document = issued_claims(
            &Issued {
                token,
                issuer,
                audience,
                leeway,
                typ: want_typ,
                nonce: want_nonce,
                max_age,
                now: now_seconds(ctx, "verifyIssued")?,
            },
            |kid| verifying_key(args, 4, kid),
        )?;
        #[expect(
            unsafe_code,
            reason = "the descriptor and the contract came out of the constants a \
                      compiled unit owns, so both outlive this call and every \
                      object made from it. The unit filled the descriptor's \
                      method table before any of its code ran"
        )]
        unsafe {
            crate::json::decode_as(
                ctx,
                class,
                shape,
                &document,
                crate::json::DEFAULT_MAX_DEPTH_U32,
                false,
                "Core\\Jwt::verifyIssued",
            )
        }
    }
}

/// One key a document offered and this class admitted.
struct Admitted {
    /// The name the document gave it, and `None` for a key carrying none —
    /// which is only ever found in a set holding exactly one key.
    kid: Option<String>,
    /// The kind it was read as, which is the whole of its algorithm.
    kind: KeyKind,
    /// Its `SubjectPublicKeyInfo`, which is what a set stores.
    spki: Vec<u8>,
}

/// The refusal a whole document gets, saying what is wrong with it.
///
/// Not [`refused`]'s one sentence, and the module doc's *a key set is an
/// admission* section is the home of why the two differ: a forged token is an
/// attacker's, so telling one forgery from another is an oracle, while a JWKS
/// document is one this program went and fetched.
fn not_a_key_set(said: &str) -> Fault {
    Fault::thrown(format!(
        "{KEY_SET_NAME}::read(): $jwks is not a document to read keys from — {said}. A key this \
         roster has no use for is skipped instead, so what is refused here is the document \
         rather than a key in it."
    ))
}

/// Whether `alg` is one of the four algorithms this roster signs with,
/// whatever key carries it.
///
/// Read off [`pair_alg`] rather than listed a second time, so the set of
/// algorithms a document may name and the set a key may be read under cannot
/// drift apart.
fn ours(alg: &str) -> bool {
    [
        KeyKind::P256,
        KeyKind::Ed25519,
        KeyKind::RsaPkcs1,
        KeyKind::RsaPss,
    ]
    .into_iter()
    .any(|kind| pair_alg(kind) == Some(alg))
}

/// One entry of a document's `keys` array: the key it is, `None` for a key this
/// roster has no use for, or the refusal that ends the whole document.
///
/// The order is what the two answers are worth. A private member is checked
/// before anything else, because a document publishing one is wrong whatever
/// the rest of the key says; the purpose and the kind come next, and both of
/// them only ever *skip*; and the material is read last, through
/// `Core\Crypto\PublicKey`'s own JWK reader, so a key admitted here is exactly
/// as validated as one the program read itself.
///
/// # Errors
///
/// A [`not_a_key_set`] for each of the document-wide refusals, and a
/// [`Fault::fatal`] for a key that was read and has no SPKI, which is this
/// crate's own codec rather than anything in the document.
fn admitted_key(
    entry: &serde_json::Value,
    scheme: Option<KeyKind>,
) -> Result<Option<Admitted>, Fault> {
    let members = entry
        .as_object()
        .ok_or_else(|| not_a_key_set("its `keys` array holds something that is not a key"))?;
    if let Some(name) = PRIVATE_MEMBERS
        .iter()
        .find(|name| members.contains_key(**name))
    {
        return Err(not_a_key_set(&format!(
            "a key in it carries `{name}`, which is a private key published as a public one"
        )));
    }

    let text = |name: &str| members.get(name).and_then(serde_json::Value::as_str);
    // A key marked for anything other than signing is one this class has no
    // use for. `enc` is the case a real document carries and the reasoning is
    // the same for any other: a purpose nothing here reads is a purpose
    // nothing here should be reading a key for.
    if members.contains_key("use") && text("use") != Some("sig") {
        return Ok(None);
    }

    let alg = text("alg");
    let kind = if text("kty") == Some("RSA") && text("crv").is_none() {
        match alg {
            Some("RS256") => KeyKind::RsaPkcs1,
            Some("PS256") => KeyKind::RsaPss,
            Some(alg) if ours(alg) => return Err(carries_a_foreign_alg(alg)),
            Some(_) => return Ok(None),
            None => scheme.ok_or_else(|| {
                not_a_key_set(
                    "an RSA key in it carries no `alg`, and RS256 and PS256 are one key type \
                     under two schemes — name one as `{ rsaScheme: … }`, because a key read under \
                     the scheme it was not issued for verifies nothing and says nothing about \
                     why",
                )
            })?,
        }
    } else {
        let served = match (text("kty"), text("crv")) {
            (Some("EC"), Some("P-256")) => KeyKind::P256,
            (Some("OKP"), Some("Ed25519")) => KeyKind::Ed25519,
            // Every other kind — P-384, X25519, an `oct` secret — is one this
            // roster does not sign with, and the document keeps its other
            // keys.
            _ => return Ok(None),
        };
        match alg {
            None => served,
            Some(alg) if pair_alg(served) == Some(alg) => served,
            Some(alg) if ours(alg) => return Err(carries_a_foreign_alg(alg)),
            Some(_) => return Ok(None),
        }
    };

    let kid = match members.get("kid") {
        None => None,
        Some(serde_json::Value::String(kid)) => Some(kid.clone()),
        Some(_) => {
            return Err(not_a_key_set(
                "a key in it carries a `kid` that is not text, and a `kid` is the name a token \
                 asks for a key by",
            ));
        }
    };

    // Read by the one JWK reader this crate has, rather than picked apart
    // here: the curve check, the coordinate widths and the RSA modulus bounds
    // are that reader's, so a key in a set is validated by the same code as a
    // key a program read itself. It takes the members as they are parsed, so
    // the entry is not written and parsed a second time.
    let key = PublicKey::from_jwk_members(members, kind).map_err(|_| {
        not_a_key_set(
            "a key in it is not a key of the kind it says it is — a point off the curve, a \
             coordinate of the wrong width, or an RSA modulus outside the 2048 to 8192 bits \
             this roster admits",
        )
    })?;
    let spki = key.write(KeyFormat::Spki).map_err(|_| {
        Fault::fatal(format!(
            "{KEY_SET_NAME}::read could not write the SPKI of a key it had just read"
        ))
    })?;
    Ok(Some(Admitted { kid, kind, spki }))
}

/// The refusal for a key marked with one of this roster's algorithms that its
/// own kind cannot carry.
///
/// A document disagreeing with itself, and the one `alg` reading that is not a
/// skip: an algorithm we do not have says the key is for something else, while
/// one we do have on a kind that cannot carry it says the document is wrong
/// about its own key.
fn carries_a_foreign_alg(alg: &str) -> Fault {
    not_a_key_set(&format!(
        "a key in it is marked `{alg}`, which is not the algorithm its own kind carries"
    ))
}

/// Every key a document offers, admitted, in the order it offered them.
///
/// # Errors
///
/// A [`not_a_key_set`] for a document that is not one, for any of
/// [`admitted_key`]'s refusals, and for the two the set as a whole has: two
/// keys under one name, and more keys than [`MAX_KEYS`].
fn admitted_set(jwks: &str, scheme: Option<KeyKind>) -> Result<Vec<Admitted>, Fault> {
    if jwks.len() > MAX_KEY_SET {
        return Err(not_a_key_set(
            "it is longer than 1 MiB, and sixteen keys need only a few kilobytes",
        ));
    }
    affords_parse(jwks.as_bytes(), "Core\\Jwt\\KeySet::read")?;
    let document: serde_json::Value =
        serde_json::from_str(jwks).map_err(|_| not_a_key_set("it is not JSON"))?;
    let keys = document
        .get("keys")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            not_a_key_set(
                "it carries no `keys` array, which is the one member a JWKS document has \
                 (RFC 7517 § 5)",
            )
        })?;

    // The document's own length covers the copies of every `kid`, and once more
    // the material of one key, which is decoded and freed before the next one.
    nvs_runtime::affordable(
        Some(jwks.len().saturating_mul(2)),
        "Core\\Jwt\\KeySet::read",
    )?;

    let mut admitted: Vec<Admitted> = Vec::new();
    for entry in keys {
        let Some(key) = admitted_key(entry, scheme)? else {
            continue;
        };
        if let Some(kid) = &key.kid
            && admitted.iter().any(|held| held.kid.as_ref() == Some(kid))
        {
            return Err(not_a_key_set(&format!(
                "two of its keys are named `{kid}`, so a token asking for that key names two, and \
                 which one signed it is not a question a verifier may answer by trying both"
            )));
        }
        if admitted.len() == MAX_KEYS {
            return Err(not_a_key_set(&format!(
                "it offers more than {MAX_KEYS} keys this class can use, and a set is capped \
                 there so that a token costs one signature check whatever the document holds"
            )));
        }
        admitted.push(key);
    }
    Ok(admitted)
}

/// The `kid` length no key has, which is how a key carrying none is written.
const NO_KID: u32 = u32::MAX;

/// A kind as the one octet the frame carries.
///
/// The frame's own spelling rather than [`KeyKind::tag`]'s, paired with
/// [`kind_of_octet`]: the ABI tag is what compiled code writes into an argument
/// slot, and a private encoding that borrowed it would be a second reason that
/// number can never change.
const fn kind_octet(kind: KeyKind) -> u8 {
    match kind {
        KeyKind::P256 => 0,
        KeyKind::X25519 => 1,
        KeyKind::Ed25519 => 2,
        KeyKind::RsaPkcs1 => 3,
        KeyKind::RsaPss => 4,
    }
}

/// [`kind_octet`]'s inverse, and `None` for an octet it never wrote.
const fn kind_of_octet(octet: u8) -> Option<KeyKind> {
    Some(match octet {
        0 => KeyKind::P256,
        1 => KeyKind::X25519,
        2 => KeyKind::Ed25519,
        3 => KeyKind::RsaPkcs1,
        4 => KeyKind::RsaPss,
        _ => return None,
    })
}

/// The admitted keys as the one `bytes` a set's slot holds, or `None` for a
/// `kid` or a key longer than a four-octet length can name.
///
/// Per key: [`kind_octet`], then the `kid` and the SPKI, each behind a
/// four-octet big-endian length, with an absent `kid` written as [`NO_KID`].
/// A slot holds one value and a set holds several keys, so they are written
/// into one rather than built as an array of objects nothing would be allowed
/// to read back out.
fn framed(keys: &[Admitted]) -> Option<Vec<u8>> {
    let mut blob = Vec::with_capacity(framed_len(keys));
    for key in keys {
        blob.push(kind_octet(key.kind));
        match &key.kid {
            Some(kid) => {
                let len = u32::try_from(kid.len()).ok().filter(|len| *len != NO_KID)?;
                blob.extend_from_slice(&len.to_be_bytes());
                blob.extend_from_slice(kid.as_bytes());
            }
            None => blob.extend_from_slice(&NO_KID.to_be_bytes()),
        }
        blob.extend_from_slice(&u32::try_from(key.spki.len()).ok()?.to_be_bytes());
        blob.extend_from_slice(&key.spki);
    }
    Some(blob)
}

/// How many bytes [`framed`] writes for `keys`: a kind and two lengths per key,
/// and the texts behind them.
fn framed_len(keys: &[Admitted]) -> usize {
    keys.iter()
        .map(|key| 9 + key.kid.as_ref().map_or(0, String::len) + key.spki.len())
        .sum()
}

/// The four-octet length at `at`, or `None` for a blob that ends inside it.
fn length_at(blob: &[u8], at: usize) -> Option<u32> {
    let four: [u8; 4] = blob.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(four))
}

/// One key as a set holds it: the name the document gave it, the kind it was
/// read as and its material, borrowed out of the frame rather than copied.
type Held<'a> = (Option<&'a str>, KeyKind, &'a [u8]);

/// The keys a set holds, as [`framed`] wrote them, and `None` for a blob it did
/// not write.
///
/// Borrowing rather than owning: a lookup reads one key out of a set and the
/// set outlives the call, so nothing here is copied to answer a question about
/// it.
fn keys_in(blob: &[u8]) -> Option<Vec<Held<'_>>> {
    let mut out = Vec::new();
    let mut at = 0_usize;
    while at < blob.len() {
        let kind = kind_of_octet(*blob.get(at)?)?;
        at = at.checked_add(1)?;
        let named = length_at(blob, at)?;
        at = at.checked_add(4)?;
        let kid = if named == NO_KID {
            None
        } else {
            let len = usize::try_from(named).ok()?;
            let kid = std::str::from_utf8(blob.get(at..at.checked_add(len)?)?).ok()?;
            at = at.checked_add(len)?;
            Some(kid)
        };
        let len = usize::try_from(length_at(blob, at)?).ok()?;
        at = at.checked_add(4)?;
        let spki = blob.get(at..at.checked_add(len)?)?;
        at = at.checked_add(len)?;
        out.push((kid, kind, spki));
    }
    Some(out)
}

nvs_runtime::nvs_helper! {
    /// `Core\Jwt\KeySet::read(tainted string $jwks, {rsaScheme?}): Jwt\KeySet`
    /// — the admission, and the only place this class decides anything about a
    /// key.
    ///
    /// Every rule about what may be in the set is applied here, so a
    /// verification is a lookup and a signature check and nothing else. The
    /// module doc's *a key set is an admission* section is the home of why a
    /// key is skipped where a document is refused, and of what a set spends.
    fn nvs_core_jwt_key_set_read(_ctx, args: [2]) {
        // Unreachable from source: the row declares a `string`, so `nvs_types`
        // refuses another tag at `E0401`.
        let jwks = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{KEY_SET_NAME}::read expected a `string` for $jwks, got tag {}",
                args[0].tag_byte()
            ))
        })?;

        let scheme = match args[1].as_int() {
            None => None,
            Some(tag) => {
                // Unreachable from source for the reason above: the option is
                // a closed enum, so an argument is one of its cases.
                let kind = KeyKind::from_tag(tag).ok_or_else(|| {
                    Fault::fatal(format!(
                        "{KEY_SET_NAME}::read expected a `{}` case for $rsaScheme, got tag {tag}",
                        crypto::KEY_KIND_NAME
                    ))
                })?;
                if !matches!(kind, KeyKind::RsaPkcs1 | KeyKind::RsaPss) {
                    return Err(Fault::thrown_as(
                        ThrownClass::Logic,
                        format!(
                            "{KEY_SET_NAME}::read(): {{ rsaScheme: … }} names a kind that is not \
                             an RSA one, and it is the scheme an RSA key carrying no `alg` is \
                             read under — RS256 and PS256 being the two one key type carries. \
                             Every other kind names its own algorithm, so there is nothing \
                             here for it to choose."
                        ),
                    ));
                }
                Some(kind)
            }
        };

        let admitted = admitted_set(jwks, scheme)?;
        // Asked once with the real number, as `sign` does: the set's size is
        // known exactly here, and it is what the object goes on holding.
        nvs_runtime::affordable(Some(framed_len(&admitted)), "Core\\Jwt\\KeySet::read")?;
        let blob = framed(&admitted).ok_or_else(|| {
            Fault::fatal(format!(
                "{KEY_SET_NAME}::read admitted a key whose `kid` or SPKI is longer than a set \
                 can name"
            ))
        })?;
        Ok(crate::instance::build(&KEY_SET, [Value::bytes(NvsStr::new(&blob))]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::vectors as webcrypto;
    use nvs_runtime::OwnedValue;

    /// The one fresh reference a helper call gave back or a test built, owned by the test.
    fn owned(value: Value) -> OwnedValue {
        #[expect(
            unsafe_code,
            reason = "each test value is built fresh, and this frame owns its one reference"
        )]
        unsafe {
            OwnedValue::from_raw(value)
        }
    }

    /// A token signed under `key`, with `payload` verbatim and `header`
    /// verbatim — the shape an attacker gets to build, so the test can build
    /// it too.
    fn token_of(header: &str, payload: &str, key: &[u8], sign: bool) -> String {
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(payload)
        );
        let signature = if sign {
            URL_SAFE_NO_PAD.encode(crate::hash::hmac_sha256(key, input.as_bytes()))
        } else {
            String::new()
        };
        format!("{input}.{signature}")
    }

    /// Stage 4's JWT check — `rule:security/algorithm-comes-from-the-key`'s first bullet, which is the whole
    /// reason this entry is on the roster: `alg` is compared against the key's
    /// algorithm and never consulted to select one.
    ///
    /// Asserted over the construction rather than through the registry, for
    /// [`crate::csrf`]'s reason: what could go wrong is that a string out of
    /// the token reaches a decision, and the three tokens below are exactly
    /// the ones that would get somewhere if it did — `none` with no signature,
    /// `none` with the signature of the token it was altered from, and an
    /// algorithm we do not have. All three take the same path as a forgery.
    #[test]
    fn a_jwt_with_an_unexpected_algorithm_is_refused() {
        let key = [9_u8; MIN_KEY_LEN];
        let payload = r#"{"sub":"ada","iat":0,"exp":4102444800}"#;

        // The baseline: this header, this payload, this key. Whatever the
        // three below fail on, it is not the payload.
        let honest = token_of(HEADER, payload, &key, true);
        let parts = honest.split('.');
        let signature = parts.clone().nth(2).expect("three parts");
        assert_eq!(parts.clone().count(), 3, "a JWT is three parts");

        // `alg: none` with the signature stripped — the attack the bullet
        // names first. There is no arm to reach: the comparison against ALG
        // fails before anything is decoded.
        let stripped = token_of(r#"{"alg":"none","typ":"JWT"}"#, payload, &key, false);
        assert_eq!(
            stripped.split('.').nth(2),
            Some(""),
            "the attack is that an empty signature is accepted"
        );

        // `alg: none` carrying the *honest* token's signature, which a class
        // that selected its verifier from the header would not even look at.
        let carried = format!(
            "{}.{signature}",
            stripped.rsplit_once('.').expect("three parts").0
        );

        // And an algorithm nobody here has. A class that matched on the field
        // would need an arm; this one needs none, which is what makes the
        // refusal total rather than exhaustive.
        let other = token_of(r#"{"alg":"RS256","typ":"JWT"}"#, payload, &key, true);

        for (label, token) in [
            ("alg: none, no signature", &stripped),
            ("alg: none, borrowed signature", &carried),
            ("alg: RS256", &other),
        ] {
            let header = token.split('.').next().expect("a first part");
            let decoded = URL_SAFE_NO_PAD
                .decode(header)
                .expect("the header is base64url");
            let parsed: serde_json::Value =
                serde_json::from_slice(&decoded).expect("the header is JSON");
            let alg = parsed.get("alg").and_then(serde_json::Value::as_str);
            assert_ne!(alg, Some(ALG), "{label} does not claim our algorithm");
            assert_ne!(token, &honest, "{label} is not the honest token");
        }

        // The honest one does claim it, so the comparison above is doing work
        // rather than being true of every token.
        let header = URL_SAFE_NO_PAD
            .decode(honest.split('.').next().expect("a first part"))
            .expect("the header is base64url");
        let parsed: serde_json::Value =
            serde_json::from_slice(&header).expect("the header is JSON");
        assert_eq!(
            parsed.get("alg").and_then(serde_json::Value::as_str),
            Some(ALG),
            "the header this class writes is the one it accepts"
        );

        // The signature is over the header as well as the payload, which is
        // what makes swapping the header detectable at all: the borrowed
        // signature above is a tag for different bytes.
        let input = stripped.rsplit_once('.').expect("three parts").0;
        assert_ne!(
            URL_SAFE_NO_PAD.encode(crate::hash::hmac_sha256(&key, input.as_bytes())),
            signature,
            "the header is inside the signing input, so a swapped one does not verify"
        );
    }

    /// Every claim comes back as text or not at all — the module doc's *a
    /// claim is text* section, which is where `rule:security/verification-does-not-launder`'s qualifier forces
    /// the element type.
    #[test]
    fn a_claim_is_text_or_it_is_refused() {
        for (json, want) in [
            (r#""ada""#, Some("ada")),
            ("42", Some("42")),
            ("-1", Some("-1")),
            ("true", Some("true")),
            ("null", None),
            ("[1]", None),
            (r#"{"a":1}"#, None),
        ] {
            let value: serde_json::Value = serde_json::from_str(json).expect("the fixture is JSON");
            assert_eq!(
                claim_text(&value).as_deref(),
                want,
                "the claim value {json} comes back as {want:?}"
            );
        }
    }

    /// One long string costs its own length, a string with an escape twice its
    /// length more, and a list costs per value, so a claim of many megabytes is
    /// asked for once and a dense list is refused. An object costs its first
    /// node. A `,` inside a string, escaped quote or not, is not a value.
    #[test]
    fn a_parse_is_bounded_by_its_text_and_its_values() {
        // Two of each are enough to tell a count per value from a constant.
        let repeats = 2;
        let long = format!(r#"{{"sub":"{}"}}"#, "a,b\\\",".repeat(repeats));
        let decoded = 2 * r#"a,b\","#.len() * repeats;
        assert_eq!(
            parse_bound(long.as_bytes()),
            long.len() + decoded + 3 * PARSE_PER_VALUE + PARSE_PER_OBJECT
        );
        // With no escape the string is copied once, straight out of the text.
        let plain = br#"{"sub":"a,b"}"#;
        assert_eq!(
            parse_bound(plain),
            plain.len() + 3 * PARSE_PER_VALUE + PARSE_PER_OBJECT
        );
        // A string that never ends is decoded to the end of the text.
        assert_eq!(parse_bound(br#""\nab"#), 5 + 2 * 4 + PARSE_PER_VALUE);
        // `repeats + 1` numbers and the array around them.
        let list = format!("[{}0]", "0,".repeat(repeats));
        assert_eq!(
            parse_bound(list.as_bytes()),
            list.len() + (repeats + 2) * PARSE_PER_VALUE
        );
    }

    /// Each copy a member makes of a claim, a name, a `kid`, a token or a key
    /// set asks the memory limit before it is made. A control character takes
    /// six bytes in JSON, so a claim's text is written many times its size.
    // covers: Core\Jwt::sign, Core\Jwt::signObject, Core\Jwt::verify, Core\Jwt\KeySet::read
    #[test]
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    fn a_token_and_a_key_set_stop_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit;

        let bag = |entries: &mut dyn Iterator<Item = (String, OwnedValue)>| {
            let mut bag = NvsArray::new();
            for (name, held) in entries {
                bag.set(NvsStr::new(name.as_bytes()), held.into_raw());
            }
            OwnedValue::from(bag)
        };
        let one = |name: &str, claim: &str| {
            bag(&mut std::iter::once((
                name.to_owned(),
                OwnedValue::text(claim),
            )))
        };
        let control = "\u{1}".repeat(1 << 20);
        let long_claim = one("sub", &control);
        let long_name = one(&control, "ada");
        let short = one("sub", "ada");
        let many = bag(&mut (0..1 << 16).map(|n| (format!("k{n}"), OwnedValue::text(""))));

        let octets = [7_u8; 32];
        let key = owned(Value::bytes(NvsStr::new(&octets)));
        let lifetime = owned(crate::time::duration_of(60 * 1_000_000_000));
        let kid = OwnedValue::text(&control);
        let pair = owned(
            nvs_runtime::call(
                crypto::nvs_core_crypto_generate_key_pair::HELPER,
                &mut nvs_runtime::Ctx::buffered(),
                &[Value::int(KeyKind::Ed25519.tag())],
            )
            .expect("an Ed25519 pair is generated"),
        );
        let (private, _) = pair_at(&[pair.get()], 0, "sign").expect("the pair reads back");
        let jwk = embedded_jwk(&private, "sign").expect("a pair has a public half");

        let honest = |claim: &str| {
            let payload = format!(r#"{{"sub":"{claim}","exp":4102444800}}"#);
            OwnedValue::text(&token_of(HEADER, &payload, &octets, true))
        };
        let plain = honest(&"a".repeat(4 << 20));
        let escaped = honest(&format!("\\n{}", "a".repeat(4 << 20)));
        let no_text = OwnedValue::text(&token_of(
            HEADER,
            &format!(r#"{{"{}":null,"exp":4102444800}}"#, "a".repeat(4 << 20)),
            &octets,
            true,
        ));
        let forged = OwnedValue::text(&format!(
            "{}{}",
            token_of(HEADER, "{}", &octets, false),
            "A".repeat(4 << 20)
        ));

        let set = |member: &str| {
            let open = jwk.strip_suffix('}').expect("a JWK is an object");
            OwnedValue::text(&format!(r#"{{"keys":[{open},{member}}}]}}"#))
        };
        let named = set(&format!(r#""kid":"{}""#, "a".repeat(1000 << 10)));
        let objects = set(&format!(r#""more":[{}0]"#, r#"{"a":0},"#.repeat(16 << 10)));

        let none = Value::null();
        let (key, lifetime, pair) = (key.get(), lifetime.get(), pair.get());
        let sign = nvs_core_jwt_sign::HELPER;
        let sign_object = nvs_core_jwt_sign_object::HELPER;
        let verify = nvs_core_jwt_verify::HELPER;
        let read = nvs_core_jwt_key_set_read::HELPER;
        let cases: [(&str, nvs_runtime::Helper, &[Value]); 10] = [
            (
                "a long claim",
                sign,
                &[long_claim.get(), lifetime, key, none, none, none],
            ),
            (
                "a long name",
                sign,
                &[long_name.get(), lifetime, key, none, none, none],
            ),
            (
                "a long kid",
                sign,
                &[short.get(), lifetime, key, kid.get(), none, none],
            ),
            (
                "an object of many names",
                sign_object,
                &[many.get(), lifetime, pair, none, none, none],
            ),
            ("a forged signature", verify, &[forged.get(), key]),
            ("a long claim read", verify, &[plain.get(), key]),
            ("an escaped claim read", verify, &[escaped.get(), key]),
            ("a long name with no text", verify, &[no_text.get(), key]),
            ("a set with a long kid", read, &[named.get(), none]),
            ("a set with many objects", read, &[objects.get(), none]),
        ];
        let past = cases.map(|(name, helper, args)| (name, most_past_the_limit(helper, args)));
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// A `typ` is compared in any case and without one `application/` prefix.
    #[test]
    fn a_typ_is_compared_in_any_case_and_without_its_prefix() {
        for (got, want) in [
            ("at+jwt", "AT+JWT"),
            ("Application/at+jwt", "at+jwt"),
            ("at+jwt", "application/AT+jwt"),
            ("application/", ""),
        ] {
            assert!(super::same_typ(got, want), "{got} and {want}");
        }
        for (got, want) in [
            ("JWT", "at+jwt"),
            ("application/application/at+jwt", "at+jwt"),
            ("application", ""),
            ("ééééééé", "at+jwt"),
        ] {
            assert!(!super::same_typ(got, want), "{got} and {want}");
        }
    }

    /// [`header_of`]'s bytes as text, under no memory limit.
    fn header_text(alg: &str, jwk: Option<&str>, kid: Option<&str>, typ: &str) -> String {
        let written = header_of(alg, jwk, kid, typ, "Core\\Jwt::sign").expect("no limit is set");
        String::from_utf8(written).expect("a header is UTF-8")
    }

    /// The hand-written header and the assembled one are the same bytes, so
    /// the spelling in the file stays the thing a reader can check the writer
    /// against.
    #[test]
    fn the_default_header_is_the_written_constant() {
        assert_eq!(header_text(ALG, None, None, TYP), HEADER);
    }

    /// `{alg, jwk?, kid?, typ}`, sorted, whatever order the bag was written in
    /// and whatever the members hold — a claim-shaped `kid` is escaped rather
    /// than closing the object it is inside.
    #[test]
    fn a_header_is_sorted_and_its_members_are_escaped() {
        assert_eq!(
            header_text("ES256", Some(r#"{"crv":"P-256"}"#), Some("2026"), "at+jwt"),
            r#"{"alg":"ES256","jwk":{"crv":"P-256"},"kid":"2026","typ":"at+jwt"}"#
        );
        assert_eq!(
            header_text("EdDSA", None, Some(r#"a"},"alg":"none"#), TYP),
            r#"{"alg":"EdDSA","kid":"a\"},\"alg\":\"none","typ":"JWT"}"#
        );
    }

    /// The scheme a key-set case names for an RSA key carrying no `alg`, and
    /// `None` for a case naming none.
    ///
    /// A case spells it as the JWS algorithm, because that is what the document
    /// would have carried; `{ rsaScheme: … }` takes the kind.
    fn rsa_scheme(case: &serde_json::Value, name: &str) -> Option<KeyKind> {
        case.pointer("/rsaScheme")
            .and_then(serde_json::Value::as_str)
            .map(|alg| match alg {
                "RS256" => KeyKind::RsaPkcs1,
                "PS256" => KeyKind::RsaPss,
                other => panic!("{name} names an rsaScheme this roster has no kind for: {other}"),
            })
    }

    /// The keys one token is verified against, as the frame a `Core\Jwt\KeySet`
    /// holds: the set its `keySet` names, or the first, which is the wide one.
    ///
    /// Through [`admitted_set`] and [`framed`] rather than assembled here, so a
    /// replayed token is found a key by exactly the code a program's set answers
    /// with.
    fn key_frame(case: &serde_json::Value) -> Vec<u8> {
        let at = case
            .pointer("/keySet")
            .and_then(serde_json::Value::as_u64)
            .map_or(0, |at| usize::try_from(at).expect("a key set index"));
        let set = webcrypto::node("/jws/keySets")
            .as_array()
            .and_then(|sets| sets.get(at))
            .unwrap_or_else(|| panic!("the vector set has no key set {at}"));
        let name = webcrypto::text(set, "/name");
        let admitted = admitted_set(webcrypto::text(set, "/jwks"), rsa_scheme(set, name))
            .unwrap_or_else(|_| panic!("{name} is a set a token is verified against"));
        framed(&admitted).unwrap_or_else(|| panic!("{name} frames"))
    }

    /// A whole number the set records at `at`, or a panic naming where it is
    /// missing — a case whose clock defaulted to zero would refuse every token
    /// it holds and look like a passing test.
    fn whole(node: &serde_json::Value, at: &str) -> i64 {
        node.pointer(at)
            .and_then(serde_json::Value::as_i64)
            .unwrap_or_else(|| panic!("the vector set has no whole number at {at}"))
    }

    /// What one case asks of its token: its own `now` and options over
    /// `/jws/defaults`, which is where a case naming neither gets its issuer,
    /// audience, clock and leeway.
    fn asked_of(case: &serde_json::Value) -> Issued<'_> {
        let defaults = webcrypto::node("/jws/defaults");
        Issued {
            token: webcrypto::text(case, "/token"),
            issuer: webcrypto::text(defaults, "/issuer"),
            audience: webcrypto::text(defaults, "/audience"),
            leeway: whole(defaults, "/leeway"),
            typ: case
                .pointer("/options/typ")
                .and_then(serde_json::Value::as_str),
            nonce: case
                .pointer("/options/nonce")
                .and_then(serde_json::Value::as_str),
            max_age: case
                .pointer("/options/maximumAge")
                .and_then(serde_json::Value::as_i64),
            now: case
                .pointer("/now")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or_else(|| whole(defaults, "/now")),
        }
    }

    /// Every key set the frozen vector file carries is admitted or refused
    /// exactly as the script that wrote it judged, and an admitted one holds
    /// exactly the keys it names, in order.
    ///
    /// The file is the proof rather than a table here, for
    /// [`crate::tests::vectors`]'s reason: the set's JWKS documents are the
    /// ones a browser's own exports assemble into, and its `kids` are what an
    /// independent reading of the same rules admitted from them.
    #[test]
    fn webcrypto_jws_key_sets_admit_or_refuse_as_recorded() {
        let sets = webcrypto::node("/jws/keySets")
            .as_array()
            .expect("the vector set writes /jws/keySets as an array");
        assert!(!sets.is_empty(), "the set carries key-set cases at all");

        for case in sets {
            let name = webcrypto::text(case, "/name");
            let read = admitted_set(webcrypto::text(case, "/jwks"), rsa_scheme(case, name));

            if webcrypto::text(case, "/outcome") == "refused" {
                assert!(read.is_err(), "{name} is refused whole");
                continue;
            }

            let admitted = read.unwrap_or_else(|_| panic!("{name} is admitted"));
            let wanted: Vec<Option<&str>> = case
                .pointer("/kids")
                .and_then(serde_json::Value::as_array)
                .expect("an admitted case names the kids it admits")
                .iter()
                .map(serde_json::Value::as_str)
                .collect();
            let named: Vec<Option<&str>> = admitted.iter().map(|key| key.kid.as_deref()).collect();
            assert_eq!(named, wanted, "{name} admits exactly the keys it names");
        }
    }

    /// A set writes every key it admitted and reads all of them back — the
    /// `kid`, the kind and the material of each, and nothing between two keys
    /// that the frame cannot tell apart.
    #[test]
    fn a_set_reads_back_every_key_it_framed() {
        let case = webcrypto::node("/jws/keySets")
            .as_array()
            .and_then(|sets| sets.first())
            .expect("the first key-set case is the wide one");
        let admitted = admitted_set(webcrypto::text(case, "/jwks"), Some(KeyKind::RsaPss))
            .expect("the wide case is admitted");
        assert!(
            admitted.len() > 1,
            "the wide case holds several keys, so the frame is asked to separate them"
        );

        let blob = framed(&admitted).expect("a key set of this size frames");
        let read = keys_in(&blob).expect("what this module framed, this module reads");
        assert_eq!(read.len(), admitted.len(), "every key comes back");
        for (held, (kid, kind, spki)) in admitted.iter().zip(read) {
            assert_eq!(kid, held.kid.as_deref(), "the kid comes back as it went in");
            assert_eq!(kind, held.kind, "the kind comes back as it went in");
            assert_eq!(spki, held.spki, "the material comes back as it went in");
            // And it is still a key, read under the kind the frame carried:
            // storing an encoding nothing reads back would be a set that
            // admits keys it cannot use.
            assert!(
                PublicKey::read(spki, kind, KeyFormat::Spki).is_ok(),
                "a framed key is a key of its own kind"
            );
        }

        // A key carrying no `kid` is written as one, rather than as an empty
        // name a token could ask for.
        let none = framed(&[Admitted {
            kid: None,
            kind: KeyKind::P256,
            spki: vec![7, 7, 7],
        }])
        .expect("one key frames");
        let empty = framed(&[Admitted {
            kid: Some(String::new()),
            kind: KeyKind::P256,
            spki: vec![7, 7, 7],
        }])
        .expect("one key frames");
        assert_ne!(none, empty, "no kid and an empty kid are different keys");
        assert_eq!(keys_in(&none).expect("it reads back")[0].0, None);
        assert_eq!(keys_in(&empty).expect("it reads back")[0].0, Some(""));
    }

    /// The frame's octet and the kind it stands for are one relation, read in
    /// both directions, and no octet outside it reads as a kind.
    #[test]
    fn every_kind_survives_the_frames_own_octet() {
        let kinds = [
            KeyKind::P256,
            KeyKind::X25519,
            KeyKind::Ed25519,
            KeyKind::RsaPkcs1,
            KeyKind::RsaPss,
        ];
        let written: Vec<u8> = kinds.iter().copied().map(kind_octet).collect();
        let back: Vec<Option<KeyKind>> = written.iter().copied().map(kind_of_octet).collect();
        assert_eq!(
            back,
            kinds.map(Some).to_vec(),
            "every kind reads back as itself"
        );
        assert_eq!(
            written
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            kinds.len(),
            "no two kinds share an octet"
        );
        assert_eq!(
            kind_of_octet(u8::MAX),
            None,
            "an octet it never wrote is not a kind"
        );
    }

    /// Every kind but the one that agrees carries exactly one JWS algorithm,
    /// and the four are distinct — a table that collapsed two kinds onto one
    /// `alg` would be a key signing under a scheme it was not read as.
    #[test]
    fn each_kind_carries_one_algorithm_and_x25519_carries_none() {
        let kinds = [
            KeyKind::P256,
            KeyKind::X25519,
            KeyKind::Ed25519,
            KeyKind::RsaPkcs1,
            KeyKind::RsaPss,
        ];
        let named: Vec<&str> = kinds.iter().copied().filter_map(pair_alg).collect();
        assert_eq!(named, ["ES256", "EdDSA", "RS256", "PS256"]);
        assert_eq!(pair_alg(KeyKind::X25519), None);
    }

    /// Every token the frozen set records as verifiable verifies at the second
    /// the set judged it at, and answers exactly the claims it says it carries.
    ///
    /// Replayed through [`issued_claims`] rather than through a call, because
    /// that is the level the clock is an argument at: every one of these tokens
    /// carries an `exp`, so a replay against the wall clock asserts nothing from
    /// the day it passes. The tokens are WebCrypto's own output and the claims
    /// are what an independent reading of the same rules admitted from them, so
    /// the file is the proof and there is no table here.
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn webcrypto_jws_vectors_verify_to_their_claims() {
        let cases = webcrypto::vectors("jws");
        assert!(!cases.is_empty(), "the set carries JWS vectors at all");

        for case in cases {
            let name = webcrypto::text(case, "/name");
            let blob = key_frame(case);
            let keys = keys_in(&blob).expect("what this module framed, this module reads");
            let claims = match issued_claims(&asked_of(case), |kid| found_key(&keys, kid)) {
                Ok(claims) => claims,
                Err(Fault::Thrown(_, said)) => panic!("{name} verifies, and was refused: {said}"),
                Err(_) => panic!("{name} verifies"),
            };
            assert_eq!(
                claims,
                webcrypto::text(case, "/payload"),
                "{name} answers the claims it carries, byte for byte"
            );
        }
    }

    /// Every token the frozen set records as refused is refused, and what the
    /// refusal may say is decided by where it was refused rather than by what
    /// was wrong with it.
    ///
    /// `policy` and `authenticity` are the two a forger picks between, so both
    /// get [`not_issued`]'s one sentence, which names nothing about the case.
    /// `time` and `claims` are reached only under a signature that held, so both
    /// say what is wrong. The set records `claims` for a token carrying no
    /// numeric `exp`, and this module answers that with the expiry error rather
    /// than with [`claim_refused`]: a token with no `exp` is
    /// `rule:security/jwt-expiry-is-mandatory` rather than a claim the issuer
    /// and this program disagree about.
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn webcrypto_jws_refusals_are_each_refused_with_their_recorded_kind() {
        let cases = webcrypto::refusals("jws");
        assert!(!cases.is_empty(), "the set carries JWS refusals at all");
        let Fault::Thrown(_, one_sentence) = not_issued() else {
            panic!("`not_issued` is a thrown refusal");
        };

        for case in cases {
            let name = webcrypto::text(case, "/name");
            let blob = key_frame(case);
            let keys = keys_in(&blob).expect("what this module framed, this module reads");
            let Err(Fault::Thrown(class, said)) =
                issued_claims(&asked_of(case), |kid| found_key(&keys, kid))
            else {
                panic!("{name} is refused, and refused by a throw");
            };
            assert!(
                matches!(class, ThrownClass::Runtime),
                "{name} is a verdict on the token rather than a bug in the program"
            );
            match webcrypto::text(case, "/kind") {
                "policy" | "authenticity" => assert_eq!(
                    said, one_sentence,
                    "{name} is refused before the signature held, so it says the one sentence"
                ),
                "time" => assert!(
                    said.contains("Expiry is not optional"),
                    "{name} is the expiry error: {said}"
                ),
                "claims" => assert!(
                    said.contains("the token is authentic and")
                        || said.contains("carries no `exp`"),
                    "{name} names the claim it is about: {said}"
                ),
                other => panic!("{name} records a kind this test has no rule for: {other}"),
            }
        }
    }

    /// An `nbf` is checked whatever its JSON type is. One that is not a whole
    /// number of seconds is refused, so no form of it turns the check off.
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn an_nbf_of_any_json_type_is_checked() {
        use super::fuzz_door::{
            JWT_AUDIENCE, JWT_ISSUER, JWT_NOW, JwtPair, jwt_issued, jwt_key_set,
        };

        let pair = JwtPair::P256;
        let set = jwt_key_set(&format!(r#"{{"keys":[{}]}}"#, pair.jwk()), None)
            .expect("the fixed key is a set");
        let accepted = |nbf: &str| {
            let claims = format!(
                r#"{{"iss":"{JWT_ISSUER}","aud":"{JWT_AUDIENCE}","exp":{}{nbf}}}"#,
                JWT_NOW + 600
            );
            let token = pair.token(br#"{"alg":"ES256"}"#, claims.as_bytes());
            jwt_issued(&token, &set).is_some()
        };

        assert!(accepted(""), "a token with no `nbf`");
        assert!(
            accepted(&format!(r#","nbf":{JWT_NOW}"#)),
            "a token that is valid now"
        );
        for nbf in [
            "4102444800",
            "4102444800.5",
            r#""4102444800""#,
            "1e300",
            "18446744073709551615",
            "null",
            "[4102444800]",
        ] {
            assert!(!accepted(&format!(r#","nbf":{nbf}"#)), "an `nbf` of {nbf}");
        }
    }

    /// A boolean field of one case, or a panic naming it — [`whole`]'s reason:
    /// a `deterministic` that defaulted to `false` would quietly move a case
    /// out of the byte-for-byte test and into the weaker one.
    fn flag(case: &serde_json::Value, at: &str) -> bool {
        case.pointer(at)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or_else(|| panic!("the vector set has no boolean at {at}"))
    }

    /// The private key one signing case names, and the algorithm its kind
    /// signs under.
    ///
    /// `/jws/keys` holds the PKCS#8 every case signs from, and the kind is
    /// found by asking [`pair_alg`] which one carries the `alg` the set
    /// recorded — so there is no table here to come to disagree with the one
    /// the module signs by.
    fn signing_key(case: &serde_json::Value) -> Signer<'static> {
        let named = webcrypto::text(case, "/key");
        let key = webcrypto::node(&format!("/jws/keys/{named}"));
        let alg = webcrypto::text(key, "/alg");
        let kind = [
            KeyKind::P256,
            KeyKind::X25519,
            KeyKind::Ed25519,
            KeyKind::RsaPkcs1,
            KeyKind::RsaPss,
        ]
        .into_iter()
        .find(|kind| pair_alg(*kind) == Some(alg))
        .unwrap_or_else(|| panic!("{named} signs under {alg}, which no kind carries"));
        let pair = PrivateKey::read(&webcrypto::octets(key, "/pkcs8"), kind)
            .unwrap_or_else(|| panic!("{named}'s PKCS#8 is a key of its own kind"));
        Signer::Pair(pair, alg)
    }

    /// The claims one signing case carries, as the array a call site wrote.
    ///
    /// The set writes them as `[[name, value], …]` rather than as an object,
    /// because the payload's order is the caller's order and JSON does not
    /// promise one.
    fn claims_of(case: &serde_json::Value) -> NvsArray {
        let written = case
            .pointer("/claims")
            .and_then(serde_json::Value::as_array)
            .expect("a text-claims case carries its claims as pairs");
        let mut claims = NvsArray::new();
        for pair in written {
            claims.set(
                NvsStr::new(webcrypto::text(pair, "/0").as_bytes()),
                Value::text(webcrypto::text(pair, "/1")),
            );
        }
        claims
    }

    /// What one signing case asks for, as the value `sign` has settled by the
    /// time it writes a token: `options` is the bag a call site wrote, and
    /// `clock` and `lifetime` are the pair [`registered_pair`] would have
    /// answered with.
    fn signing_of<'a>(
        case: &'a serde_json::Value,
        claims: &'a NvsArray,
        signer: Signer<'a>,
    ) -> Signing<'a> {
        let now = whole(case, "/clock");
        Signing {
            claims,
            signer,
            kid: case
                .pointer("/options/kid")
                .and_then(serde_json::Value::as_str),
            typ: case
                .pointer("/options/typ")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(TYP),
            embed: case
                .pointer("/options/embedKey")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            now,
            exp: now + whole(case, "/lifetime"),
        }
    }

    /// A compact token without its signature — the two encoded segments, which
    /// are what a randomized algorithm still fixes.
    fn signing_input_of(token: &str) -> &str {
        token
            .rsplit_once('.')
            .expect("a compact token has three segments")
            .0
    }

    /// The token this module writes for a case the set signed deterministically
    /// is WebCrypto's own token, octet for octet, at the second the set signed
    /// it at.
    ///
    /// Replayed through [`signed_token`] rather than through a call, for
    /// [`Signing`]'s reason: `iat` and `exp` are what the clock puts in the
    /// payload, so a signature taken at the wall clock is a signature over
    /// different bytes and asserts nothing about these. The set's structured
    /// case is the one this cannot reach — its claims are a Novis object, which
    /// only a program builds — and it is skipped out loud.
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn webcrypto_jws_signs_reproduce_every_deterministic_token_byte_for_byte() {
        let cases = webcrypto::signs("jws");
        assert!(
            !cases.is_empty(),
            "the set carries JWS signing cases at all"
        );

        let mut replayed = 0;
        for case in cases {
            let name = webcrypto::text(case, "/name");
            if !flag(case, "/deterministic") {
                continue;
            }
            if case.pointer("/claims").is_none() {
                assert!(
                    case.pointer("/structured").is_some(),
                    "{name} carries claims of one of the two kinds the set writes"
                );
                continue;
            }

            let claims = claims_of(case);
            let token = match signed_token(signing_of(case, &claims, signing_key(case))) {
                Ok(token) => token,
                Err(Fault::Thrown(_, said)) => panic!("{name} signs, and was refused: {said}"),
                Err(_) => panic!("{name} signs"),
            };
            let header = URL_SAFE_NO_PAD
                .decode(token.split('.').next().expect("a compact token's header"))
                .expect("this module writes url-safe base64");
            assert_eq!(
                String::from_utf8(header).expect("this module writes a header as UTF-8"),
                webcrypto::text(case, "/header"),
                "{name} writes the header the set recorded, canonically"
            );
            assert_eq!(
                token,
                webcrypto::text(case, "/token"),
                "{name} is WebCrypto's own token"
            );
            replayed += 1;
        }
        assert!(
            replayed > 0,
            "the set carries a deterministic signing case with text claims"
        );
    }

    /// The set's randomized signing case is replayed as far as a randomized
    /// algorithm can be: the two encoded segments are the set's own octets, and
    /// the signature this module wrote verifies under the pair's public half.
    ///
    /// `deterministic` is the set's own word for which cases those are, so the
    /// test reads it rather than naming one. What the header segment carries
    /// here is this case's whole point — `embedKey` writing the pair's public
    /// half as RFC 7638's minimal JWK — so an embedded key that drifted from
    /// the one that signs is a failure of the first assertion.
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn webcrypto_jws_signs_reproduce_the_randomized_token_as_far_as_it_is_fixed() {
        let mut checked = 0;
        for case in webcrypto::signs("jws") {
            let name = webcrypto::text(case, "/name");
            if flag(case, "/deterministic") {
                continue;
            }

            let claims = claims_of(case);
            let signer = signing_key(case);
            let (public, alg) = match &signer {
                Signer::Pair(pair, alg) => (
                    pair.public()
                        .unwrap_or_else(|| panic!("{name}'s pair derives the half that checks it")),
                    *alg,
                ),
                Signer::Shared(_) => panic!("{name} signs under a key pair"),
            };
            let token = match signed_token(signing_of(case, &claims, signer)) {
                Ok(token) => token,
                Err(Fault::Thrown(_, said)) => panic!("{name} signs, and was refused: {said}"),
                Err(_) => panic!("{name} signs"),
            };

            let input = signing_input_of(&token);
            assert_eq!(
                input,
                signing_input_of(webcrypto::text(case, "/token")),
                "{name}'s header and payload are the set's own, under {alg}"
            );
            let signature = URL_SAFE_NO_PAD
                .decode(&token[input.len() + 1..])
                .expect("this module writes url-safe base64");
            let verifying = public
                .verifying()
                .unwrap_or_else(|| panic!("{name}'s public half checks a signature"));
            assert!(
                crypto::verify_signature(&verifying, input.as_bytes(), &signature).is_some(),
                "{name}'s signature verifies under the key that wrote it"
            );
            checked += 1;
        }
        assert!(
            checked > 0,
            "the set carries a signing case a randomized algorithm signed"
        );
    }

    /// One call of `sign` as compiled code makes it, under a shared key and no
    /// options, answering the token or the refusal.
    fn signed(
        ctx: &mut nvs_runtime::Ctx,
        claims: &[(&str, &str)],
        lifetime_nanos: i64,
        key: &[u8],
    ) -> Result<String, i32> {
        let mut bag = NvsArray::new();
        for (name, value) in claims {
            bag.set(NvsStr::new(name.as_bytes()), Value::text(value));
        }
        // The callee borrows its args, so this frame owns them.
        let args = [
            Value::array(bag),
            crate::time::duration_of(lifetime_nanos),
            Value::bytes(NvsStr::new(key)),
            Value::null(),
            Value::null(),
            Value::null(),
        ]
        .map(owned);
        let answer = nvs_runtime::call(
            nvs_core_jwt_sign::HELPER,
            ctx,
            &args.each_ref().map(OwnedValue::get),
        );
        let token = answer.map(|token| {
            let token = owned(token);
            String::from_utf8(
                token
                    .get()
                    .as_str_bytes()
                    .expect("sign answers a string")
                    .to_vec(),
            )
            .expect("a compact token is ASCII")
        });
        drop(args);
        token
    }

    /// The member as a program calls it: the clock the context reads is the
    /// `iat` it writes and `lifetime` later is the `exp`, both after the
    /// caller's claims; the header names the shared key's one algorithm; and
    /// `verify` under the same key reads the token back. A claim the member
    /// owns and a lifetime under one whole second are each refused.
    // covers: Core\Jwt::sign
    #[test]
    fn sign_writes_the_clock_and_the_lifetime_after_the_claims_and_verifies_under_its_key() {
        const NOW: i64 = 1_700_000_000;
        let key = [7_u8; 32];
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);

        let token = signed(
            &mut ctx,
            &[("sub", "ada"), ("role", "admin")],
            15 * 60 * 1_000_000_000,
            &key,
        )
        .expect("a text bag, a positive lifetime and a 32-byte key sign");
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3, "{token}");
        let header = URL_SAFE_NO_PAD.decode(parts[0]).expect("url-safe base64");
        assert_eq!(header, br#"{"alg":"HS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.decode(parts[1]).expect("url-safe base64");
        assert_eq!(
            String::from_utf8(payload).expect("the payload is UTF-8"),
            format!(
                r#"{{"sub":"ada","role":"admin","iat":{NOW},"exp":{}}}"#,
                NOW + 15 * 60
            )
        );

        let args = [Value::text(&token), Value::bytes(NvsStr::new(&key))].map(owned);
        let claims = owned(
            nvs_runtime::call(
                nvs_core_jwt_verify::HELPER,
                &mut ctx,
                &args.each_ref().map(OwnedValue::get),
            )
            .expect("the key that signed the token verifies it before `exp`"),
        );
        drop(claims);
        drop(args);

        assert!(
            signed(&mut ctx, &[("exp", "0")], 60 * 1_000_000_000, &key).is_err(),
            "`exp` is the member's own claim"
        );
        assert!(
            signed(&mut ctx, &[("sub", "ada")], 999_999_999, &key).is_err(),
            "a lifetime under one second signs a token already past its `exp`"
        );
    }

    /// One call of `signObject` as compiled code makes it, under `pair` and no
    /// options, answering the token or the refusal. The caller keeps `pair`.
    ///
    /// Rust cannot build a shape or a deriving instance, so `claims` is a
    /// text-keyed array in their place: the encoder writes one as the same JSON
    /// object, and the member reads nothing of `$claims` but the encoder's text.
    fn signed_object(
        ctx: &mut nvs_runtime::Ctx,
        claims: &[(&str, &str)],
        lifetime_nanos: i64,
        pair: Value,
    ) -> Result<String, i32> {
        let mut bag = NvsArray::new();
        for (name, value) in claims {
            bag.set(NvsStr::new(name.as_bytes()), Value::text(value));
        }
        // The callee borrows its args, so this frame owns the two it built.
        let built = [Value::array(bag), crate::time::duration_of(lifetime_nanos)].map(owned);
        let args = [
            built[0].get(),
            built[1].get(),
            pair,
            Value::null(),
            Value::null(),
            Value::null(),
        ];
        let answer = nvs_runtime::call(nvs_core_jwt_sign_object::HELPER, ctx, &args);
        let token = answer.map(|token| {
            let token = owned(token);
            String::from_utf8(
                token
                    .get()
                    .as_str_bytes()
                    .expect("signObject answers a string")
                    .to_vec(),
            )
            .expect("a compact token is ASCII")
        });
        drop(built);
        token
    }

    /// The member as a program calls it: the payload is the encoder's object
    /// with the clock's `iat` and `lifetime` later's `exp` after it, the header
    /// names the pair's one algorithm, and the signature verifies under the
    /// pair's public half. A claims object naming `iat` and an `X25519` pair,
    /// which signs nothing, are each refused.
    // covers: Core\Jwt::signObject
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn sign_object_writes_the_encoders_object_then_the_clock_and_signs_under_the_pairs_algorithm() {
        const NOW: i64 = 1_700_000_000;
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);
        let pair = owned(
            nvs_runtime::call(
                crypto::nvs_core_crypto_generate_key_pair::HELPER,
                &mut ctx,
                &[Value::int(KeyKind::Ed25519.tag())],
            )
            .expect("an Ed25519 pair is generated"),
        );

        let token = signed_object(
            &mut ctx,
            &[("sub", "ada"), ("scope", "read")],
            15 * 60 * 1_000_000_000,
            pair.get(),
        )
        .expect("a claims object, a positive lifetime and an Ed25519 pair sign");
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3, "{token}");
        let header = URL_SAFE_NO_PAD.decode(parts[0]).expect("url-safe base64");
        assert_eq!(header, br#"{"alg":"EdDSA","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.decode(parts[1]).expect("url-safe base64");
        assert_eq!(
            String::from_utf8(payload).expect("the payload is UTF-8"),
            format!(
                r#"{{"sub":"ada","scope":"read","iat":{NOW},"exp":{}}}"#,
                NOW + 15 * 60
            )
        );

        let (private, alg) = pair_at(&[pair.get()], 0, "signObject").expect("the pair reads back");
        assert_eq!(alg, "EdDSA");
        let public = private
            .public()
            .expect("an Ed25519 pair derives its public half");
        let verifying = public
            .verifying()
            .expect("an Ed25519 public half checks a signature");
        let input = &token[..parts[0].len() + 1 + parts[1].len()];
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).expect("url-safe base64");
        assert!(
            crypto::verify_signature(&verifying, input.as_bytes(), &signature).is_some(),
            "the signature verifies under the pair that wrote it"
        );

        assert!(
            signed_object(&mut ctx, &[("iat", "0")], 60 * 1_000_000_000, pair.get()).is_err(),
            "`iat` is the member's own claim"
        );
        let agrees_only = owned(
            nvs_runtime::call(
                crypto::nvs_core_crypto_generate_key_pair::HELPER,
                &mut ctx,
                &[Value::int(KeyKind::X25519.tag())],
            )
            .expect("an X25519 pair is generated"),
        );
        assert!(
            signed_object(
                &mut ctx,
                &[("sub", "ada")],
                60 * 1_000_000_000,
                agrees_only.get()
            )
            .is_err(),
            "an X25519 pair signs nothing"
        );
        drop(pair);
        drop(agrees_only);
    }

    /// `verify` reads a token another program signed with the shared key. It is refused before its
    /// `nbf`, with a minute for two clocks that differ. Its header may name neither another
    /// algorithm nor a member that changes how the token is read, and it needs an `exp`.
    // covers: Core\Jwt::verify
    #[test]
    fn verify_refuses_a_signed_token_before_its_start_or_with_a_header_it_does_not_read() {
        const NOW: i64 = 1_700_000_000;
        let key = [7_u8; 32];
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);
        let mut accepted = |header: &str, claims: &str| {
            let input = format!(
                "{}.{}",
                URL_SAFE_NO_PAD.encode(header),
                URL_SAFE_NO_PAD.encode(claims)
            );
            let tag = crate::hash::hmac_sha256(&key, input.as_bytes());
            let token = format!("{input}.{}", URL_SAFE_NO_PAD.encode(tag));
            verified(&mut ctx, &token, &key, &[]).is_ok()
        };
        let plain = r#"{"alg":"HS256"}"#;
        let claims = |more: &str| format!(r#"{{"sub":"ada","exp":{}{more}}}"#, NOW + 600);

        assert!(accepted(plain, &claims("")));
        assert!(accepted(plain, &claims(&format!(r#","nbf":{}"#, NOW + 60))));
        assert!(accepted(
            r#"{"alg":"HS256","kid":"a","typ":"JWT"}"#,
            &claims("")
        ));

        for nbf in [
            (NOW + 61).to_string(),
            r#""soon""#.to_owned(),
            "1.5".to_owned(),
        ] {
            assert!(
                !accepted(plain, &claims(&format!(r#","nbf":{nbf}"#))),
                "an `nbf` of {nbf} was accepted"
            );
        }
        for header in [
            r#"{"alg":"none"}"#,
            r#"{"alg":"HS512"}"#,
            r#"{"alg":"RS256"}"#,
            r#"{"alg":"hs256"}"#,
            r#"{"typ":"JWT"}"#,
            r#"{"alg":"HS256","crit":["exp"]}"#,
            r#"{"alg":"HS256","b64":false}"#,
            r#"{"alg":"HS256","jku":"https://example.com/keys"}"#,
        ] {
            assert!(!accepted(header, &claims("")), "{header} was accepted");
        }
        assert!(!accepted(plain, r#"{"sub":"ada"}"#), "no `exp`");
        assert!(!accepted(plain, r#"{"exp":"1800000000"}"#), "a text `exp`");
    }

    /// One call of `verify` as compiled code makes it, answering how many
    /// claims came back and the text of each one `names` asks for, or the
    /// sentence it threw.
    fn verified(
        ctx: &mut nvs_runtime::Ctx,
        token: &str,
        key: &[u8],
        names: &[&str],
    ) -> Result<(usize, Vec<Option<String>>), String> {
        // The callee borrows its args, so this frame owns them.
        let args = [Value::text(token), Value::bytes(NvsStr::new(key))].map(owned);
        let answer = nvs_runtime::call(
            nvs_core_jwt_verify::HELPER,
            ctx,
            &args.each_ref().map(OwnedValue::get),
        );
        let read = match answer {
            Ok(claims) => {
                let claims = owned(claims);
                let read = {
                    let held = crate::arr::borrowed(
                        claims.get().array_ptr().expect("verify answers an array"),
                    );
                    let texts = names
                        .iter()
                        .map(|name| {
                            held.get(name.as_bytes())
                                .and_then(|value| value.as_text().map(str::to_owned))
                        })
                        .collect();
                    (held.count(), texts)
                };
                drop(claims);
                Ok(read)
            }
            Err(_) => Err(ctx
                .take_pending()
                .map(|said| said.into_owned())
                .unwrap_or_default()),
        };
        drop(args);
        read
    }

    /// The member as a program calls it: a token its key signed comes back as
    /// every claim in text, `iat` and `exp` included. A wrong key, an altered
    /// payload and a header naming `none` all throw one sentence, so a forger
    /// learns nothing about which part failed. Expiry has its own sentence,
    /// and a key under 32 bytes is refused before the token is read.
    // covers: Core\Jwt::verify
    #[test]
    fn verify_answers_every_claim_for_its_key_and_one_sentence_for_every_forgery() {
        const NOW: i64 = 1_700_000_000;
        let key = [7_u8; 32];
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);
        let token = signed(&mut ctx, &[("sub", "ada")], 15 * 60 * 1_000_000_000, &key)
            .expect("a text bag, a positive lifetime and a 32-byte key sign");

        let (count, texts) = verified(&mut ctx, &token, &key, &["sub", "iat", "exp"])
            .expect("the key that signed the token verifies it before `exp`");
        assert_eq!(count, 3, "the caller's claim and the two the member wrote");
        assert_eq!(
            texts,
            [
                Some("ada".to_owned()),
                Some(NOW.to_string()),
                Some((NOW + 15 * 60).to_string())
            ]
        );

        let wrong_key = verified(&mut ctx, &token, &[8_u8; 32], &[])
            .expect_err("another key's token is refused");
        assert!(wrong_key.contains("Core\\Jwt::verify"), "{wrong_key}");
        let parts: Vec<&str> = token.split('.').collect();
        let altered_payload = URL_SAFE_NO_PAD.encode(format!(
            r#"{{"sub":"root","iat":{NOW},"exp":{}}}"#,
            NOW + 15 * 60
        ));
        let altered = format!("{}.{altered_payload}.{}", parts[0], parts[2]);
        let unsigned = format!(
            "{}.{}.",
            URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#),
            parts[1]
        );
        for forged in [&altered, &unsigned, &format!("{token}.")] {
            assert_eq!(
                verified(&mut ctx, forged, &key, &[]).expect_err("a forgery is refused"),
                wrong_key,
                "every forgery is the one sentence: {forged}"
            );
        }

        ctx.set_fixed_clock(i128::from(NOW + 15 * 60) * 1_000_000_000);
        let expired = verified(&mut ctx, &token, &key, &[])
            .expect_err("a token is refused from the second its `exp` names");
        assert!(expired.contains("expired"), "{expired}");
        assert_ne!(expired, wrong_key, "expiry has a sentence of its own");

        assert!(
            verified(&mut ctx, &token, &[7_u8; 31], &[]).is_err(),
            "a key under 32 bytes was never a signing key"
        );
    }

    /// The header's reader recurses, and the sender of the token chooses the
    /// depth before any signature is checked. The deepest header `serde_json`
    /// reads runs here on the stack that a member may start with, for both
    /// members. One level more is the ordinary refusal.
    #[test]
    fn the_deepest_header_is_read_on_a_small_stack() {
        const NOW: i64 = 1_700_000_000;
        const KEY: [u8; 32] = [7; 32];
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
            let header = format!(r#"{{"alg":"{ALG}","x":{deep}}}"#);
            assert!(header.len() <= MAX_HEADER, "the cap is not what refuses");
            let payload = format!(r#"{{"sub":"ada","exp":{}}}"#, NOW + 60);
            token_of(&header, &payload, &KEY, true)
        };
        let (deepest, past) = (token(126), token(127));

        crate::tests::on_the_reserve(move || {
            let mut ctx = nvs_runtime::Ctx::buffered();
            ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);
            assert_eq!(
                verified(&mut ctx, &deepest, &KEY, &["sub"]),
                Ok((2, vec![Some("ada".to_owned())])),
                "the limit itself is read"
            );
            let refused = verified(&mut ctx, &past, &KEY, &[])
                .expect_err("one level more is refused, although its signature is right");
            let forged = verified(&mut ctx, &deepest, &[8; 32], &[]).expect_err("a wrong key");
            assert_eq!(refused, forged, "it is the sentence of every forgery");

            // `verifyIssued` asks for the key only after it has read the header.
            for (token, reads) in [(&deepest, true), (&past, false)] {
                let asked_for_a_key = std::cell::Cell::new(false);
                let answer = issued_claims(
                    &Issued {
                        token,
                        issuer: "https://issuer.example",
                        audience: "app",
                        leeway: 0,
                        typ: None,
                        nonce: None,
                        max_age: None,
                        now: NOW,
                    },
                    |_| {
                        asked_for_a_key.set(true);
                        Err(not_issued())
                    },
                );
                assert!(answer.is_err(), "no key was given");
                assert_eq!(asked_for_a_key.get(), reads);
            }
        });
    }

    /// The one-field shape `{ sub: string }` at the ABI a compiled call site
    /// hands `verifyIssued<T>()`: a descriptor and the wire contract. The table
    /// is built once per thread and freed when the thread ends, because a
    /// descriptor's address is its identity and it must outlive every instance
    /// made from it. [`issued`] releases each instance before it returns.
    fn subject_shape() -> (
        *const nvs_runtime::ClassDesc,
        *const nvs_runtime::ShapeCodec,
    ) {
        thread_local! {
            static SHAPE: SubjectShape = built_subject_shape();
        }
        SHAPE.with(|(_, class, codec)| (*class, *codec))
    }

    /// The table behind [`subject_shape`], with its descriptor and codec.
    type SubjectShape = (
        Box<nvs_runtime::ClassTable>,
        *const nvs_runtime::ClassDesc,
        *const nvs_runtime::ShapeCodec,
    );

    /// Builds the table behind [`subject_shape`].
    fn built_subject_shape() -> SubjectShape {
        use nvs_runtime::{ClassTable, CodecField, CodecTy};

        let mut table = ClassTable::new();
        // `$` cannot start a Novis identifier, so no declared class collides.
        let id = table.define("$shape{sub}".to_owned(), &["sub"], &[]);
        let codec = vec![CodecField {
            key: "sub".to_owned(),
            slot: 0,
            param: Some(0),
            ty: CodecTy::Str,
            element: None,
            class: None,
            cases: None,
            allowed: None,
            shape: None,
            nullable: false,
            required: true,
            default: None,
        }];
        let shape = table.define_shape_codec(codec, vec![std::ptr::null()], vec![std::ptr::null()]);
        let table = Box::new(table);
        let class = table.desc(id);
        (table, class, shape)
    }

    /// One call of `verifyIssued<{ sub: string }>` as compiled code makes it,
    /// with no options, answering the decoded `sub` or the sentence it threw.
    /// `list` is the `array<…>` flag a call site writes beside the type. The
    /// caller keeps `keys`.
    fn issued(
        ctx: &mut nvs_runtime::Ctx,
        token: &str,
        keys: Value,
        issuer: &str,
        audience: &str,
        list: bool,
    ) -> Result<String, String> {
        let (class, codec) = subject_shape();
        // The callee borrows its args, so this frame owns the three it built.
        let built = [
            Value::text(token),
            Value::text(issuer),
            Value::text(audience),
        ]
        .map(owned);
        #[expect(
            unsafe_code,
            reason = "`subject_shape`'s table lives as long as the test thread"
        )]
        let (class, shape) = unsafe { (Value::class_desc(class), Value::shape_codec(codec)) };
        let args = [
            class,
            Value::bool(list),
            shape,
            built[0].get(),
            keys,
            built[1].get(),
            built[2].get(),
            Value::null(),
            Value::null(),
            Value::null(),
            Value::null(),
        ];
        let answer = nvs_runtime::call(nvs_core_jwt_verify_issued::HELPER, ctx, &args);
        let read = match answer {
            Ok(instance) => {
                let instance = owned(instance);
                let sub = {
                    #[expect(
                        unsafe_code,
                        reason = "the value is an instance this frame holds a reference to, \
                                  so the field borrowed from it cannot outlive the allocation"
                    )]
                    let object = std::mem::ManuallyDrop::new(unsafe {
                        nvs_runtime::NvsObj::from_raw(
                            instance
                                .get()
                                .obj_ptr()
                                .expect("a decoded shape is an object"),
                        )
                    });
                    object
                        .field(0)
                        .as_text()
                        .expect("`sub` is declared `string`")
                        .to_owned()
                };
                drop(instance);
                Ok(sub)
            }
            Err(_) => Err(ctx
                .take_pending()
                .map(|said| said.into_owned())
                .unwrap_or_default()),
        };
        drop(built);
        read
    }

    /// The member as a program calls it: a token an Ed25519 pair signed is
    /// verified under the pair's public half and decoded into the written
    /// shape. Another key and an altered payload throw one sentence; past the
    /// signature, a wrong `iss`, a wrong `aud` and a clock past `exp` each say
    /// what is wrong; and an `array<…>` type is refused before the token is read.
    // covers: Core\Jwt::verifyIssued
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn verify_issued_decodes_the_issuers_claims_and_refuses_every_forgery_with_one_sentence() {
        const NOW: i64 = 1_700_000_000;
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);
        let pair_of = |ctx: &mut nvs_runtime::Ctx| {
            nvs_runtime::call(
                crypto::nvs_core_crypto_generate_key_pair::HELPER,
                ctx,
                &[Value::int(KeyKind::Ed25519.tag())],
            )
            .expect("an Ed25519 pair is generated")
        };
        let pair = pair_of(&mut ctx);
        let public = nvs_runtime::call(
            crypto::nvs_core_crypto_key_pair_public_key::HELPER,
            &mut ctx,
            &[pair],
        )
        .expect("a pair answers its public half");
        let token = signed_object(
            &mut ctx,
            &[
                ("iss", "https://issuer.example"),
                ("aud", "app"),
                ("sub", "ada"),
            ],
            15 * 60 * 1_000_000_000,
            pair,
        )
        .expect("a claims object, a positive lifetime and an Ed25519 pair sign");

        let issuer = "https://issuer.example";
        assert_eq!(
            issued(&mut ctx, &token, public, issuer, "app", false),
            Ok("ada".to_owned()),
            "the issuer's public half verifies the token and `sub` decodes"
        );

        let other = pair_of(&mut ctx);
        let stranger = nvs_runtime::call(
            crypto::nvs_core_crypto_key_pair_public_key::HELPER,
            &mut ctx,
            &[other],
        )
        .expect("a pair answers its public half");
        let forged = issued(&mut ctx, &token, stranger, issuer, "app", false)
            .expect_err("another issuer's key verifies nothing");
        assert!(forged.contains("Core\\Jwt::verifyIssued"), "{forged}");
        let parts: Vec<&str> = token.split('.').collect();
        let altered_payload = URL_SAFE_NO_PAD.encode(format!(
            r#"{{"iss":"{issuer}","aud":"app","sub":"root","iat":{NOW},"exp":{}}}"#,
            NOW + 15 * 60
        ));
        let altered = format!("{}.{altered_payload}.{}", parts[0], parts[2]);
        assert_eq!(
            issued(&mut ctx, &altered, public, issuer, "app", false),
            Err(forged.clone()),
            "an altered payload is the same one sentence as a wrong key"
        );

        let wrong_iss = issued(
            &mut ctx,
            &token,
            public,
            "https://other.example",
            "app",
            false,
        )
        .expect_err("a token from another issuer is refused");
        assert!(wrong_iss.contains("`iss`"), "{wrong_iss}");
        let wrong_aud = issued(&mut ctx, &token, public, issuer, "admin", false)
            .expect_err("a token for another audience is refused");
        assert!(wrong_aud.contains("`aud`"), "{wrong_aud}");

        let listed = issued(&mut ctx, &token, public, issuer, "app", true)
            .expect_err("a token has no list of payloads");
        assert!(listed.contains("one payload object"), "{listed}");

        ctx.set_fixed_clock(i128::from(NOW + 15 * 60 + DEFAULT_LEEWAY) * 1_000_000_000);
        let expired = issued(&mut ctx, &token, public, issuer, "app", false)
            .expect_err("a token is refused once `exp` and the leeway have passed");
        assert!(expired.contains("expired"), "{expired}");
        assert_ne!(expired, forged, "expiry has a sentence of its own");

        // This frame holds all four keys' only references.
        for key in [pair, public, other, stranger] {
            drop(owned(key));
        }
    }

    /// One call of `Core\Jwt\KeySet::read` as compiled code makes it, with no
    /// options, answering the set or the sentence it threw.
    fn key_set(ctx: &mut nvs_runtime::Ctx, jwks: &str) -> Result<Value, String> {
        // The callee borrows its args, so this frame owns the document.
        let document = owned(Value::text(jwks));
        let answer = nvs_runtime::call(
            nvs_core_jwt_key_set_read::HELPER,
            ctx,
            &[document.get(), Value::null()],
        );
        drop(document);
        answer.map_err(|_| {
            ctx.take_pending()
                .map(|said| said.into_owned())
                .unwrap_or_default()
        })
    }

    /// The member as a program calls it: a document holding the issuer's
    /// public key reads into a set that verifies the issuer's token, and a key
    /// marked for encryption is skipped. A document that is not JSON, one with
    /// no `keys` array, one naming two keys alike and one of 17 keys are each
    /// refused whole, with a sentence saying which.
    // covers: Core\Jwt\KeySet::read
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn key_set_read_admits_the_issuers_key_skips_an_encryption_key_and_refuses_a_wrong_document() {
        const NOW: i64 = 1_700_000_000;
        let mut ctx = nvs_runtime::Ctx::buffered();
        ctx.set_fixed_clock(i128::from(NOW) * 1_000_000_000);
        let pair = nvs_runtime::call(
            crypto::nvs_core_crypto_generate_key_pair::HELPER,
            &mut ctx,
            &[Value::int(KeyKind::Ed25519.tag())],
        )
        .expect("an Ed25519 pair is generated");
        let jwk = String::from_utf8(
            pair_at(&[pair], 0, "read")
                .expect("the pair reads back")
                .0
                .public()
                .expect("an Ed25519 pair derives its public half")
                .write(KeyFormat::Jwk)
                .expect("a public key writes as a JWK"),
        )
        .expect("a JWK is UTF-8");
        let issuer = "https://issuer.example";
        let token = signed_object(
            &mut ctx,
            &[("iss", issuer), ("aud", "app"), ("sub", "ada")],
            15 * 60 * 1_000_000_000,
            pair,
        )
        .expect("a claims object, a positive lifetime and an Ed25519 pair sign");

        // A copy of the key marked for encryption is skipped, so the one key left
        // answers a token naming no `kid`; two admitted keys would answer none.
        let for_encryption = jwk.replacen('{', r#"{"use":"enc","#, 1);
        let set = key_set(&mut ctx, &format!(r#"{{"keys":[{for_encryption},{jwk}]}}"#))
            .expect("a document of one served key and one skipped key reads");
        assert_eq!(
            issued(&mut ctx, &token, set, issuer, "app", false),
            Ok("ada".to_owned()),
            "the set's one key verifies the issuer's token"
        );

        let named = jwk.replacen('{', r#"{"kid":"a","#, 1);
        let seventeen = vec![jwk.as_str(); 17].join(",");
        for (document, said) in [
            (r#"{"keys":["#.to_owned(), "it is not JSON"),
            ("{}".to_owned(), "no `keys` array"),
            (format!(r#"{{"keys":[{named},{named}]}}"#), "named `a`"),
            (format!(r#"{{"keys":[{seventeen}]}}"#), "16"),
        ] {
            let refused = key_set(&mut ctx, &document).expect_err("a wrong document is refused");
            assert!(
                refused.contains("not a document to read keys from") && refused.contains(said),
                "{said}: {refused}"
            );
        }

        // This frame holds both references.
        drop(owned(set));
        drop(owned(pair));
    }
}
