//! Fuzz target: the FTP control connection's reader of replies.
//!
//! The check is `nvs_fuzz_checks::ftp_reply`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz ftp_reply --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::ftp_reply(data));
