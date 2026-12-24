use nvs_server::fuzz::urlencoded_field;
use nvs_stdlib::fuzz::query_fields;

/// How many pairs and names of one input the two readers are compared on. The
/// comparison reads the whole input once per name.
const COMPARED: usize = 32;

/// One pair's name and text, as each of the two readers gives it.
struct Pair {
    name: String,
    /// What `Core\Request` gives, or `None` where the name opens an array.
    program: Option<Vec<u8>>,
    /// What the CSRF check gives, or `None` where it passes the pair over.
    check: Option<Vec<u8>>,
}

/// The readers of a query string and an urlencoded body must not panic on any
/// bytes, and what they give is bounded by the input.
///
/// `Core\Request` reads a query string and a form body into arrays. It gives at
/// most one value for each pair, opens at most one array for each `[]` in the
/// input, and its values have no more bytes than the input.
///
/// The server reads the CSRF token out of the same bytes with a reader of its
/// own. An attacker could use a pair that the check reads one way and the
/// program another way. So for one pair both give the same text, and the check
/// passes over only a pair with a malformed escape. In the whole input the check
/// takes the first pair with a name and the program takes the last.
///
/// The input is the encoded text.
pub fn form_fields(data: &[u8]) {
    // A body is octets, and only the check reads one that is not UTF-8.
    let token = urlencoded_field(data, nvs_server::route::TOKEN_FIELD);
    assert!(token.is_none_or(|token| token.len() <= data.len()));
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    let whole = query_fields(text);
    if let Some(whole) = &whole {
        assert!(whole.values <= text.split('&').count(), "a value per pair");
        assert!(whole.arrays <= text.len() / 2, "an array per `[]`");
        assert!(whole.bytes <= text.len(), "decoding never adds bytes");
    }

    let mut pairs: Vec<Pair> = Vec::new();
    for written in text.split('&').take(COMPARED) {
        let Some(read) = query_fields(written) else {
            continue;
        };
        assert!(read.fields.len() <= 1, "one pair is one parameter");
        let Some((name, program)) = read.fields.into_iter().next() else {
            continue;
        };
        let name = String::from_utf8(name).expect("a parameter's name is text");
        let check = urlencoded_field(written.as_bytes(), &name).map(String::into_bytes);
        if let Some(program) = &program {
            match &check {
                Some(check) => assert_eq!(check, program, "two texts for one pair"),
                None => assert!(
                    malformed_escape(written),
                    "the check passes over a pair the program reads"
                ),
            }
        }
        pairs.push(Pair {
            name,
            program,
            check,
        });
    }

    // Past the bound a later pair could hold the last value of a name.
    let Some(whole) = whole.filter(|_| text.split('&').count() <= COMPARED) else {
        return;
    };
    for (name, value) in &whole.fields {
        let same = || pairs.iter().filter(|pair| pair.name.as_bytes() == name);
        if same().any(|pair| pair.program.is_none()) {
            continue;
        }
        let last = same().next_back().expect("a parameter comes from a pair");
        assert_eq!(value, &last.program, "the program takes the last value");
        let first = same().find_map(|pair| pair.check.clone());
        let check = urlencoded_field(data, &last.name).map(String::into_bytes);
        assert_eq!(check, first, "the check takes the first value");
    }
}

/// Whether a `%` in `text` is not followed by two hex digits.
fn malformed_escape(text: &str) -> bool {
    text.as_bytes()
        .split(|&byte| byte == b'%')
        .skip(1)
        .any(|after| !matches!(after, [a, b, ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit()))
}
