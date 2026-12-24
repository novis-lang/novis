//! Fuzz target: the reader of a shared store's replies.
//!
//! The check is `nvs_fuzz_checks::redis`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz redis --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::redis(data));
