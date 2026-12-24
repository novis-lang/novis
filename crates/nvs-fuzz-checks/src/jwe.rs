use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nvs_stdlib::fuzz::{
    JWE_HEADER_MEMBERS, JWE_MAX_HEADER, JweKey, jwe_opened, jwe_password_opens, jwe_shared_token,
    jwe_token,
};
use serde_json::Value;

/// Every key a token is opened with here, but the password.
const RING: [JweKey; 3] = [JweKey::Shared, JweKey::P256, JweKey::X25519];

/// A wrapped content key of the right length: 40 zero bytes.
const WRAPPED: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// An IV of the right length: 12 zero bytes.
const IV: &str = "AAAAAAAAAAAAAAAA";

/// A tag of the right length: 16 zero bytes. No key here gives it.
const TAG: &str = "AAAAAAAAAAAAAAAAAAAAAA";

/// The iteration counts a token may name.
const ITERATIONS: std::ops::RangeInclusive<u64> = 100_000..=2_000_000;

/// The reader of an encrypted token must not panic on any text, and it opens
/// only a token that one of its keys sealed.
///
/// An attacker could use a token that opens after a change, which would put
/// their own values into a session. They could use a header the reader does not
/// know, such as `zip`, `crit` or `jwk`, which would make it act on what the
/// token brought. An `epk` that gives the same secret for every key would let
/// anyone seal a token, and an iteration count without a limit would let one
/// token use minutes of CPU time.
///
/// So a sealed token gives its exact payload with its own key, wherever that
/// key is in the ring, and nothing with the other keys. The same token with one
/// character replaced, added or removed, or with its end cut off, does not open.
/// A token with a right tag opens only where its header is a short JSON object
/// of known members with `dir` and `A256GCM`. A payload is never longer than
/// the bytes its token's text can carry.
///
/// The input is a mode byte, and `0` to `6` are the digits that pick a mode:
///
/// - `0`, `1`, `2`: a token sealed for the shared, the P-256 or the X25519 key.
///   Then comes a character and a decimal position, NUL, and the payload. The
///   character is what is written at that position. An empty first part changes
///   nothing.
/// - `3`: the text of a header, NUL, and the payload. The shared key seals both.
/// - `4`: a whole token.
/// - `5`: the text of a header for the password key, and then up to four parts,
///   each after a NUL, that replace the other segments.
/// - `6`: the JSON of an `epk`, which goes into an `ECDH-ES` header.
///
/// Nobody seals a token in modes `4` to `6`, so none may open. A whole token
/// that a key here did seal would open and fail the check, so no saved input is
/// one or is one edit away from one.
pub fn jwe(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    match mode % 8 {
        0 => sealed(JweKey::Shared, rest),
        1 => sealed(JweKey::P256, rest),
        2 => sealed(JweKey::X25519, rest),
        3 => chosen_header(rest),
        4 => {
            if let Ok(token) = std::str::from_utf8(rest) {
                stays_closed(token);
            }
        }
        5 => password_header(rest),
        _ => chosen_epk(rest),
    }
}

/// The bytes before the first NUL and the bytes after it.
fn split(data: &[u8]) -> (&[u8], &[u8]) {
    match data.iter().position(|&byte| byte == 0) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[]),
    }
}

/// The payload `ring` opens `token` to, which is never longer than the bytes
/// the token's text can carry.
fn opened(ring: &[JweKey], token: &str) -> Option<Vec<u8>> {
    let plain = jwe_opened(ring, token)?;
    assert!(
        plain.len() <= token.len() / 4 * 3,
        "a payload longer than its token"
    );
    Some(plain)
}

/// No key opens `token`.
fn stays_closed(token: &str) {
    assert_eq!(opened(&RING, token), None, "a token nobody sealed opened");
    assert_ne!(
        jwe_password_opens(token),
        Some(true),
        "a token nobody sealed opened with the password"
    );
}

