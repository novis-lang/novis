//! Fuzz target: a passkey's replies and a push subscription.
//!
//! The check is `nvs_fuzz_checks::browser_keys`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz browser_keys --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::browser_keys(data));
