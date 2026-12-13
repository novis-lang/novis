---
looper: 1
title: "every gap record that no feature goal owns is built, or struck as a stated bound"
summary: "Reached when each gap record this goal owns is built and its record deleted, or struck as a stated bound in its module's prose, and bun nv owners --closes open-gaps is green."
context: [tools/nv/cmd/owners.ts, docs/agent/conventions.md]
stages:
  - id: 1
    title: "a burst of language server changes parses no more than the same changes one by one"
    status: open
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

- [ ] `data/gaps/nvs-lsp/a-burst-of-changes-parses-more-than-the-same-changes-one-by-one.json`: the
  burst parses and reads no more files than the changes settled one by one.

### 2. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Nothing is built yet. The one record came from `macos-heap-at-rest`'s stage 2, which read it in
push runs 49118324087 and 49159147153 on `test / linux-x86_64 (tests)`.

### Next

1. Reproduce `changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one`
   (`crates/nvs-lsp/tests/incremental.rs:934`) in a loop under `bun nv linux-test`, and count
   which files the burst parses twice.
2. Fix the index so a refresh during a run reuses what that run parsed, then delete the record.

### Backlog

- Nothing else.
