//! Fuzz target: whole typed programs, each run with every lowering switch on
//! and with every one off, which must give one result.
//!
//! The check is `nvs_fuzz_checks::programs`, which `cargo test` also runs over
//! a fixed set of seeds. It compiles and runs two programs per input, so no
//! run of `bun nv fuzz --all` takes it. Search with
//! `bun nv fuzz programs --seconds <n>`.
//!
//! With `NVS_PROGRAM_TEXT` set, an input is the text of a program and not the
//! bytes that draw one, so AddressSanitizer judges a program somebody wrote. A
//! search never sets it.

#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    if std::env::var_os("NVS_PROGRAM_TEXT").is_none() {
        nvs_fuzz_checks::programs(data);
    } else if !data.is_empty() {
        // libFuzzer also runs an empty input first, which is no program.
        nvs_fuzz_checks::agrees(std::str::from_utf8(data).expect("a program is UTF-8 text"));
    }
});
