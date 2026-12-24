use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nvs_stdlib::fuzz::{
    PASSKEY_CHALLENGE, PASSKEY_ID, PASSKEY_MAX_ID, PASSKEY_ORIGIN, PUSH_MAX_SUBSCRIPTION,
    PasskeyAlgorithm, passkey_attestation, passkey_attestation_object, passkey_attested,
    passkey_auth_data, passkey_client_data, passkey_key_point, passkey_registration,
    passkey_registration_reply, passkey_sign_in, passkey_sign_in_reply, passkey_signed_bytes,
    push_message, push_subscription,
};

/// The authenticator data's flag for a user who was present.
const USER_PRESENT: u8 = 0x01;

/// The authenticator data's flag for a user the device verified.
const USER_VERIFIED: u8 = 0x04;

/// The authenticator data's flag for a new passkey after the counter.
const ATTESTED: u8 = 0x40;

/// The authenticator data's flag for extensions at its end.
const EXTENSIONS: u8 = 0x80;

/// Where the authenticator data has its flags: after the 32-byte hash.
const FLAGS_AT: usize = 32;

/// Where a new passkey's id length is: after the hash, the flags, the counter
/// and the 16-byte model number.
const ID_LENGTH_AT: usize = 32 + 1 + 4 + 16;

/// Where a new passkey's id starts: after its two-byte length.
const ID_AT: usize = ID_LENGTH_AT + 2;

/// The longest push message a push service must take, in bytes.
const PUSH_MAX_MESSAGE: usize = 4096;

/// What a push message adds to its payload: the salt, the record size, the key
/// length, the sender's key, the delimiter and the tag.
const PUSH_OVERHEAD: usize = 16 + 4 + 1 + 65 + 1 + 16;

/// The bit of a built reply's choices that takes the Ed25519 key.
const CHOOSE_ED25519: u8 = 1;

/// The bit of a built reply's choices that breaks the relying party's hash.
const CHOOSE_OTHER_SITE: u8 = 2;

/// The readers of a passkey's replies and of a push subscription must not panic
/// on any bytes, and they accept only what the browser and the device vouch for.
///
/// An attacker could use a sign-in that is accepted without the key's signature,
/// or after a change to a signed byte, to sign in as somebody else. A reply made
/// for another site, for another challenge or without the user's check would let
/// a hostile page or a stolen device do the same. A counter that does not grow
/// is the sign of a copied passkey. So a sign-in is accepted only with all of
/// these right, and a registration gives the id and the key of its own bytes. A
/// point that is not on the curve would leak the sender's key, and a push
/// address that is not `https:` or has a line break would send a message to a
/// place nobody checked.
///
/// The first byte picks the mode, by its remainder of 8, so the digits `0` to
/// `7` are the eight modes. The rest is that mode's input:
///
/// - `0`: the text of a registration reply.
/// - `1`: the text of a sign-in reply.
/// - `2`: an attestation object.
/// - `3`: a new passkey's authenticator data.
/// - `4`: a COSE key.
/// - `5`: a registration to build: the flags, the choices, four bytes of the
///   counter, two bytes added to the id's stated length, then the id, the outer
///   id and the extensions, each after two bytes of its length, and last the
///   client data.
/// - `6`: a sign-in to build and sign: the flags, the choices, four bytes of the
///   counter, four of the saved counter, a byte that picks the change, two bytes
///   of its position and one of its value, then the id and the bytes after the
///   counter, each after two bytes of its length, and last the client data.
/// - `7`: the text of a push subscription, a NUL and the payload.
///
/// Numbers are big-endian. An empty outer id is the inner one, an empty sign-in
/// id is the saved one, and empty client data is what a browser writes.
pub fn browser_keys(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    match mode % 8 {
        0 => registration_text(rest),
        1 => sign_in_text(rest),
        2 => attestation_object(rest),
        3 => authenticator_data(rest),
        4 => cose_key(rest),
        5 => built_registration(rest),
        6 => built_sign_in(rest),
        _ => subscription(rest),
    }
}

