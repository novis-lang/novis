//! Fuzz target: the SSH transport's reader of a server's version line and
//! plaintext packets.
//!
//! The check is `nvs_fuzz_checks::ssh_packet`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz ssh_packet --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::ssh_packet(data));
