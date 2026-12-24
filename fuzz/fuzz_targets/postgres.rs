//! Fuzz target: the reader of a PostgreSQL server's replies.
//!
//! The check is `nvs_fuzz_checks::postgres`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz postgres --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::postgres(data));