/// A registration reply as the browser's text.
fn registration_text(data: &[u8]) {
    let Ok(reply) = std::str::from_utf8(data) else {
        return;
    };
    let Some(new) = passkey_registration(reply) else {
        return;
    };
    assert_id_length(&new.id);
    assert!(
        new.id.len() + new.key.len() <= reply.len(),
        "a passkey longer than its reply"
    );
    let read = passkey_key_point(&new.key).map(|(algorithm, _)| algorithm);
    assert_eq!(read, Some(new.algorithm), "a key of another algorithm");
}

/// A sign-in reply as the browser's text. No input has the fixed key's
/// signature, so none is accepted.
fn sign_in_text(data: &[u8]) {
    let Ok(reply) = std::str::from_utf8(data) else {
        return;
    };
    for algorithm in [PasskeyAlgorithm::Es256, PasskeyAlgorithm::Ed25519] {
        assert_eq!(
            passkey_sign_in(reply, algorithm, 0),
            None,
            "a sign-in nobody signed"
        );
    }
}

/// An attestation object's bytes.
fn attestation_object(object: &[u8]) {
    if let Some(auth) = passkey_attestation(object) {
        assert!(
            auth.len() < object.len(),
            "authenticator data longer than its object"
        );
    }
}

/// A new passkey's authenticator data. The id and the key are the bytes at the
/// place the format gives them.
fn authenticator_data(data: &[u8]) {
    if let Some((id, key)) = passkey_attested(data) {
        assert_ne!(data[FLAGS_AT] & ATTESTED, 0, "a passkey the flags deny");
        assert_in_place(data, &id, &key);
    }
}

/// A COSE key's bytes.
fn cose_key(cose: &[u8]) {
    let Some((algorithm, point)) = passkey_key_point(cose) else {
        return;
    };
    assert!(point.len() <= cose.len(), "a point longer than its key");
    match algorithm {
        PasskeyAlgorithm::Es256 => {
            assert_eq!(point.len(), 65, "a P-256 point is 65 bytes");
            assert_eq!(point[0], 4, "a P-256 point is uncompressed");
        }
        PasskeyAlgorithm::Ed25519 => assert_eq!(point.len(), 32, "an Ed25519 key is 32 bytes"),
    }
}

/// A registration of the software authenticator's key, with every other part
/// taken from the input.
fn built_registration(data: &[u8]) {
    let Some((head, rest)) = data.split_first_chunk::<8>() else {
        return;
    };
    let [flags, choices, c0, c1, c2, c3, l0, l1] = *head;
    let count = u32::from_be_bytes([c0, c1, c2, c3]);
    let added = u16::from_be_bytes([l0, l1]);
    let Some((id, rest)) = sized(rest) else {
        return;
    };
    let Some((outer, rest)) = sized(rest) else {
        return;
    };
    let Some((extensions, client)) = sized(rest) else {
        return;
    };
    let outer = if outer.is_empty() { id } else { outer };
    let client = client_or_browsers(client, "webauthn.create");
    let algorithm = chosen_algorithm(choices);
    let cose = algorithm.cose();

    let length = u16::try_from(id.len()).expect("two bytes state the id's length");
    let mut attested = vec![0; 16];
    attested.extend_from_slice(&length.wrapping_add(added).to_be_bytes());
    attested.extend_from_slice(id);
    attested.extend_from_slice(&cose);
    attested.extend_from_slice(extensions);
    let auth = chosen_auth_data(choices, flags, count, &attested);
    let reply = passkey_registration_reply(outer, &client, &passkey_attestation_object(&auth));

    let Some(new) = passkey_registration(&reply) else {
        return;
    };
    assert_vouched(choices, flags, &client, "webauthn.create");
    assert_ne!(flags & ATTESTED, 0, "a passkey the flags deny");
    assert_eq!(new.id, outer, "the reply names another passkey");
    assert_eq!(new.sign_count, count, "another counter");
    assert_in_place(&auth, &new.id, &new.key);
    if added == 0 {
        assert_eq!(new.id, id, "another id than the device's");
        assert_eq!(new.key, cose, "another key than the device's");
        assert_eq!(new.algorithm, algorithm, "another algorithm");
        assert_eq!(
            flags & EXTENSIONS != 0,
            !extensions.is_empty(),
            "extensions the flags do not state"
        );
    }
}

