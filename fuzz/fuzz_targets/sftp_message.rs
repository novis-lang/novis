//! Fuzz target: the SFTP client's reader of the server's messages.
//!
//! The check is `nvs_fuzz_checks::sftp_message`, which `cargo test` also runs
//! over every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz sftp_message --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::sftp_message(data));
