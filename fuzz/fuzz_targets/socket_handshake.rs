//! Fuzz target: the WebSocket opening and the frames after it.
//!
//! The check is `nvs_fuzz_checks::socket_handshake`, which `cargo test` also
//! runs over every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz socket_handshake --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::socket_handshake(data));
