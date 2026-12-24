//! Fuzz target: the readers of a query string and an urlencoded body.
//!
//! The check is `nvs_fuzz_checks::form_fields`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz form_fields --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::form_fields(data));
