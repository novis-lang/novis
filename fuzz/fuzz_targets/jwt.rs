//! Fuzz target: the readers of a signed token and of a remote key set.
//!
//! The check is `nvs_fuzz_checks::jwt`, which `cargo test` also runs over every
//! saved input under `fuzz/seeds/`. Search with `bun nv fuzz jwt --seconds <n>`
//! from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::jwt(data));
