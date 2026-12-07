//! The process's live heap, summed over every thread: `nvs_runtime::budget::process_live_bytes`.
//!
//! `rule:programs/memory-comes-back-to-its-baseline` compares this sum with a baseline to the byte,
//! so these cases compare it exactly too. The sum belongs to the process, so no thread but the
//! case's own may allocate while it reads.
//!
//! **That is why this file has no libtest harness** (`harness = false` in the crate's manifest).
//! libtest runs a case on a thread of its own, and its main thread allocates its bookkeeping as the
//! case starts: the map of running tests (148 bytes), the timeout queue (608), and the context and
//! waiter entry of its channel wait (48 and 96). On a loaded machine a reading at the case's start
//! can come before some of those blocks and the next reading after them. Here [`main`] runs the
//! case on the process's only thread, and takes the arguments a runner passes: `--list` names the
//! case, and a filter or `--exact` selects it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use nvs_runtime::budget::process_live_bytes;

const PAYLOAD: usize = 100_000;

/// The one case, by the name a runner selects it with.
const NAME: &str = "the_sum_counts_an_ended_threads_bytes_until_another_thread_frees_them";

/// Allocates `PAYLOAD` bytes on a thread that then ends, and returns them.
fn built_on_an_ended_thread() -> Vec<u8> {
    std::thread::spawn(|| vec![7_u8; PAYLOAD])
        .join()
        .expect("the thread returns its bytes")
}

fn the_sum_counts_an_ended_threads_bytes_until_another_thread_frees_them() {
    // The first spawn fills what a process makes once for its threads.
    drop(built_on_an_ended_thread());
    let before = process_live_bytes();

    let bytes = built_on_an_ended_thread();
    let held = process_live_bytes();
    drop(bytes);
    let after = process_live_bytes();

    assert_eq!(
        held.wrapping_sub(after),
        isize::try_from(PAYLOAD).expect("fits"),
        "the payload counts from the ended thread until this thread frees it"
    );
    assert_eq!(
        after, before,
        "a spawned thread that ended leaves the sum where it found it"
    );
}

/// What a runner asked for: the libtest arguments `cargo test` and `cargo nextest` pass.
#[derive(Default)]
struct Asked {
    list: bool,
    ignored: bool,
    exact: bool,
    filters: Vec<String>,
    skips: Vec<String>,
}

impl Asked {
    fn read() -> Self {
        let mut asked = Self::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--list" => asked.list = true,
                "--ignored" => asked.ignored = true,
                "--exact" => asked.exact = true,
                "--skip" => asked.skips.extend(args.next()),
                // The flags that take the next argument as their value.
                "--format" | "--test-threads" | "--color" | "--logfile" | "--shuffle-seed"
                | "-Z" => drop(args.next()),
                flag if flag.starts_with('-') => {}
                _ => asked.filters.push(arg),
            }
        }
        asked
    }

    /// Whether the case runs: it is not ignored, a filter selects it, and no skip names it.
    fn selects(&self) -> bool {
        let matches = |filter: &String| {
            if self.exact {
                filter == NAME
            } else {
                NAME.contains(filter.as_str())
            }
        };
        !self.ignored
            && (self.filters.is_empty() || self.filters.iter().any(matches))
            && !self.skips.iter().any(matches)
    }
}

#[expect(
    clippy::print_stdout,
    reason = "a test binary's harness prints the lines `cargo test` and nextest read"
)]
fn main() {
    let asked = Asked::read();
    let selected = asked.selects();
    if asked.list {
        if selected {
            println!("{NAME}: test");
        }
        return;
    }
    let start = Instant::now();
    let (verdict, passed, failed, filtered) = if selected {
        println!("\nrunning 1 test");
        let ok = catch_unwind(AssertUnwindSafe(
            the_sum_counts_an_ended_threads_bytes_until_another_thread_frees_them,
        ))
        .is_ok();
        println!("test {NAME} ... {}", if ok { "ok" } else { "FAILED" });
        if ok {
            ("ok", 1, 0, 0)
        } else {
            ("FAILED", 0, 1, 0)
        }
    } else {
        println!("\nrunning 0 tests");
        ("ok", 0, 0, 1)
    };
    println!(
        "\ntest result: {verdict}. {passed} passed; {failed} failed; 0 ignored; 0 measured; \
         {filtered} filtered out; finished in {:.2}s\n",
        start.elapsed().as_secs_f64()
    );
    if failed > 0 {
        std::process::exit(101);
    }
}
