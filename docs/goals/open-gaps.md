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
    status: open
    context: [crates/nvs-cli/tests/release_soak.rs, tests/conformance/core/late-init-a-failed-init-is-retried-by-the-next-read.nvst]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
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

- [ ] `data/gaps/nvs-cli/a-late-init-retry-prints-its-tasks-in-another-order-once-under-the-soak.json`:
  the case's output is the same on every run, or the record is struck as a stated bound.
  - [ ] Read the order the `.nvst` expects, and whether the task scheduler fixes the order of a
    request's two tasks (`rule:` on task order, found with `bun nv brief --where task`).
  - [ ] Run the case in a loop under load until the other order shows, or 1,000 runs pass.
  - [ ] Fix the cause: the case prints in an order it does not fix, or the scheduler is not
    deterministic where the language promises it is.
  - [ ] Delete the record, or strike it in `release_soak.rs`'s module doc with the reason.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

The full gate is green at `b157739f7d`. It covered this-method, open-gaps, process-answers and
macos-heap-at-rest. It took four runs, and three fixes landed:

- `730e659fd6`: a mark dropped the parse the survey had just made of a disk change, so the file was
  parsed twice. `ParseCache::forget_text` now drops a parse only when it is of the kept text and
  that text's stamp moved. The burst test stayed green 100 of 100 in WSL under 16 busy loops.
- `c2448bbcaa`: `start_cost`'s counted runs remove `NVS_FOOTPRINT_LOG`. The gate's recorder added
  640 allocations, 4.01 per token against a bound of 4.
- `b157739f7d`: `verify`'s `nextTimes` drops a killed binary's recorded time. `zero_growth` and
  `cold_memory` now take minutes, since the growth suites run each kind 200 times, and were killed
  at limits from before that at every run.

Two runs were not test failures. One was killed when the machine ran out of memory beside another
project's release build. One found a stale `target/debug/nvs.exe` that printed `TRACEPARSE`, and a
`cargo build` fixed it.

`bun nv close --goal open-gaps` is red on one thing: the late-init gap record, filed in
`77cbdd8328`, names this goal. It is now stage 2. `verify --doc` and `ci --check` have not run yet.

The nightly CI reds of run 49137129601 were on `683af853`. The "Heap at rest" run 49238523779 on
`deb49be254` is green on all three legs.

### Next

1. Stage 2: the late-init gap, with the checkpoints under it. The case is
   `tests/conformance/core/late-init-a-failed-init-is-retried-by-the-next-read.nvst`, and the soak
   test is `the_release_allocator_serves_the_corpus_while_cores_rest` in
   `crates/nvs-cli/tests/release_soak.rs`.
2. Stage 3: close the goal with `bun nv close --goal open-gaps`, then `bun nv verify --doc` and
   `bun nv ci --check`. The full gate already ran green over everything before stage 2. Tests
   that may go red: the late-init conformance case and `release_soak`, if the fix changes the
   case's output.

### Backlog

- Nothing else.
