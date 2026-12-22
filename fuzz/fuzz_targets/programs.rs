//! Fuzz target: whole typed programs, each run with every lowering switch on
//! and with every one off, which must give one result.
//!
//! The check is `nvs_fuzz_checks::programs`, which `cargo test` also runs over
//! a fixed set of seeds. It compiles and runs two programs per input, so no
//! run of `bun nv fuzz --all` takes it. Search with
//! `bun nv fuzz programs --seconds <n>`.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::programs(data));
