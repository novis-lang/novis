//! Fuzz target: the reader of a reply's body in the HTTP client.
//!
//! The check is `nvs_fuzz_checks::reply_body`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz reply_body --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::reply_body(data));
