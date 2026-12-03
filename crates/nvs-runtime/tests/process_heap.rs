//! The process's live heap, summed over every thread: `nvs_runtime::budget::process_live_bytes`.
//!
//! `rule:programs/memory-comes-back-to-its-baseline` compares this sum with a baseline to the byte,
//! so these cases compare it exactly too. The sum belongs to the process, so this file is a binary
//! of its own with one case, and no other test's threads allocate beside it.

use nvs_runtime::budget::process_live_bytes;

const PAYLOAD: usize = 100_000;

/// Allocates `PAYLOAD` bytes on a thread that then ends, and returns them.
fn built_on_an_ended_thread() -> Vec<u8> {
    std::thread::spawn(|| vec![7_u8; PAYLOAD])
        .join()
        .expect("the thread returns its bytes")
}

#[test]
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
