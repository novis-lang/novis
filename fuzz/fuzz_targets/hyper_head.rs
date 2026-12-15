//! Fuzz target: `hyper`'s request head parser, behind the server's connection.
//!
//! The check is `nvs_fuzz_checks::hyper_head`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz hyper_head --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::hyper_head(data));
