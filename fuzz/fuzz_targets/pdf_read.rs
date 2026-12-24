//! Fuzz target: the reader of an existing PDF.
//!
//! The check is `nvs_fuzz_checks::pdf_read`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz pdf_read --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::pdf_read(data));
