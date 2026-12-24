//! Fuzz target: the reader of encrypted tokens.
//!
//! The check is `nvs_fuzz_checks::jwe`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz jwe --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::jwe(data));
