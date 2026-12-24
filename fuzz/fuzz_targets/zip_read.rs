//! Fuzz target: the reader of a zip archive.
//!
//! The check is `nvs_fuzz_checks::zip_read`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz zip_read --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::zip_read(data));
