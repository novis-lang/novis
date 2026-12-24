//! Fuzz target: the text of a job's id, and the checks of `Core\Validate`.
//!
//! The check is `nvs_fuzz_checks::checked_texts`, which `cargo test` also runs over every
//! saved input under `fuzz/seeds/`. Search with
//! `bun nv fuzz checked_texts --seconds <n>` from Windows.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| nvs_fuzz_checks::checked_texts(data));
