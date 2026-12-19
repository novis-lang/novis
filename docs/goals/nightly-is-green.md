---
looper: 1
title: "every red the nightly run had has a found cause and a fix"
summary: "Reached when the Miri, cold_memory, zero_growth, nvs-lsp and proofs reds of nightly run 50278506105 each have a found cause and a fix with no bound raised, and each named test is green on the setup where it was red or on the closest one this machine has."
context: [docs/agent/testing.md]
stages:
  - id: 1
    title: "Miri reports no Undefined Behavior in nvs-stdlib"
    status: done
    context: [crates/nvs-runtime/src/object.rs, .github/workflows/ci.yml]
  - id: 2
    title: "the memory, language server and proofs reds have a found cause and a fix"
    status: done
    context: [crates/nvs-cli/tests/cold_memory.rs, crates/nvs-cli/tests/zero_growth.rs]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, nightly-is-green]
    timeout: 900
---

# every red the nightly run had has a found cause and a fix

## Why

Nightly run `50278506105`, at `f4c80d06e7`, is red, and nobody has looked for a cause:

- **Miri, `nvs-stdlib` parts 3, 5, 8, 10, 16, 17 and 18 of 18.** The two logs read, 10 and 18, are
  Undefined Behavior: a class descriptor is retagged `SharedReadOnly` through a tag that is gone from
  the borrow stack. The places are `crates/nvs-runtime/src/object.rs:2731`
  (`a_class_reaches_its_private_member_on_an_instance_of_a_subclass`) and
  `crates/nvs-stdlib/src/json.rs:4231` (`secret_spans_names_each_value_a_secret_property_takes`). The
  other five logs are unread.
- **Linux, `cold_memory`.** `a_long_idle_after_many_programs_leaves_the_rest_of_a_few` grows about
  38,960 bytes on x86_64 and aarch64. `the_first_connection_and_job_leave_nothing_at_the_long_idle`
  grows 40,500 bytes on x86_64.
- **macOS.** `a_cancelled_or_limited_request_grows_nothing` grows 2,276 bytes on the cancelled request,
  rising over the readings. `nvs-lsp`'s
  `a_settle_republishes_only_the_open_documents_whose_diagnostics_changed` gets one publish too many.
- **The job `proofs / linux-x86_64`**, whose log is unread.

The push run after it, `50432111862` at `641b2dbf26`, is red in more jobs, and no log of it is read:
Miri parts 2, 3, 5, 7, 8, 10, 12, 16, 17 and 18, both cost guards (Linux and macOS), the tests on both
Linux runners, and `proofs / linux-x86_64`.

`release-backlog` also left two reds that came once and have no cause. They are in `### Backlog`.

## Standing decisions

**Miri first.** Undefined Behavior in the runtime is a security question, and one cause may explain
all seven parts.

**A red is fixed at its cause, and a bound is never the fix.** An investigation that does not find its
cause in one session writes what it measured and ruled out into `### Backlog`.

**Lanes.** Stages 1 and 2 touch disjoint files. The unread logs go to `reader` subagents, one per job.

**What this machine cannot show.** There is no macOS here, so a macOS fix is proved by a count that
holds on Linux in WSL, and the next nightly confirms it.

## Stages

### 1. Miri reports no Undefined Behavior in nvs-stdlib

**Split:** one `reader` subagent per unread Miri log.

- [x] Read the logs of parts 3, 5, 8, 16 and 17, and group the seven reds by cause.
- [x] `crates/nvs-runtime/src/object.rs:2731`: the descriptor's pointer keeps its provenance, and the
  fix holds for every place in the group.
- [x] Each test that was red is green under Miri by name, with the flags of
  `.github/workflows/ci.yml:1640`.

### 2. the memory, language server and proofs reds have a found cause and a fix

- [x] `crates/nvs-cli/tests/cold_memory.rs`: the two tests are green in WSL with `bun nv linux-test`.
- [x] `crates/nvs-cli/tests/zero_growth.rs`: the cancelled request's growth has a found cause and a fix.
- [x] `nvs-lsp`'s settle test: the publish too many has a found cause and a fix.
- [x] The log of `proofs / linux-x86_64` is read, and what it names is fixed.

