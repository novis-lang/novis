//! Fuzz target: the reader of xlsx, xlsm, xlsb, xls and ods files.
//!
//! The check is `nvs_fuzz_checks::spreadsheet`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz spreadsheet --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::spreadsheet(data));
