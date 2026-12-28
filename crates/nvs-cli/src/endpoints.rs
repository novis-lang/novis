//! The one URL the `nvs` tool reads for itself, from the environment
//! (`rule:config/the-update-endpoint-is-configuration`).
//!
//! `NVS_UPDATE_URL` replaces [`RELEASES`], the GitHub Releases API's latest release of the public
//! repository, which is all `nvs update-check` needs and is served by nobody but GitHub. It is not
//! an `nvs.toml` key: it configures the tool, not a deployment. An empty value counts as unset.
//!
//! It is read when it is asked for and never kept, so a test points one child process at its own
//! listener. Cost: one environment read per `nvs update-check`.

/// The variable that replaces [`RELEASES`].
pub(crate) const UPDATE_VARIABLE: &str = "NVS_UPDATE_URL";

/// The latest release of `https://github.com/novis-lang/novis`, as the Releases API serves it.
pub(crate) const RELEASES: &str = "https://api.github.com/repos/novis-lang/novis/releases/latest";

/// Where `nvs update-check` reads the latest release: `NVS_UPDATE_URL`, or [`RELEASES`].
pub(crate) fn update_url() -> String {
    set(UPDATE_VARIABLE).unwrap_or_else(|| RELEASES.to_owned())
}

/// `name`'s value with surrounding whitespace removed, or `None` where it is unset, empty or not
/// Unicode.
fn set(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub's `releases/latest` leaves out drafts and prereleases, so `nvs update-check` names
    /// only a published full release.
    #[test]
    fn the_update_address_serves_only_a_full_release_of_this_project() {
        assert_eq!(
            RELEASES,
            "https://api.github.com/repos/novis-lang/novis/releases/latest"
        );
    }
}
