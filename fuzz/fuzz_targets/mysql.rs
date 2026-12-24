//! Fuzz target: the reader of a MySQL server's replies.
//!
//! The check is `nvs_fuzz_checks::mysql`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz mysql --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::mysql(data));
