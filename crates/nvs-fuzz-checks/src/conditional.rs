use nvs_runtime::conditional::{Asked, Decision, decide, ranged};

/// The entity tag of the representation, where it has one.
const TAG: &str = "\"a\"";

/// The range decision must not panic on any header bytes, and it never sends a
/// byte outside the body.
///
/// An attacker could use a window past the end, which would read other memory
/// or another file's bytes, and many ranges in one request, which would make a
/// small request send a body many times. So a response has one window, inside the
/// body, and a second range of any form is a `416`. A `206` is sent only for a
/// `Range` that starts where the client asked, and only where `If-Range` is
/// absent or has the current tag. A `304` is sent only for an `If-None-Match`.
/// The head a stream is sent with states the same window.
///
/// The input is a flag byte, eight bytes of the body's length, and then
/// `If-None-Match`, `If-Range` and each `Range` line, separated by NUL. An empty
/// `If-None-Match` or `If-Range` is a header that did not arrive.
pub fn conditional(data: &[u8]) {
    let Some((&flags, rest)) = data.split_first() else {
        return;
    };
    let Some((length, rest)) = rest.split_first_chunk::<8>() else {
        return;
    };
    let total = u64::from_le_bytes(*length);
    let tag = (flags & 1 == 1).then_some(TAG);
    let names = ["If-None-Match", "If-Range"]
        .into_iter()
        .chain(std::iter::repeat("range"));
    let fields: Vec<(&str, &[u8])> = names
        .zip(rest.split(|&byte| byte == 0))
        .filter(|(name, value)| *name == "range" || !value.is_empty())
        .collect();
    let value = |wanted: &str| {
        let found = fields.iter().find(|(name, _)| *name == wanted);
        found.map(|(_, value)| *value)
    };
    let ranges = fields.iter().filter(|(name, _)| *name == "range").count();
    let asked = Asked::from_fields(fields.iter().copied());

    let decision = decide(asked, tag, total);
    let sent = ranged(asked, tag, total);
    let stated = sent
        .headers
        .iter()
        .find(|header| &*header.name == "Content-Range")
        .map(|header| &*header.value);
    assert!(
        sent.headers.len() <= 3,
        "the decision adds at most three headers"
    );

    let window = match decision {
        Decision::NotModified => {
            assert!(
                tag.is_some() && value("If-None-Match").is_some(),
                "a `304` nobody asked for"
            );
            assert_eq!((sent.status, stated), (Some(304), None));
            assert_eq!(sent.window.length(), 0, "a `304` has no body");
            return;
        }
        Decision::Unsatisfiable => {
            assert!(ranges > 0, "a `416` for a request with no `Range`");
            assert_eq!(sent.status, Some(416));
            assert_eq!(stated, Some(format!("bytes */{total}").as_str()));
            assert_eq!(sent.window.length(), 0, "a `416` has no body");
            return;
        }
        Decision::Send(window) => window,
    };
    assert_eq!(
        (sent.window.offset(), sent.window.length()),
        (window.at, window.len),
        "the head and the decision state one window"
    );
    let end = window.at.checked_add(window.len);
    assert!(
        end.is_some_and(|end| end <= total),
        "a window outside the body"
    );
    if !window.partial {
        assert_eq!((window.at, window.len), (0, total), "a `200` is the whole");
        assert_eq!((sent.status, stated), (None, None));
        return;
    }
    assert!(window.len > 0, "an empty `206`");
    assert_eq!(ranges, 1, "a `206` for more than one `Range` line");
    assert_eq!(sent.status, Some(206));
    let last = window.at + window.len - 1;
    let range = format!("bytes {}-{last}/{total}", window.at);
    assert_eq!(stated, Some(range.as_str()));
    if let Some(condition) = value("If-Range") {
        assert_eq!(
            Some(condition.trim_ascii()),
            tag.map(str::as_bytes),
            "a `206` for another tag"
        );
    }
    let asked = value("range").expect("a `206` has a `Range`").trim_ascii();
    let spec = asked.strip_prefix(b"bytes=").expect("a `206` for bytes");
    assert!(!spec.contains(&b','), "a `206` for a list of ranges");
    let dash = spec.iter().position(|&byte| byte == b'-');
    let first = &spec[..dash.expect("a range has a dash")];
    if first.is_empty() {
        assert_eq!(last, total - 1, "a suffix ends at the end");
    } else {
        let first: u64 = std::str::from_utf8(first)
            .expect("a bound is digits")
            .parse()
            .expect("a bound is digits");
        assert_eq!(first, window.at, "a `206` starts where the client asked");
    }
}
