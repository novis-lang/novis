---
looper: 1
title: "any run of runtime operations matches a simple model and frees what it took"
summary: "Reached when fuzz targets run random sequences of array, string, object and value operations against a model written in plain Rust, every sequence ends with the live memory it started with, the fixed seeds are clean under Miri, and every failure the searches found is fixed or reported."
context: [docs/rules/testing/a-fuzz-search-gates-nothing.md, docs/agent/user-report.md, crates/nvs-fuzz-checks/src/tests.rs]
stages:
  - id: 1
    title: "a random run of array operations matches a list of keys and values"
    status: open
    context: [crates/nvs-runtime/src/array.rs]
  - id: 2
    title: "a random run of string operations matches a byte vector"
    status: open
    context: [crates/nvs-runtime/src/string.rs]
  - id: 3
    title: "a random run of object and value operations matches a model of owners"
    status: open
    context: [crates/nvs-runtime/src/object.rs, crates/nvs-runtime/src/value.rs]
  - id: 4
    title: "the seeds are clean under Miri, the searches are run, and every failure is fixed or reported"
    status: open
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: arrays
    stage: 1
    name: "every seed's array operations match the model in order, keys and next key, and free everything"
    run: [cargo, test, --lib, runtime_ops]
    tests: [runtime_ops_arrays_match_the_model, runtime_ops_arrays_free_everything]
    timeout: 1800
  - id: strings
    stage: 2
    name: "every seed's string operations match the model in bytes and cached counts, and free everything"
    run: [cargo, test, --lib, runtime_ops]
    tests: [runtime_ops_strings_match_the_model, runtime_ops_strings_free_everything]
    timeout: 1800
  - id: objects
    stage: 3
    name: "every seed's object and value operations run each destructor once, at the model's time, and free everything"
    run: [cargo, test, --lib, runtime_ops]
    tests: [runtime_ops_objects_match_the_model, runtime_ops_objects_free_everything]
    timeout: 1800
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, runtime-operations-agree]
    timeout: 900
---

# any run of runtime operations matches a simple model and frees what it took

## Why

`nvs-runtime` and `nvs-stdlib` have about 2,500 uses of `unsafe`. The most are in
`crates/nvs-runtime/src/object.rs` (239), `string.rs` (107) and `array.rs` (99). Reference counts, shared
and immortal arrays, values changed in place and the index of an array all meet there.

Each operation has unit tests. No test runs a long random sequence of them, and no test compares an array
with a simple model. The one check of that kind compares a string's cached count with a fresh scan
(`crates/nvs-runtime/src/string.rs:4394`). A mistake that needs four operations in one order is therefore
found only when a program meets it.

`generated-programs-agree` reaches the same code through the compiler. This goal reaches it directly. One
input costs microseconds and not two compiles, so a search tries far more sequences.

## Standing decisions

**A security hole stays out of the tree.** Undefined behaviour that safe Rust or a safe program can reach
is one ([SECURITY.md](../../SECURITY.md) § *What counts as a vulnerability*). It is handled as
[user-report.md](../agent/user-report.md) § *A security item* says. Its input, its cause and its CVSS
vector go under `.agent-tmp/reports/<neutral-slug>/`. They never go into a commit, a seed, a test or
this file.

- The session files it with `looper decision ask --parked`. The text has the slug, the score and two
  options: fix it in the open now, or hold the fix for a private advisory.
- The session recommends the open fix only where a program's own source is the one way to reach the
  hole. It then goes on with other items.
- `### State` says how many reports are open, and nothing about them. The goal may close with one
  open. Nobody runs `looper clean` while one is.

**A sequence of operations is the proof.** A finding is the shortest sequence that breaks the model or
stops the sanitizer, its cause, and the fix. No session goes further with it.

**Only safe types.** `nvs-fuzz-checks` forbids `unsafe`, and it stays so. The checks use `NvsArray`,
`NvsStr`, `NvsObj` and `OwnedValue`, whose safe methods must hold for any order of calls. The raw entry
points that compiled code calls are reached by `generated-programs-agree`.

**A missing safe method is a finding about the API.** Where an operation exists only as a raw entry, the
session does not add a wrapper for the check. It writes the entry into `### Backlog`.

**The model is the simplest thing that is right.** An array is a `Vec` of keys and values with a next
key. A string is a `Vec<u8>`. An object graph is a map from a number to its owners. A model with an
optimisation of its own could share the runtime's mistake.

**Every sequence ends with a count.** The check drops everything it made and reads the live bytes from the
runtime's own balance. The result equals the value at the start.

**The targets join `--all`.** An input is cheap, so none of them is run by hand only.

