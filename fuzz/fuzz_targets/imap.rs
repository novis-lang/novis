//! Fuzz target: the reader of an IMAP server's responses and folder names.
//!
//! The check is `nvs_fuzz_checks::imap`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz imap --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::imap(data));
