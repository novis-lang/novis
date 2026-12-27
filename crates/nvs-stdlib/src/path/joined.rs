//! The path `Core\IO\Entry::path()` gives: the start folder of a walk joined to an entry's
//! relative path by `Core\Path::join`'s rules, so the two cannot come to disagree.
//!
//! It is a module of its own so that `Core\IO` reaches the one join this class has without a
//! helper in [`super`] that every `Core\Path` member would share.

/// `base` joined to `relative` as `Core\Path::join($base, $relative)` joins them: the base decides
/// the root, and the relative path's parts are appended, written with `Core\Path::SEPARATOR`.
pub(crate) fn join(base: &str, relative: &str) -> String {
    let parts = super::parse(base);
    let mut out = String::with_capacity(base.len() + relative.len() + 2);
    super::push_root(&mut out, &parts);
    let floor = out.len();
    for name in parts.names().chain(super::parse(relative).names()) {
        super::push_name(&mut out, floor, name);
    }
    if out.is_empty() {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::join;

    /// A relative path is appended to the base, and the base keeps its root.
    #[test]
    fn a_relative_path_is_appended_to_the_base() {
        let sep = std::path::MAIN_SEPARATOR_STR;
        assert_eq!(
            join("photos", "2024/a.jpg"),
            format!("photos{sep}2024{sep}a.jpg")
        );
        assert_eq!(join("/srv/app", "a"), format!("{sep}srv{sep}app{sep}a"));
        assert_eq!(join(".", "a"), format!(".{sep}a"));
    }
}
