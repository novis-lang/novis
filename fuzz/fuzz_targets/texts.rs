//! Fuzz target: a date by its pattern, and the media type of a file's first bytes.
//!
//! The check is `nvs_fuzz_checks::texts`, which `cargo test` also runs over every
//! saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz texts --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::texts(data));
