//! Fuzz target: the reader of an LDAP server's messages and values.
//!
//! The check is `nvs_fuzz_checks::ldap`, which `cargo test` also runs over
//! every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz ldap --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::ldap(data));
