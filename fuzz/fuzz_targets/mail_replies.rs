//! Fuzz target: the readers of an SMTP server's replies and of a token
//! server's reply.
//!
//! The check is `nvs_fuzz_checks::mail_replies`, which `cargo test` also runs
//! over every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz mail_replies --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::mail_replies(data));
