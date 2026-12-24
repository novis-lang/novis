//! Fuzz target: the `Range`, `If-Range` and `If-None-Match` decision.
//!
//! The check is `nvs_fuzz_checks::conditional`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz conditional --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::conditional(data));
