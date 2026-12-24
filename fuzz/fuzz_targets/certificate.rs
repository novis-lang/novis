//! Fuzz target: the names and the end date of a server's certificate.
//!
//! The check is `nvs_fuzz_checks::certificate`, which `cargo test` also runs over every
//! saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz certificate --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::certificate(data));
