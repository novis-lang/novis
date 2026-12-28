//! The fuzzing seam: thin wrappers over the readers of client bytes that are
//! private to this crate, for the checks in `nvs-fuzz-checks` that the targets
//! under `fuzz/fuzz_targets/` and a plain `cargo test` both run
//! (`rule:testing/a-fuzz-search-gates-nothing`).
//!
//! `nvs_stdlib::fuzz` is the same seam for that crate's readers and says why it
//! is one hidden module. Nothing here is called on a request path.

/// The first value of the field `name` in `encoded`, as the CSRF check reads a
/// token out of a query string or an urlencoded body.
#[must_use]
pub fn urlencoded_field(encoded: &[u8], name: &str) -> Option<String> {
    crate::route::field(encoded, name)
}

/// The `Sec-WebSocket-Accept` a `GET` with `headers` is answered with, or
/// `None` where it does not open a WebSocket.
#[must_use]
pub fn websocket_opening(headers: &hyper::HeaderMap) -> Option<String> {
    crate::serve::websocket_opening(&hyper::Method::GET, headers)
}
