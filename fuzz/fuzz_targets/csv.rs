//! Fuzz target: a CSV document, whole and in pieces.
//!
//! The check is `nvs_fuzz_checks::csv`, which `cargo test` also runs over every
//! saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz csv --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::csv(data));