### 3. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. Every red of run `50278506105` has a found cause and a fix, and no bound moved.

- **`cold_memory`.** With the buffer fix, the two tests at `crates/nvs-cli/tests/cold_memory.rs:1300`
  and `:1336` are green in 60 of 60 runs each in WSL. The first failed 4 of 60 before it.
  The second was never red here, so for it, and for the 39,844 bytes of `every_reload_kind_grows_nothing`,
  the same cause is likely and not shown.
- **`zero_growth`, the cancelled request.** The heap does not grow with the requests. Each of the 200
  runs moved the idle clock 30 s, so the long idle came between two readings. A print per run showed
  each step beside a move of the `rests` count: +936 bytes at the first long idle, -268,056 when the
  program was unloaded, and up again when a later request compiled it. A production server unloads
  a program after an hour with no request, and most cancelled requests end before they run it.
  - `growth` now starts each kind just after that hour, with the program loaded again, and the
    cancelled request waits for its end without a move of the clock.
  - The reload checker's job channel is bounded (`JOBS` in `crates/nvs-cli/src/reload_endpoint.rs`),
    so its first message allocates nothing.
  - In WSL the test is green in 16 of 16 runs, and every other case of the file is green once.
- **`proofs / linux-x86_64`.** `bun nv site --check shots` is green with the viewer link fix.
- **`nvs-lsp`'s settle test and `release_soak`** are green here with their fixes.

Only the next nightly shows macOS. Of run `50262283050`'s two reds, macOS is in `### Backlog`. Windows
is `start_cost`, which has been green since `4e44743ab8` and needs nothing. `proofs / linux-x86_64` in
run `50432111862` ended on a connection to GitHub that timed out.

### Next

Stage 3, the gate stage. No test is expected to go red.

1. `bun nv site --check review` is green at the end of stage 2, so no text waits for the newcomer
   review. Run it again and tick the item.
2. The check the pack names: `looper verify` at a full gate. At a close, `cargo build`, clippy and this
   goal's tests by name: the two of `cold_memory.rs` above,
   `a_cancelled_or_limited_request_grows_nothing`, and
   `the_watch_threads_rest_frees_the_buffer_of_the_last_record_it_wrote`.
3. `bun nv close --goal nightly-is-green`, and each red it names fixed.

### Backlog

- **The registry test's 30 s reply has no found cause, and did not come back.**
  `an_advisory_confirmed_with_a_passkey_is_in_the_feed_at_once` passed `BOUND` once, during a
  whole-tree verify, at `crates/nvs-cli/tests/registry_build.rs:1346`, which any browser request of
  the test reaches. `BOUND` is still 30 s. 80 runs with `bun nv copies` and 30 beside the test step of
  `bun nv verify --fast` were green. The slowest request beside verify was `POST /api/tokens`, 2,101 ms.
  - Of one child process, the creation took at most 58 ms, the wait for a pool thread 40 ms and the
    task's resume 308 ms. The time is in the child: one `nvs registry log append` took 1,382 ms from
    its start to its `main`, and then ran 5 ms. Why a start takes that long was not measured.
  - Ruled out: the write lock (72 ms at most), the webhooks (no row), the scheduled scripts (compiled
    on the blocking pool), and a child that keeps another child's pipe open on Windows. `std` makes the
    pipe ends, starts the child and closes them under one lock.
  - If it comes back, time the same parts in that run: a child's creation, its `main`, its exit and
    the resume.
- **macOS: `zero_growth`'s `every_request_kind_grows_nothing` stepped 3,283 bytes once** on the HTTP
  client kind, readings `[2024326, 2024326, 2024326, 2024326, 2027609]` (run `50262283050`). The likely
  cause is the long idle, and it is not shown on macOS. That kind is the case's fourth, so its fifth
  reading is the 20th, and 20 moves of 30 s are the 600 s of the long idle. Each kind now starts after
  a long idle of its own, so it should not come back. If it does, take a `blocks` build's report on macOS
  (`Served::report`), which names the thread and site that grew.
