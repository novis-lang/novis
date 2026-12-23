//! Fuzz target: a random run of the runtime's string operations, compared after
//! each one with a vector of bytes.
//!
//! The check is `nvs_fuzz_checks::runtime_strings`, which `cargo test` also runs
//! over `fuzz/seeds/runtime_strings/` and a fixed set of sequences. Search with
//! `bun nv fuzz runtime_strings --seconds <n>`.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::runtime_strings(data));
