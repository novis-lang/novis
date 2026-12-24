use std::collections::BTreeSet;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nvs_stdlib::fuzz::{
    JWT_AUDIENCE, JWT_ISSUER, JWT_LEEWAY, JWT_MAX_KEY_SET, JWT_MAX_KEYS, JWT_MAX_TOKEN, JWT_NOW,
    JWT_REFUSED_HEADER, JwtKeySet, JwtPair, JwtRsaScheme, jwt_issued, jwt_key_set,
    jwt_shared_token, jwt_verified,
};
use serde_json::{Map, Value};

/// The shared key the reader has.
const KEY: &[u8] = &[7; 32];

/// A shared key the reader does not have.
const OTHER_KEY: &[u8] = &[8; 32];

/// Both pairs that sign a token here.
const PAIRS: [JwtPair; 2] = [JwtPair::P256, JwtPair::Ed25519];

/// What a check reads of one of the [`PAIRS`].
struct PairKeys {
    /// The members of its public JWK, without the braces around them.
    members: String,
    /// The set of its public key alone, under its name.
    named: JwtKeySet,
    /// The same set with no name.
    nameless: JwtKeySet,
    /// Its public key, as a set stores it.
    public: Vec<u8>,
}

/// The keys of [`PAIRS`], in that order, and the set of both under their names.
/// They never change, so a search makes them once and not for each input.
static KEYS: LazyLock<([PairKeys; 2], JwtKeySet)> = LazyLock::new(|| {
    let read = |entries: &str| {
        jwt_key_set(&format!(r#"{{"keys":[{entries}]}}"#), None).expect("the fixed keys are a set")
    };
    let named = |pair, members: &str| format!(r#"{{"kid":"{}",{members}}}"#, kid(pair));
    let pairs = PAIRS.map(|pair| {
        let members = pair.jwk().trim_matches(['{', '}']).to_owned();
        let nameless = read(&format!("{{{members}}}"));
        PairKeys {
            named: read(&named(pair, &members)),
            public: nameless.keys().remove(0).spki,
            nameless,
            members,
        }
    });
    let both = [0, 1].map(|at| named(PAIRS[at], &pairs[at].members));
    let both = read(&both.join(","));
    (pairs, both)
});

/// `pair`'s row of [`KEYS`].
fn keys(pair: JwtPair) -> &'static PairKeys {
    match pair {
        JwtPair::P256 => &KEYS.0[0],
        JwtPair::Ed25519 => &KEYS.0[1],
    }
}

/// A second the real clock is already past, so a token that expires at it is
/// expired on every run.
const PAST: i64 = 1_700_000_000;

/// The members only a private or a shared key has.
const PRIVATE_MEMBERS: [&str; 7] = ["d", "p", "q", "dp", "dq", "qi", "k"];

/// The token readers must not panic on any bytes, and they accept a token only
/// where the key they were given signed exactly it.
///
/// An attacker could use a token accepted without that signature to be any user.
/// The known ways are an `alg` of `none`, a public key used as a shared one, a
/// key or an address the header brings, one key read under another's algorithm,
/// and a second text for one signature. So an accepted token has the `alg` its
/// key has, no header member a verifier may not act on, and no other form: a
/// change of any one character is refused. Its issuer, audience and times are
/// the ones asked for, and the claims returned are the bytes that were signed. A
/// key set has at most sixteen keys, no name twice, no private key, and only
/// keys its document has under the same name and algorithm. It takes no more
/// memory than its text.
///
/// The input is a mode character and then parts separated by NUL:
///
/// - `0`: a token nobody signed here.
/// - `1`: a change, a header and a payload, signed with the shared key.
/// - `2` and `3`: the same parts, signed by the P-256 and by the Ed25519 pair.
/// - `4`: the text of a key set.
/// - `5` and `6`: the parts of `2` and `3`, and the text of the set to read the
///   token with.
///
/// A change is the new character and then the digits of its place, counted from
/// the token's end. A set's text may have `@P256@` and `@ED25519@`, which are
/// replaced by the members of that pair's public key, and one `@LONG@`, which is
/// replaced by as many spaces as the longest set has bytes.
pub fn jwt(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let mut parts = rest.split(|&byte| byte == 0);
    let mut part = || parts.next().unwrap_or_default();
    match mode.wrapping_sub(b'0') % 7 {
        0 => unsigned(part()),
        1 => shared(part(), part(), part()),
        2 => paired(JwtPair::P256, part(), part(), part()),
        3 => paired(JwtPair::Ed25519, part(), part(), part()),
        4 => {
            if let Some(text) = set_text(part()) {
                key_set(&text);
            }
        }
        mode => {
            let pair = PAIRS[usize::from(mode - 5)];
            let (change, header, payload) = (part(), part(), part());
            let set =
                set_text(part()).and_then(|text| jwt_key_set(&text, Some(JwtRsaScheme::Pkcs1)));
            if let Some(set) = set {
                let token = pair.token(header, payload);
                issued(pair, &token, change, header, payload, &set);
            }
        }
    }
}

/// A token that no key signed here, given to both readers.
fn unsigned(token: &[u8]) {
    let Ok(token) = std::str::from_utf8(token) else {
        return;
    };
    // The input may still be a token of the shared key, because that key is
    // written above. It is then exactly the text the key signs.
    if jwt_verified(token, KEY) {
        let parts: Vec<Vec<u8>> = token
            .split('.')
            .map(|part| {
                URL_SAFE_NO_PAD
                    .decode(part)
                    .expect("an accepted part is base64url")
            })
            .collect();
        assert_eq!(parts.len(), 3, "an accepted token has three parts");
        assert_eq!(
            token,
            jwt_shared_token(&parts[0], &parts[1], KEY),
            "a token the shared key did not sign"
        );
    }
    assert_eq!(jwt_issued(token, &KEYS.1), None, "a token no pair signed");
    for pair in PAIRS {
        assert_eq!(
            jwt_issued(token, &keys(pair).nameless),
            None,
            "a token no pair signed"
        );
    }
}

/// A token signed with the shared key.
fn shared(change: &[u8], header: &[u8], payload: &[u8]) {
    let token = jwt_shared_token(header, payload, KEY);
    if jwt_verified(&token, KEY) {
        assert_eq!(
            object(header).get("alg").and_then(Value::as_str),
            Some("HS256"),
            "a token of another algorithm"
        );
        let claims = object(payload);
        let exp = claims.get("exp").and_then(Value::as_i64);
        assert!(
            exp.is_some_and(|exp| exp > PAST),
            "an expired token, or one with no `exp`"
        );
        assert!(
            claims
                .values()
                .all(|claim| claim.is_string() || claim.is_number() || claim.is_boolean()),
            "a claim with no text form"
        );
    }
    assert!(
        !jwt_verified(&token, OTHER_KEY),
        "a token of another shared key"
    );
    for changed in changed(&token, change) {
        assert!(!jwt_verified(&changed, KEY), "a changed token: {changed}");
    }
    // A public key is known to everyone, so a token signed with its bytes as a
    // shared key is a forgery.
    for pair in PAIRS {
        let PairKeys {
            nameless, public, ..
        } = keys(pair);
        for key in [KEY, public.as_slice()] {
            let forged = jwt_shared_token(header, payload, key);
            assert_eq!(
                jwt_issued(&forged, nameless),
                None,
                "a shared key's token under a public key"
            );
        }
    }
}

/// A token signed by `pair`, read with every set of the fixed keys.
fn paired(pair: JwtPair, change: &[u8], header: &[u8], payload: &[u8]) {
    let token = pair.token(header, payload);
    let own = keys(pair);
    for set in [&KEYS.1, &own.named, &own.nameless] {
        issued(pair, &token, change, header, payload, set);
    }

    let [first, second] = PAIRS;
    let other = if pair == first { second } else { first };
    // The other pair's key under this pair's name.
    let entry = format!(r#"{{"kid":"{}",{}}}"#, kid(pair), keys(other).members);
    let renamed = jwt_key_set(&format!(r#"{{"keys":[{entry}]}}"#), None);
    let renamed = renamed.expect("the fixed keys are a set");
    for set in [&renamed, &keys(other).nameless] {
        assert_eq!(
            jwt_issued(&token, set),
            None,
            "a token of a key the set does not have"
        );
    }
}

/// `token`, which `pair` signed over `header` and `payload`, read with `set`.
fn issued(
    pair: JwtPair,
    token: &str,
    change: &[u8],
    header: &[u8],
    payload: &[u8],
    set: &JwtKeySet,
) {
    for changed in changed(token, change) {
        assert_eq!(
            jwt_issued(&changed, set),
            None,
            "a changed token: {changed}"
        );
    }
    let Some(claims) = jwt_issued(token, set) else {
        return;
    };
    assert_eq!(claims.as_bytes(), payload, "claims nobody signed");
    assert!(token.len() <= JWT_MAX_TOKEN, "a token over the limit");

    let header = object(header);
    for name in JWT_REFUSED_HEADER {
        assert!(!header.contains_key(*name), "a header with `{name}`");
    }
    let own = keys(pair);
    let keys = set.keys();
    let found = match header.get("kid").and_then(Value::as_str) {
        Some(kid) => keys.iter().find(|key| key.kid.as_deref() == Some(kid)),
        None => keys.first().filter(|_| keys.len() == 1),
    };
    let found = found.expect("an accepted token names one key of the set");
    assert_eq!(found.spki, own.public, "a key that did not sign this");
    assert_eq!(found.alg, pair.alg(), "a key under another algorithm");
    assert_eq!(
        header.get("alg").and_then(Value::as_str),
        Some(pair.alg()),
        "a token of another algorithm"
    );

    let claims = object(payload);
    let text = |name: &str| claims.get(name).and_then(Value::as_str);
    assert_eq!(text("iss"), Some(JWT_ISSUER), "a token of another issuer");
    let addressed = match claims.get("aud") {
        Some(Value::String(one)) => one == JWT_AUDIENCE,
        Some(Value::Array(many)) => {
            many.iter().any(|one| one.as_str() == Some(JWT_AUDIENCE))
                && (many.len() == 1 || text("azp") == Some(JWT_AUDIENCE))
        }
        _ => false,
    };
    assert!(addressed, "a token for another audience");
    let exp = claims.get("exp").and_then(Value::as_i64);
    assert!(
        exp.is_some_and(|exp| exp.saturating_add(JWT_LEEWAY) > JWT_NOW),
        "an expired token, or one with no `exp`"
    );
    // A time may have a fraction, so the bound is the start of the next second.
    let latest = (JWT_NOW + JWT_LEEWAY + 1) as f64;
    if let Some(nbf) = claims.get("nbf") {
        assert!(
            nbf.as_f64().is_some_and(|nbf| nbf < latest),
            "a token that is not valid yet: `nbf` is {nbf}"
        );
    }
}

/// The text of a key set, read under each RSA scheme.
fn key_set(text: &str) {
    let schemes = [None, Some(JwtRsaScheme::Pkcs1), Some(JwtRsaScheme::Pss)];
    let read = schemes.map(|scheme| jwt_key_set(text, scheme));
    for (scheme, set) in schemes.into_iter().zip(&read) {
        if let Some(set) = set {
            admitted(text, scheme, set);
        }
    }
    let [plain, pkcs1, pss] = &read;
    if plain.is_some() {
        assert_eq!(plain, pkcs1, "a scheme changed a set that needs none");
        assert_eq!(plain, pss, "a scheme changed a set that needs none");
    }
}

/// What holds of a `set` read from `text` under `scheme`.
fn admitted(text: &str, scheme: Option<JwtRsaScheme>, set: &JwtKeySet) {
    assert!(text.len() <= JWT_MAX_KEY_SET, "a key set over the limit");
    let keys = set.keys();
    assert!(keys.len() <= JWT_MAX_KEYS, "a set of {} keys", keys.len());
    // Each key is stored with an octet for its kind and two lengths of four.
    let stored: usize = keys
        .iter()
        .map(|key| 9 + key.kid.as_ref().map_or(0, String::len) + key.spki.len())
        .sum();
    assert!(
        stored <= text.len(),
        "{stored} bytes stored for a text of {}",
        text.len()
    );

    let document = object(text.as_bytes());
    let entries: Vec<&Map<String, Value>> = document
        .get("keys")
        .and_then(Value::as_array)
        .expect("a set has a `keys` array")
        .iter()
        .map(|entry| entry.as_object().expect("a key is an object"))
        .collect();
    for name in PRIVATE_MEMBERS {
        assert!(
            entries.iter().all(|entry| !entry.contains_key(name)),
            "a set with the private member `{name}`"
        );
    }

    let assumed = scheme.map(|scheme| match scheme {
        JwtRsaScheme::Pkcs1 => "RS256",
        JwtRsaScheme::Pss => "PS256",
    });
    let mut names = BTreeSet::new();
    for key in &keys {
        if let Some(kid) = &key.kid {
            assert!(names.insert(kid), "two keys named `{kid}`");
        }
        assert!(
            ["ES256", "EdDSA", "RS256", "PS256"].contains(&key.alg),
            "a key for `{}`",
            key.alg
        );
        let offered = entries.iter().any(|entry| {
            let text = |name: &str| entry.get(name).and_then(Value::as_str);
            let alg = text("alg").or(match text("kty") {
                Some("EC") => Some("ES256"),
                Some("OKP") => Some("EdDSA"),
                _ => assumed,
            });
            let signs = !entry.contains_key("use") || text("use") == Some("sig");
            signs && text("kid") == key.kid.as_deref() && alg == Some(key.alg)
        });
        assert!(offered, "a key the document does not have: {key:?}");
    }
}

/// `token` with one character changed, twice: as `change` says, and with a last
/// character that stands for the same signature in a decoder that ignores the
/// unused bits. A change that gives the token itself is left out.
fn changed(token: &str, change: &[u8]) -> Vec<String> {
    let last = token.len() - 1;
    let (with, place) = change
        .split_first()
        .map_or((b'A', b"".as_slice()), |(&with, place)| (with, place));
    let place = place.iter().fold(0_usize, |place, &byte| {
        place.wrapping_mul(10).wrapping_add(usize::from(byte % 16))
    });
    let put = |at: usize, with: u8| {
        let mut bytes = token.as_bytes().to_vec();
        bytes[at] = with;
        String::from_utf8(bytes).expect("a token is ASCII")
    };
    // A signature of 32 or 64 bytes leaves its last character unused low bits,
    // which are zero. The next character of ASCII sets the lowest of them.
    let unused = token.as_bytes()[last] + 1;
    [
        put(last - place % token.len(), with & 0x7f),
        put(last, unused),
    ]
    .into_iter()
    .filter(|changed| changed != token)
    .collect()
}

/// The text of a key set from an input's `part`, with its marks replaced, or
/// `None` where it is not text.
fn set_text(part: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(part).ok()?;
    let text = text
        .replace("@P256@", &keys(JwtPair::P256).members)
        .replace("@ED25519@", &keys(JwtPair::Ed25519).members);
    Some(if text.contains("@LONG@") {
        text.replacen("@LONG@", &" ".repeat(JWT_MAX_KEY_SET), 1)
    } else {
        text
    })
}

/// The name `pair`'s key has in a set.
fn kid(pair: JwtPair) -> &'static str {
    match pair {
        JwtPair::P256 => "p256",
        JwtPair::Ed25519 => "ed25519",
    }
}

/// The JSON object an accepted input is.
fn object(json: &[u8]) -> Map<String, Value> {
    serde_json::from_slice(json).expect("what was accepted is a JSON object")
}
