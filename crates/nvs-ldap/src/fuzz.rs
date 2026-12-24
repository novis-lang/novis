//! The fuzzing seam: the doors to the private readers of a directory server's
//! messages, for the check in `nvs-fuzz-checks` that the target under
//! `fuzz/fuzz_targets/` and a plain `cargo test` both run
//! (`rule:testing/a-fuzz-search-gates-nothing`).
//!
//! **One hidden module rather than a wider visibility on each reader.** Each
//! door is a child module of the reader it calls, in `fuzz/`, and is named
//! again here. Nothing here is called on a request path, and it spends nothing
//! until a target calls it.

pub use crate::conn::fuzz_door::*;
pub use crate::ranged::fuzz_door::*;
