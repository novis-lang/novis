//! The operation fuzzers: random runs of the runtime's own operations, each
//! compared after every step with a model written in plain Rust.
//!
//! An input is a sequence. Each byte is one choice, read by the shared
//! [`Draw`], and the sequence ends with the input or after [`STEPS`] steps. The
//! model is the simplest thing that is right, because one with an optimisation
//! of its own could share the runtime's mistake.
//!
//! **Every sequence ends with a count.** The check drops everything it made and
//! reads the thread's live bytes, which must be what they were at the start.
//!
//! **Only safe methods are called.** They must hold for any order of calls. The
//! raw entry points that compiled code calls are reached by `programs`.
//!
//! **Memory:** a few small values and their models at a time, for one input.

mod arrays;
mod objects;
mod strings;

use std::hash::Hasher;

use nvs_runtime::budget::{detached_bytes, live_bytes};

use crate::programs::Draw;

pub use arrays::runtime_arrays;
pub use objects::runtime_objects;
pub use strings::runtime_strings;

/// The most steps one input makes. A search may grow an input past this, and
/// more steps of the same few values reach nothing new.
const STEPS: usize = 512;

/// Keeps the one number a string's hash is made of.
struct Digest(u64);

impl Hasher for Digest {
    fn write(&mut self, _: &[u8]) {
        unreachable!("a string hashes as its digest")
    }

    fn write_u64(&mut self, digest: u64) {
        self.0 = digest;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// The bytes, the process's share included, that `run` over `data` allocated
/// and did not free.
fn left_over(data: &[u8], run: impl FnOnce(&mut Draw<'_>)) -> isize {
    // A thread allocates its empty array once and keeps it.
    nvs_runtime::array::prime_empty_array();
    let before = live_bytes() + detached_bytes();
    run(&mut Draw::new(data));
    live_bytes() + detached_bytes() - before
}
