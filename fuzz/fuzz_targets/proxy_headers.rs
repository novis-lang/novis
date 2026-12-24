//! Fuzz target: the `traceparent` and `X-Forwarded-*` readers.
//!
//! The check is `nvs_fuzz_checks::proxy_headers`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz proxy_headers --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::proxy_headers(data));
