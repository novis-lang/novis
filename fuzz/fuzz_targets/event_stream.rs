//! Fuzz target: the walks over the events and the lines of a streamed reply.
//!
//! The check is `nvs_fuzz_checks::event_stream`, which `cargo test` also runs
//! over every saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz event_stream --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::event_stream(data));
