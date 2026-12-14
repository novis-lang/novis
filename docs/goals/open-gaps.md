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
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: owners
    stage: 2
    name: "no gap record names this goal"
    run: [bun, nv, owners, --closes, open-gaps]
    timeout: 600
  - id: close
    stage: 2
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

### 2. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. The burst test was red 22 of 60 in WSL under 16 busy shell loops
(`.agent-tmp/burst-loop.sh <runs> <load>`, after one `bun nv linux-test --test incremental
changes_during_a_run`). Two causes, both fixed:

- A refresh forgot a file's text but kept its parse. A worker's parse of the new text was then not
  filed, and each later job parsed it again. `ParseCache::forget_text` and `ParseCache::file` in
  `crates/nvs-lsp/src/parse_cache.rs` fix that.
- A job sent before a change read the changed file after it. `SymbolIndex::keep_green` dropped the
  whole result, and the entry was checked twice. It now keeps the result and notes the rows it read
  in `SymbolIndex::read_ahead`. `reach_moved` queues the entry whole only when those are not the rows
  after.

After both, the test was red 0 of 200 under the same load. The record is deleted. The nightly CI
reds that the run named (run 49137129601, `zero_growth` and `cold_memory`) were on `683af853`, 46
commits back. The "Heap at rest" run 49238523779 on `deb49be254` is green on all three legs, so they
need no work.

### Next

1. Stage 2: the goal's close. Run the build, clippy, this test by name, and `bun nv close --goal
   open-gaps`, and fix each red it names. Tests that may go red: the other `keep_green` cases in
   `crates/nvs-lsp/tests/incremental.rs`, such as `an_in_flight_result_whose_reads_did_not_move_is_kept`,
   and the zero-growth cases in `crates/nvs-lsp/tests/lsp_zero_growth.rs`, if `read_ahead` is not
   empty at rest.

### Backlog

- Nothing else.