**Three searches each, then the stage ends.** Stage 4 runs each target for one hour, three times. It
fixes or reports every failure, and then it ends (`rule:testing/a-fuzz-search-gates-nothing`).

**Miri is run by hand.** The seeds run under it once, in WSL, in stage 4. A CI job would add a Miri build
of every crate that `nvs-fuzz-checks` uses.

**It needs the sanitizer build.** `bun test tools/nv/test/fuzz-targets.test.ts` proves that the fuzz
workspace enables `nvs-runtime/sanitizer`, which `generated-programs-agree` adds. Without it a use after
free stays hidden.

**Lanes.** Stages 1, 2 and 3 each write a file of their own, and share only the list of targets.

## Stages

### 1. a random run of array operations matches a list of keys and values

- [ ] `crates/nvs-fuzz-checks/src/runtime_ops/mod.rs:1`: the loop that draws operations over a few live
  variables, with the shared reader of `crates/nvs-fuzz-checks/src/programs/mod.rs`. It also has the
  balance at the start and the end.
- [ ] `crates/nvs-fuzz-checks/src/runtime_ops/arrays.rs:1`: `new`, `get`, `set`, `append`, unset, nested writes
  through a path, copies that share, spreads, slices, iteration with a change during it, and a lent array
  (`crates/nvs-runtime/src/array.rs:2031`, `:2152`, `:2249`, `:2421`, `:3942`).
- [ ] The keys include the largest and smallest `int`, number-like strings, empty strings and long strings
  with one hash bucket.
- [ ] The index built at a repeated search (`crates/nvs-runtime/src/array/value_index.rs:75`) and the
  immortal constants (`crates/nvs-runtime/src/array/constants.rs:56`) take part. An index must never
  answer for an array that has changed.
- [ ] `fuzz/fuzz_targets/runtime_arrays.rs:1`, its `[[bin]]`, its seeds under `fuzz/seeds/runtime_arrays/`, its
  row in `crates/nvs-fuzz-checks/src/tests.rs:10`, and the two tests.

### 2. a random run of string operations matches a byte vector

- [ ] `crates/nvs-fuzz-checks/src/runtime_ops/strings.rs:1`: creation, append in place and shared, slices that
  share an allocation, `StrWriter` and `StrPart`, and the cached counts
  (`crates/nvs-runtime/src/string.rs:966`, `:1902`, `:2441`).
- [ ] Lengths around each size class of the allocator and around the inline limit are drawn often.
- [ ] `fuzz/fuzz_targets/runtime_strings.rs:1`, its `[[bin]]`, its seeds, its row in
  `crates/nvs-fuzz-checks/src/tests.rs:10`, and the two tests.

### 3. a random run of object and value operations matches a model of owners

- [ ] `crates/nvs-fuzz-checks/src/runtime_ops/objects.rs:1`: objects of three fixed classes, property reads,
  writes and moves, clones, revoked objects, weak references, cycles, and destructors that change the
  graph (`crates/nvs-runtime/src/object.rs:5095`, `crates/nvs-runtime/src/revoke.rs:146`).
- [ ] The same file: `OwnedValue` made, cloned, moved into an array or object and dropped in any order
  (`crates/nvs-runtime/src/value.rs:1119`).
- [ ] Each destructor runs once, and at the time the model names.
- [ ] `fuzz/fuzz_targets/runtime_objects.rs:1`, its `[[bin]]`, its seeds, its row in
  `crates/nvs-fuzz-checks/src/tests.rs:10`, and the two tests.

### 4. the seeds are clean under Miri, the searches are run, and every failure is fixed or reported

- [ ] The tests named `runtime_ops` run once under Miri in WSL, with the flags of the `miri-units` job
  (`.github/workflows/ci.yml:1790`). Every report has a cause and a fix.
- [ ] Each of the three targets runs for 3600 seconds three times, one target after another.
- [ ] Each failure is cut down, grouped by cause, and fixed or reported. Its shortest sequence becomes a seed,
  unless it is reported.
- [ ] Each fixed cause gets one search for the same mistake, by an `Explore` subagent that is given the
  pattern.
- [ ] `docs/rules/testing/a-fuzz-search-gates-nothing.md:1` says what the three targets check.
- [ ] A fix that changes what a program prints has its `website/src/data/changes.json` entry. The goal moves
  no other feature.

### 5. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Nothing is built. The anchors were read on 2026-12-19 at `d2fae7dec2`. No report is open.

### Next

- [ ] Stage 1: the operation loop and the array model, beside `crates/nvs-fuzz-checks/src/in_place.rs:94`.
- [ ] Stage 1: the safe array methods the loop calls, `crates/nvs-runtime/src/array.rs:2031`.

### Backlog

Nothing.
