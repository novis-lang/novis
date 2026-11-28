//! Fuzz target: the FTP listing reader, over `MLSD` facts and the Unix and DOS
//! `LIST` forms.
//!
//! The check is `nvs_fuzz_checks::ftp_listing`, which `cargo test` also runs
//! over every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz ftp_listing --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::ftp_listing(data));
