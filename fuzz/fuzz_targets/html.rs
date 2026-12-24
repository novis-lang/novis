//! Fuzz target: an HTML document given to the sanitizer.
//!
//! The check is `nvs_fuzz_checks::html`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz html --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::html(data));