/// Modes `0` to `2`: a token `key` sealed, and the same token after a change.
fn sealed(key: JweKey, data: &[u8]) {
    let (change, payload) = split(data);
    let token = jwe_token(key, payload);
    let others: Vec<JweKey> = RING.into_iter().filter(|other| *other != key).collect();

    assert_eq!(opened(&[key], &token).as_deref(), Some(payload));
    for at in 0..=others.len() {
        let mut ring = others.clone();
        ring.insert(at, key);
        assert_eq!(
            opened(&ring, &token).as_deref(),
            Some(payload),
            "the key at {at} of the ring opens its token"
        );
    }
    assert_eq!(opened(&others, &token), None, "another key opened a token");
    assert_eq!(opened(&[], &token), None, "a token opened with no key");
    assert_eq!(jwe_password_opens(&token), Some(false));

    let Some((&with, at)) = change.split_first() else {
        return;
    };
    let Some(at) = std::str::from_utf8(at)
        .ok()
        .and_then(|at| at.parse::<usize>().ok())
    else {
        return;
    };
    let with = char::from(with & 0x7f);
    let (head, tail) = token.split_at(at % token.len());
    let after = &tail[1..];
    let changes = [
        format!("{head}{with}{after}"),
        format!("{head}{with}{tail}"),
        format!("{head}{after}"),
        format!("{token}{with}"),
        head.to_owned(),
    ];
    for changed in changes {
        if changed != token {
            assert_eq!(opened(&RING, &changed), None, "a changed token opened");
        }
    }
}

/// Mode `3`: a header the input chose, under a right tag.
fn chosen_header(data: &[u8]) {
    let (header, payload) = split(data);
    let Ok(header) = std::str::from_utf8(header) else {
        return;
    };
    let token = jwe_shared_token(header, payload);
    assert_eq!(
        opened(&[JweKey::P256, JweKey::X25519], &token),
        None,
        "an agreement key opened a token of the shared key"
    );
    assert_ne!(
        jwe_password_opens(&token),
        Some(true),
        "the password opened a token of the shared key"
    );
    let Some(plain) = opened(&RING, &token) else {
        return;
    };
    assert_eq!(plain, payload);
    let encoded = token.split('.').next().map_or(0, str::len);
    assert!(encoded <= JWE_MAX_HEADER, "a header over the limit");
    let Ok(Value::Object(members)) = serde_json::from_str(header) else {
        panic!("a header that is not a JSON object");
    };
    for name in members.keys() {
        assert!(
            JWE_HEADER_MEMBERS.contains(&name.as_str()),
            "a header with the member {name:?}"
        );
    }
    let text = |name: &str| members.get(name).and_then(Value::as_str);
    assert_eq!(
        (text("alg"), text("enc")),
        (Some("dir"), Some("A256GCM")),
        "a token of another algorithm"
    );
}

/// Mode `5`: a header the input chose, for the password key.
fn password_header(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let mut parts = text.split('\0');
    let header = parts.next().unwrap_or_default();
    let mut token = URL_SAFE_NO_PAD.encode(header);
    for fixed in [WRAPPED, IV, "", TAG] {
        token.push('.');
        token.push_str(parts.next().unwrap_or(fixed));
    }
    stays_closed(&token);
    if jwe_password_opens(&token).is_none() {
        // The derivation was left out, which only a count in the range allows.
        let header: Option<Value> = serde_json::from_str(header).ok();
        let count = header.and_then(|header| header.get("p2c")?.as_u64());
        assert!(
            count.is_some_and(|count| ITERATIONS.contains(&count)),
            "a token may cost {count:?} iterations"
        );
    }
}

/// Mode `6`: an `epk` the input chose, for the agreement keys.
fn chosen_epk(data: &[u8]) {
    let Ok(epk) = std::str::from_utf8(data) else {
        return;
    };
    let header = format!(r#"{{"alg":"ECDH-ES","enc":"A256GCM","epk":{epk}}}"#);
    let header = URL_SAFE_NO_PAD.encode(header);
    stays_closed(&format!("{header}..{IV}..{TAG}"));
}
