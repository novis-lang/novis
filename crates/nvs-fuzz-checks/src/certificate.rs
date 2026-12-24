use nvs_host::tls::leaf;

/// The most bytes one byte of a certificate becomes in a name's text. Only the
/// short name of a key comes near it. `\00` for a zero byte is three.
const LONGEST_PER_BYTE: usize = 16;

/// The reader behind `Core\Http\TlsInfo` must not panic on any certificate.
///
/// The server a program connects to chooses the certificate, and with
/// `tlsVerify: false` so does anyone on the way to it. A program compares the
/// subject's text to decide which server it talks to. If a value could contain
/// what stands between two attributes, a certificate for `x, O=Shop` would read
/// like one that says it is from `Shop`. So:
///
/// - each attribute of a name starts with its key, which is letters, digits,
///   dots and hyphens, and nothing in a value can start another attribute;
/// - a name's text has no zero byte, and is at most `LONGEST_PER_BYTE` times as
///   long as the certificate;
/// - a second read gives the same text.
///
/// The input is the certificate in DER.
pub fn certificate(data: &[u8]) {
    let Some(read) = leaf(data) else {
        return;
    };
    for name in [read.subject(), read.issuer()] {
        assert!(
            name.len() <= LONGEST_PER_BYTE * data.len(),
            "a name of {} bytes from {} bytes",
            name.len(),
            data.len()
        );
        assert!(!name.contains('\0'), "{name:?} has a zero byte");
        if !name.is_empty() {
            assert_attributes(name);
        }
    }
    let again = leaf(data).expect("a certificate reads again");
    assert_eq!(
        (again.subject(), again.issuer(), again.expiry()),
        (read.subject(), read.issuer(), read.expiry())
    );
}

/// Asserts that every `,` and `+` of `name` with no backslash before it ends an
/// attribute, and that each attribute has a key.
fn assert_attributes(name: &str) {
    let mut start = 0;
    let mut chars = name.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            ',' | '+' => {
                // `, ` or ` + `.
                let end = if c == ',' { at } else { at - 1 };
                assert_key(&name[start..end], name);
                assert_eq!(name.as_bytes().get(at + 1), Some(&b' '), "{name:?}");
                start = at + 2;
            }
            '"' | ';' | '<' | '>' => panic!("{name:?} has a bare {c:?}"),
            _ => {}
        }
    }
    assert_key(&name[start..], name);
}

/// Asserts that `attribute` starts with a key and an equals sign.
fn assert_key(attribute: &str, name: &str) {
    let key = attribute.split_once('=').map(|(key, _)| key);
    assert!(
        key.is_some_and(|key| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        }),
        "{attribute:?} of {name:?} has no key"
    );
}
