//! Fuzz target: a random run of the runtime's array operations, compared after
//! each one with a list of keys and values.
//!
//! The check is `nvs_fuzz_checks::runtime_arrays`, which `cargo test` also runs
//! over `fuzz/seeds/runtime_arrays/` and a fixed set of sequences. Search with
//! `bun nv fuzz runtime_arrays --seconds <n>`.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::runtime_arrays(data));
