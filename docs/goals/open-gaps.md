---
looper: 1
title: "every gap record that no feature goal owns is built, or struck as a stated bound"
summary: "Reached when each gap record this goal owns is built and its record deleted, or struck as a stated bound in its module's prose, and bun nv owners --closes open-gaps is green."
context: [tools/nv/cmd/owners.ts, docs/agent/conventions.md]
stages:
  - id: 1
    title: "a burst of language server changes parses no more than the same changes one by one"
    status: done
    context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/tests/incremental.rs]
  - id: 2
    title: "a late-init retry prints its tasks' lines in one order under the release soak"
    status: done
    context: [crates/nvs-cli/tests/release_soak.rs, tests/conformance/core/late-init-a-failed-init-is-retried-by-the-next-read.nvst]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: owners
    stage: 3
    name: "no gap record names this goal"
    run: [bun, nv, owners, --closes, open-gaps]
    timeout: 600
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, open-gaps]
    timeout: 900
---

# every gap record that no feature goal owns is built, or struck as a stated bound

## Why

A gap record under `data/gaps/` that a CI run or a review found, and that no feature goal covers,
needs an owner on the chain (`bun nv owners --check`). Parked on the live goal, it turns that goal's
close red on work outside it. This goal owns such records, so a feature goal closes on its own work.

## Standing decisions

**One goal owns the gaps no feature goal fits.** A gap a later feature goal reaches moves to that
goal instead. Each gap here leaves one of two ways, as `tools/nv/cmd/owners.ts` says: built and its
record deleted, or struck as a stated bound in its module's prose with the reason.

**A test that depends on timing is fixed at its cause, never loosened.** A burst that does more work
than the same changes one by one breaks `rule:programs/less-work-is-taken`, so the index is fixed
and the test's bound stays.

**A gap filed against this goal while it is open becomes a stage before the gate.** The late-init
record arrived during stage 1, and the close found it. The gate stage stays last.

## Stages

### 1. a burst of language server changes parses no more than the same changes one by one

- [x] `data/gaps/nvs-lsp/a-burst-of-changes-parses-more-than-the-same-changes-one-by-one.json`: the
  burst parses and reads no more files than the changes settled one by one.
  - [x] Reproduced in WSL under 16 busy loops: red 22 of 60, with the figures CI read.
  - [x] A forgotten file's parse is forgotten too, and a worker's parse of a file changed during
    its job is filed while the disk still has the text it read (`parse_cache.rs`).
  - [x] A kept result that read a changed file ahead of its reach is noted, and the owner's turn
    checks it against the rows after (`index.rs`, `read_ahead`).
  - [x] Red 0 of 200 under the same load, and the record is deleted.

### 2. a late-init retry prints its tasks' lines in one order under the release soak

- [x] `data/gaps/nvs-cli/a-late-init-retry-prints-its-tasks-in-another-order-once-under-the-soak.json`:
  the case's output is the same on every run, or the record is struck as a stated bound.
  - [x] Read the order the `.nvst` expects, and whether the task scheduler fixes the order of a
    request's two tasks (`rule:` on task order, found with `bun nv brief --where task`).
  - [x] Run the case in a loop under load until the other order shows, or 1,000 runs pass.
  - [x] Fix the cause: the case prints in an order it does not fix, or the scheduler is not
    deterministic where the language promises it is.
  - [x] Delete the record, or strike it in `release_soak.rs`'s module doc with the reason.

### 3. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

The full gate is green at `b157739f7d` over this-method, open-gaps, process-answers and
macos-heap-at-rest, with fixes `730e659fd6`, `c2448bbcaa` and `b157739f7d`.

Stage 2 is done. The late-init case ordered its log lines by two sleeps, 20 ms in the first
call and 5 ms in the second task. Under load the second task's sleep could end after the first's.
No rule fixes the order of two sleeping tasks: the run queue is FIFO, but the slice clock can
preempt a task at any safepoint. The case now orders them with two `Core\Task\Channel<int>(1)`s:
the first call sends on `started` and waits on `reading`, and the second task waits on `started`,
logs, then sends on `reading`. Its expected output is unchanged. It gave the same output 1,000 of
1,000 runs of the debug `nvs` beside 12 busy loops on Windows. The gap record is deleted, and
`bun nv owners --closes open-gaps` is green.

The nightly CI reds of run 49137129601 were on `683af853`: `zero_growth`'s
`a_cancelled_or_limited_request_grows_nothing` and `a_cores_first_request_grows_nothing`, and
`cold_memory`'s `a_first_request_after_an_unload_grows_nothing_on_any_core`. All three are `ok` on
every leg of the "Heap at rest" run 49238523779 on `deb49be254`, so no fix is owed here.

Stage 3 is done. `looper verify` is green at `d53726d898`, with no fix owed.
`bun nv close --goal open-gaps` was red only on the site. Stage 2's test edit moved the tests of
`LateInit` and `lang:classes/lateinit`. Their pages and help were reread and stamped, and both are
recorded `unseen`, because their behaviour did not change. Then close, `bun nv verify --doc` and
`bun nv ci --check` are green. The doc run's only warning is the vendored `parking_lot_core`'s
deprecated `std::u32::MAX`. Nightly run 49137129601 is on `683af853`, which came before the fix above.

### Next

1. Nothing: the goal is reached. Tests that may go red: none expected.

### Backlog

- Nothing else.