/// A sign-in the software authenticator signs, with every other part taken from
/// the input, and the same reply after one change to a signed part.
fn built_sign_in(data: &[u8]) {
    let Some((head, rest)) = data.split_first_chunk::<14>() else {
        return;
    };
    let [
        flags,
        choices,
        c0,
        c1,
        c2,
        c3,
        s0,
        s1,
        s2,
        s3,
        change,
        p0,
        p1,
        value,
    ] = *head;
    let count = u32::from_be_bytes([c0, c1, c2, c3]);
    let saved = u32::from_be_bytes([s0, s1, s2, s3]);
    let Some((id, rest)) = sized(rest) else {
        return;
    };
    let Some((after, client)) = sized(rest) else {
        return;
    };
    let id = if id.is_empty() { PASSKEY_ID } else { id };
    let client = client_or_browsers(client, "webauthn.get");
    let algorithm = chosen_algorithm(choices);
    let auth = chosen_auth_data(choices, flags, count, after);
    let signature = algorithm.sign(&passkey_signed_bytes(&client, &auth));

    let reply = passkey_sign_in_reply(id, &client, &auth, &signature);
    if let Some(sent) = passkey_sign_in(&reply, algorithm, saved) {
        assert_vouched(choices, flags, &client, "webauthn.get");
        assert_eq!(id, PASSKEY_ID, "a sign-in with another passkey");
        assert_eq!(sent, count, "another counter than the signed one");
        assert!(
            sent > saved || (sent == 0 && saved == 0),
            "a counter that did not grow"
        );
    }
    let other = match algorithm {
        PasskeyAlgorithm::Es256 => PasskeyAlgorithm::Ed25519,
        PasskeyAlgorithm::Ed25519 => PasskeyAlgorithm::Es256,
    };
    assert_eq!(
        passkey_sign_in(&reply, other, saved),
        None,
        "a signature of another key"
    );

    let mut parts = [auth, client, signature];
    let part = &mut parts[usize::from(change % 3)];
    let at = usize::from(u16::from_be_bytes([p0, p1]));
    let new = changed(part, change / 3, at, value);
    if new == *part {
        return;
    }
    *part = new;
    let [auth, client, signature] = &parts;
    let reply = passkey_sign_in_reply(id, client, auth, signature);
    assert_eq!(
        passkey_sign_in(&reply, algorithm, saved),
        None,
        "a sign-in changed after it was signed"
    );
}

/// A push subscription's text, and one message for it.
fn subscription(data: &[u8]) {
    let end = data.iter().position(|&byte| byte == 0);
    let (text, payload) = match end {
        Some(end) => (&data[..end], &data[end + 1..]),
        None => (data, &data[data.len()..]),
    };
    let Ok(text) = std::str::from_utf8(text) else {
        return;
    };
    let Some(read) = push_subscription(text) else {
        return;
    };
    assert!(
        text.len() <= PUSH_MAX_SUBSCRIPTION,
        "a subscription over the limit"
    );
    assert!(
        read.endpoint.len() <= text.len(),
        "an endpoint longer than its text"
    );
    let scheme = read.endpoint.get(..8);
    assert!(
        scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")),
        "an endpoint that is not `https:`"
    );
    assert!(
        read.endpoint.bytes().all(|byte| byte.is_ascii_graphic()),
        "an endpoint with a space, a control byte or a byte outside ASCII"
    );
    assert_eq!(read.p256dh[0], 4, "a P-256 point is uncompressed");

    let message = push_message(&read, payload).map(|message| message.len());
    let length = payload.len() + PUSH_OVERHEAD;
    assert_eq!(
        message,
        (length <= PUSH_MAX_MESSAGE).then_some(length),
        "a message's length is its payload's and the fixed parts"
    );
}

