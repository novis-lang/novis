use nvs_stdlib::regex::{search_each_tier, validate};

/// The subjects every pattern is searched in, beside the one the input
/// carries: short, so a search the step budget allows ends quickly.
const SUBJECTS: [&str; 3] = ["", "xx", "aBc 12-3 café\n"];

/// The longest subject an input may carry after its pattern.
const SUBJECT_BYTES: usize = 64;

/// Compiling and searching with a `Core\Regex` pattern must not panic or hang
/// on any text, the engine a pattern lands on is the same every time it is
/// compiled, and where both engines compile a pattern they find the same
/// first match (`rule:core-classes/regex-two-tiers`).
///
/// The input is the pattern, then a NUL byte and the subject, which is cut to
/// [`SUBJECT_BYTES`]. An input with no NUL byte is a pattern alone.
pub fn regex(data: &[u8]) {
    let (pattern, subject) = match data.iter().position(|&byte| byte == 0) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[][..]),
    };
    let Ok(pattern) = std::str::from_utf8(pattern) else {
        return;
    };
    let once = validate(pattern);
    assert_eq!(once, validate(pattern), "a pattern's tier is fixed");
    if once.is_err() {
        return;
    }
    let carried = std::str::from_utf8(&subject[..subject.len().min(SUBJECT_BYTES)]).ok();
    for subject in SUBJECTS.into_iter().chain(carried) {
        let each = search_each_tier(pattern, subject);
        if let (Some(linear), Some(Ok(backtracking))) = (each.linear, &each.backtracking) {
            assert_eq!(
                linear, *backtracking,
                "the two engines found different first matches of `{pattern}` in {subject:?}"
            );
        }
    }
}
