//! Fuzz target: the formulas of a workbook, parsed and computed.
//!
//! The check is `nvs_fuzz_checks::formulas`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz formulas --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::formulas(data));
