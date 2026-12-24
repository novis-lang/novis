use nvs_stdlib::fuzz::{self, HtmlElement};

/// The elements that run or load code, change the page around them, or put a
/// reader's input into it. `input` is judged by its attributes instead.
const HARMFUL: &[&str] = &[
    "annotation-xml",
    "applet",
    "audio",
    "base",
    "basefont",
    "bgsound",
    "button",
    "canvas",
    "datalist",
    "dialog",
    "embed",
    "fieldset",
    "font",
    "foreignObject",
    "form",
    "frame",
    "frameset",
    "iframe",
    "keygen",
    "link",
    "listing",
    "map",
    "marquee",
    "math",
    "meta",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "optgroup",
    "option",
    "output",
    "param",
    "picture",
    "plaintext",
    "portal",
    "script",
    "select",
    "slot",
    "source",
    "style",
    "svg",
    "template",
    "textarea",
    "title",
    "track",
    "video",
    "xmp",
];

/// The attributes a browser reads as one address.
const ADDRESSES: &[&str] = &[
    "action",
    "archive",
    "background",
    "cite",
    "classid",
    "codebase",
    "data",
    "dynsrc",
    "formaction",
    "href",
    "icon",
    "longdesc",
    "lowsrc",
    "manifest",
    "poster",
    "profile",
    "src",
    "usemap",
];

/// The attributes a browser reads as several addresses, separated by whitespace
/// or commas.
const ADDRESS_LISTS: &[&str] = &["attributionsrc", "imagesrcset", "ping", "srcset"];

/// The schemes `rule:core-classes/html-sanitize` allows.
const SAFE_SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// `Core\Html::sanitize` must not panic on any text, and its output must hold
/// the properties `rule:core-classes/html-sanitize` states:
///
/// - a page that holds the output has no element that runs or loads code or
///   changes the page, and no attribute that runs code, sets a style or selects
///   the page's own rules;
/// - every address in it names no scheme or a safe one, and no address without
///   a scheme names a host;
/// - sanitizing the output again changes nothing;
/// - the output is at most eight times the square of the input's length, plus 16
///   bytes per input byte.
///
/// The output is judged by the elements a parse of it builds, against the lists
/// in this file and never the sanitizer's own. Parsing the raw input must not
/// panic either.
pub fn html(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = fuzz::html_elements(text);

    let clean = fuzz::html_sanitized(text);
    assert!(
        clean.len() <= longest_output(text.len()),
        "{} bytes of output for {} bytes of input",
        clean.len(),
        text.len()
    );

    let mut wrappers = Vec::new();
    for element in fuzz::html_elements(&format!("<!DOCTYPE html>{clean}")) {
        let (name, attributes) = &element;
        if matches!(name.as_str(), "html" | "head" | "body") {
            // The parse builds one of each around every page and gives it no
            // attribute, so an attribute here comes from a tag in the output.
            assert!(attributes.is_empty(), "{name} has {attributes:?}");
            wrappers.push(element);
            continue;
        }
        judge(&element);
    }
    assert_eq!(wrappers.len(), 3, "the page's own elements: {wrappers:?}");

    assert_eq!(fuzz::html_sanitized(&clean), clean, "sanitized again");
}

/// The most bytes the sanitizer writes for an input of `len` bytes.
///
/// The bound is quadratic because the HTML parsing algorithm opens a formatting
/// element, such as `<b title="...">`, again with all its attributes in each
/// block after the one it was left open in, so `len / 4` blocks can each repeat
/// a title of about `len` bytes.
///
/// The factor is for one parse, rounded up. One tag opens a formatting element
/// again at most nine times: eight rounds of the adoption agency, and one
/// reopening. A tag is at least three bytes long, and escaping writes at most
/// six bytes for one. With `a` bytes of attributes and `len - a` bytes of tags,
/// that is `9 * (len - a) / 3 * 6 * a`, which is at most `4.5 * len * len`. The
/// sanitizer may parse its output again, up to three parses in all. No parse
/// repeats a block, so a later one adds copies and does not multiply them.
/// Everything else grows by a constant factor: `<col>` alone writes a `colgroup`
/// around itself.
fn longest_output(len: usize) -> usize {
    8 * len * len + 16 * len
}

/// Fails if `element`, which the output put into a page, can do harm there.
fn judge((name, attributes): &HtmlElement) {
    assert!(!HARMFUL.contains(&name.as_str()), "a {name} element");
    // The parse writes a namespace's prefix before a colon.
    assert!(!name.contains(':'), "a {name} element");

    if name == "input" {
        // The one form control the rule allows is a checkbox nobody can change.
        let has = |wanted: &str, value: Option<&str>| {
            attributes.iter().any(|(attribute, found)| {
                attribute == wanted && value.is_none_or(|value| found == value)
            })
        };
        assert!(
            has("type", Some("checkbox")) && has("disabled", None),
            "an input with {attributes:?}"
        );
    }

    for (attribute, value) in attributes {
        let shown = || format!("{attribute}={value:?} on {name}");
        // HTML attribute names are ASCII case-insensitive.
        let attribute = attribute.to_ascii_lowercase();
        assert!(!attribute.starts_with("on"), "{}", shown());
        assert!(
            !attribute.contains(':') && attribute != "xmlns",
            "{}",
            shown()
        );
        assert!(
            !matches!(
                attribute.as_str(),
                "style" | "srcdoc" | "name" | "target" | "form" | "is" | "slot"
            ),
            "{}",
            shown()
        );
        // An `id` or a `class` is allowed only in the form Markdown's output
        // needs, which no page uses for its own names.
        if attribute == "id" {
            assert!(value.starts_with("md-"), "{}", shown());
        }
        if attribute == "class" {
            assert!(
                value.starts_with("language-") && !value.contains(char::is_whitespace),
                "{}",
                shown()
            );
        }
        if ADDRESSES.contains(&attribute.as_str()) {
            assert!(is_safe_address(value), "{}", shown());
        }
        if ADDRESS_LISTS.contains(&attribute.as_str()) {
            assert!(
                value
                    .split(|ch: char| ch == ',' || ch.is_ascii_whitespace())
                    .all(is_safe_address),
                "{}",
                shown()
            );
        }
    }
}

/// Whether `value`, read as a browser reads an address, names a safe scheme, or
/// names neither a scheme nor a host.
fn is_safe_address(value: &str) -> bool {
    // A browser removes leading control characters and spaces, and tab, line
    // feed and carriage return anywhere.
    let read: String = value
        .trim_start_matches(|ch: char| ch <= ' ')
        .chars()
        .filter(|ch| !matches!(ch, '\t' | '\n' | '\r'))
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some((scheme, _)) = read.split_once(':') {
        // Text before a colon is a scheme only when it is a letter followed by
        // letters, digits, `+`, `-` and `.`. In `page/a:b` it is a path.
        let is_scheme = scheme.starts_with(|ch: char| ch.is_ascii_lowercase())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if is_scheme {
            return SAFE_SCHEMES.contains(&scheme);
        }
    }
    // Two slashes name a host, and a browser reads a backslash as a slash.
    let mut start = read.chars();
    let mut slash = || matches!(start.next(), Some('/' | '\\'));
    !(slash() && slash())
}