/// The bytes after a two-byte length, and what follows them. A length past the
/// end takes every byte left.
fn sized(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = data.split_first_chunk::<2>()?;
    let length = usize::from(u16::from_be_bytes(*length));
    Some(rest.split_at(length.min(rest.len())))
}

/// `client`, or what a browser writes for the ceremony `kind` where it is empty.
fn client_or_browsers(client: &[u8], kind: &str) -> Vec<u8> {
    if client.is_empty() {
        passkey_client_data(kind).into_bytes()
    } else {
        client.to_vec()
    }
}

/// The algorithm a built reply's choices name.
fn chosen_algorithm(choices: u8) -> PasskeyAlgorithm {
    if choices & CHOOSE_ED25519 == 0 {
        PasskeyAlgorithm::Es256
    } else {
        PasskeyAlgorithm::Ed25519
    }
}

/// The authenticator data of a built reply, for another site where the choices
/// say so.
fn chosen_auth_data(choices: u8, flags: u8, count: u32, rest: &[u8]) -> Vec<u8> {
    let mut auth = passkey_auth_data(flags, count, rest);
    if choices & CHOOSE_OTHER_SITE != 0 {
        auth[0] ^= 1;
    }
    auth
}

/// `part` after one edit at `at`: a byte combined with `value`, a byte `value`
/// put in, or a byte taken out.
fn changed(part: &[u8], edit: u8, at: usize, value: u8) -> Vec<u8> {
    let mut new = part.to_vec();
    match edit % 3 {
        0 if !part.is_empty() => new[at % part.len()] ^= value,
        1 => new.insert(at % (part.len() + 1), value),
        2 if !part.is_empty() => {
            new.remove(at % part.len());
        }
        _ => {}
    }
    new
}

/// Whether `client` is client data for the ceremony `kind`, this challenge and
/// this origin, and not from a frame of another site. A repeated member counts
/// with its last value, as it does for the reader.
fn is_right_client(client: &[u8], kind: &str) -> bool {
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(client) else {
        return false;
    };
    let text = |field: &str| json.get(field).and_then(serde_json::Value::as_str);
    let challenge =
        text("challenge").and_then(|sent| URL_SAFE_NO_PAD.decode(sent.trim_end_matches('=')).ok());
    let cross = json.get("crossOrigin").and_then(serde_json::Value::as_bool);
    text("type") == Some(kind)
        && challenge.as_deref() == Some(PASSKEY_CHALLENGE.as_slice())
        && text("origin") == Some(PASSKEY_ORIGIN)
        && cross != Some(true)
}

/// An accepted reply is for this site and this ceremony, and the device checked
/// the user.
fn assert_vouched(choices: u8, flags: u8, client: &[u8], kind: &str) {
    assert_eq!(choices & CHOOSE_OTHER_SITE, 0, "a reply for another site");
    assert_ne!(flags & USER_PRESENT, 0, "a reply with no user present");
    assert_ne!(flags & USER_VERIFIED, 0, "a reply with no verified user");
    assert!(
        is_right_client(client, kind),
        "a reply with wrong client data"
    );
}

/// An accepted id is from one byte to the limit.
fn assert_id_length(id: &[u8]) {
    assert!(
        (1..=PASSKEY_MAX_ID).contains(&id.len()),
        "an id outside its limits"
    );
}

/// `id` and `key` are the bytes of the authenticator data `auth` where the
/// format puts them. Without extensions, the key ends the data.
fn assert_in_place(auth: &[u8], id: &[u8], key: &[u8]) {
    assert_id_length(id);
    let stated = u16::from_be_bytes([auth[ID_LENGTH_AT], auth[ID_LENGTH_AT + 1]]);
    assert_eq!(id.len(), usize::from(stated), "an id of another length");
    let after = auth[ID_AT..]
        .strip_prefix(id)
        .expect("the id is the data's own bytes");
    let left = after
        .strip_prefix(key)
        .expect("the key is the data's own bytes");
    assert!(!key.is_empty(), "an empty key");
    assert_eq!(
        left.is_empty(),
        auth[FLAGS_AT] & EXTENSIONS == 0,
        "bytes after the key the flags do not state"
    );
}
