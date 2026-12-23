//! Fuzz target: a random run of the runtime's object and value operations,
//! compared after each one with a map of owners.
//!
//! The check is `nvs_fuzz_checks::runtime_objects`, which `cargo test` also runs
//! over `fuzz/seeds/runtime_objects/` and a fixed set of sequences. Search with
//! `bun nv fuzz runtime_objects --seconds <n>`.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::runtime_objects(data));
