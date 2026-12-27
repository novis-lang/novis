//! Task stacks leave the process room to map memory
//! (`rule:concurrency/a-task-stack-is-reserved-wide-and-pooled`).
//!
//! Linux limits how many mappings a process has, `vm.max_map_count`, and each task's stack
//! takes two. An idle connection is a task, so a client that opens many of them could take
//! every mapping. The allocator and the thread library would then get none, and a process
//! whose allocation fails ends.
//!
//! The count is one per process, so this file has one test and is a process of its own.

#![cfg(target_os = "linux")]

use nvs_host::{Scheduler, Waiting, suspend};
use nvs_runtime::{Ctx, OutputSink, TaskRoot};

/// The largest `vm.max_map_count` the test runs under. A kernel that allows more would make
/// it start more tasks than a test run has memory for.
const MOST_MAPPINGS: usize = 262_144;

/// How many mappings this process has now.
fn mappings() -> usize {
    std::fs::read_to_string("/proc/self/maps")
        .expect("the kernel lists this process's mappings")
        .lines()
        .count()
}

#[test]
fn parked_tasks_leave_the_process_room_to_map_memory() {
    let allowed: usize = std::fs::read_to_string("/proc/sys/vm/max_map_count")
        .expect("the kernel says how many mappings a process may have")
        .trim()
        .parse()
        .expect("the limit is a number");
    if allowed > MOST_MAPPINGS {
        return;
    }

    // Two mappings per stack, so this many tasks would take every one.
    let tasks = allowed / 2 + 64;
    let mut sched = Scheduler::new();
    for _ in 0..tasks {
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, |ctx| {
            suspend(ctx, Waiting::Parked);
        });
    }
    let parked = sched.run().parked;

    // Read before any assertion, because a failed one needs memory too.
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(40);
    let refused_blocks = (0..40)
        .filter(|_| {
            let mut block = Vec::new();
            let refused = block.try_reserve_exact(64 << 20).is_err();
            blocks.push(block);
            refused
        })
        .count();
    let thread = std::thread::Builder::new()
        .spawn(|| ())
        .map(|started| started.join().is_ok());
    drop(blocks);
    let refused = sched
        .take_finished()
        .into_iter()
        .filter_map(|mut ended| ended.ctx.take_fatal())
        .count();

    assert_eq!(refused_blocks, 0, "the allocator got no mapping");
    assert!(
        matches!(thread, Ok(true)),
        "a thread did not start: {thread:?}"
    );
    let used = mappings();
    assert!(
        used <= allowed - allowed / 16,
        "{parked} parked tasks left {used} of {allowed} mappings used"
    );
    assert_eq!(
        parked + refused,
        tasks,
        "a task with no stack did not end as a limit"
    );
    assert!(
        parked >= allowed / 4,
        "only {parked} tasks got a stack where {allowed} mappings are allowed"
    );
}
