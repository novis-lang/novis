---
looper: 1
title: "any run of runtime operations matches a simple model and frees what it took"
summary: "Reached when fuzz targets run random sequences of array, string, object and value operations against a model written in plain Rust, every sequence ends with the live memory it started with, the fixed seeds are clean under Miri, and every failure the searches found is fixed."
context: [docs/rules/testing/a-fuzz-search-gates-nothing.md, docs/rules/security/a-security-fix-carries-a-cvss-4-0-vector.md, crates/nvs-fuzz-checks/src/tests.rs]
stages:
  - id: 1
    title: "a random run of array operations matches a list of keys and values"
    status: done
    context: [crates/nvs-runtime/src/array.rs]
  - id: 2
    title: "a random run of string operations matches a byte vector"
    status: done
    context: [crates/nvs-runtime/src/string.rs]
  - id: 3
    title: "a random run of object and value operations matches a model of owners"
    status: done
    context: [crates/nvs-runtime/src/object.rs, crates/nvs-runtime/src/value.rs]
  - id: 4
    title: "the seeds are clean under Miri, the searches are run, and every failure is fixed"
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

**A security hole is fixed in the open.** Undefined behaviour that safe Rust or a safe program can reach
is one ([SECURITY.md](../../SECURITY.md) § *What counts as a vulnerability*). Novis is Pre-Alpha, and the
user decided that a public fix is no problem. So every hole this goal finds is fixed like a bug, and the
private handling in [user-report.md](../agent/user-report.md) § *A security item* does not apply to it.

- The session that confirms a hole fixes its cause before it takes another item. The fix and its test are
  one commit.
- The fix has a `website/src/data/changes.json` entry with `security: true` and its CVSS 4.0 vector
  (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). The user publishes the advisory from it.
- A hole whose fix does not fit the session is the first item of `### Next`. The goal is not reached while
  one is open.
- No hole waits for the user, and nobody asks a decision about its disclosure.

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
fixes every failure, and then it ends (`rule:testing/a-fuzz-search-gates-nothing`).

**Miri is run by hand.** The seeds run under it once, in WSL, in stage 4. A CI job would add a Miri build
of every crate that `nvs-fuzz-checks` uses.

**It needs the sanitizer build.** `bun test tools/nv/test/fuzz-targets.test.ts` proves that the fuzz
workspace enables `nvs-runtime/sanitizer`, which `generated-programs-agree` adds. Without it a use after
free stays hidden.

**Lanes.** Stages 1, 2 and 3 each write a file of their own, and share only the list of targets.

## Stages

### 1. a random run of array operations matches a list of keys and values

- [x] `crates/nvs-fuzz-checks/src/runtime_ops/mod.rs:1`: the loop that draws operations over a few live
  variables, with the shared reader of `crates/nvs-fuzz-checks/src/programs/mod.rs`. It also has the
  balance at the start and the end.
- [x] `crates/nvs-fuzz-checks/src/runtime_ops/arrays.rs:1`: `new`, `get`, `set`, `append`, unset, nested writes
  through a path, copies that share, spreads, slices, iteration with a change during it, and a lent array
  (`crates/nvs-runtime/src/array.rs:2031`, `:2152`, `:2249`, `:2421`, `:3942`).
- [x] The keys include the largest and smallest `int`, number-like strings, empty strings and long strings
  with one hash bucket.
- [x] The index built at a repeated search (`crates/nvs-runtime/src/array/value_index.rs:75`) and the
  immortal constants (`crates/nvs-runtime/src/array/constants.rs:56`) take part. An index must never
  answer for an array that has changed.
- [x] `fuzz/fuzz_targets/runtime_arrays.rs:1`, its `[[bin]]`, its seeds under `fuzz/seeds/runtime_arrays/`, its
  row in `crates/nvs-fuzz-checks/src/tests.rs:10`, and the two tests.

### 2. a random run of string operations matches a byte vector

- [x] `crates/nvs-fuzz-checks/src/runtime_ops/strings.rs:1`: creation, append in place and shared, slices that
  share an allocation, `StrWriter` and `StrPart`, and the cached counts
  (`crates/nvs-runtime/src/string.rs:966`, `:1902`, `:2441`).
- [x] Lengths around each size class of the allocator and around the inline limit are drawn often.
- [x] `fuzz/fuzz_targets/runtime_strings.rs:1`, its `[[bin]]`, its seeds, its row in
  `crates/nvs-fuzz-checks/src/tests.rs:10`, and the two tests.

### 3. a random run of object and value operations matches a model of owners

- [x] `crates/nvs-fuzz-checks/src/runtime_ops/objects.rs:1`: objects of three fixed classes, property reads,
  writes and moves, clones, revoked objects, weak references, cycles, and destructors that change the
  graph (`crates/nvs-runtime/src/object.rs:5095`, `crates/nvs-runtime/src/revoke.rs:146`).
- [x] The same file: `OwnedValue` made, cloned, moved into an array or object and dropped in any order
  (`crates/nvs-runtime/src/value.rs:1119`).
- [x] Each destructor runs once, and at the time the model names.
- [x] `fuzz/fuzz_targets/runtime_objects.rs:1`, its `[[bin]]`, its seeds, its row in
  `crates/nvs-fuzz-checks/src/tests.rs:10`, and the two tests.

### 4. the seeds are clean under Miri, the searches are run, and every failure is fixed

- [ ] The tests named `runtime_ops` run once under Miri in WSL, with the flags of the `miri-units` job
  (`.github/workflows/ci.yml:1790`). Every report has a cause and a fix.
- [ ] Each of the three targets runs for 3600 seconds three times, one target after another.
- [ ] Each failure is cut down, grouped by cause, and fixed. Its shortest sequence becomes a seed.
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

Stages 1, 2 and 3 are built. The two tests of stage 3 pass with the seeds, and clippy is clean. No search has run on
any target yet, and the fuzz workspace itself was not built: stage 4 does both.

Stage 3 found two failures, and both have a seed under `fuzz/seeds/runtime_objects/`:

1. `a living object was collected` was a mistake in the check. A refused graph copy leaves cycles of its own copies,
   which the collector frees later. The model now knows about them.
2. The bytes left behind were a leak in the runtime. A cycle through an array with several owners was never freed,
   even at the end of its request. `reclaim` (`crates/nvs-runtime/src/object.rs:4693`) now counts the owners of a
   shared array. It has its `security: true` entry, for the advisory.

Novis has no destructors and no weak references (`rule:classes/no-destructors`). So the stage's destructors are the
`free` hooks of a class, a hook that drops a filed value is the one that changes the graph, and weak references are
left out. A clone is `copy_graph_to`, because no safe method clones an object.

The entry of the grapheme fix is in `website/src/data/changes.json`, and `bun nv site --check changes` and
`--check stale` are green.

The red nightly job, `proofs / macos-aarch64`, ran on `7d05d59a4c`, which is older than its fix, `7925f9ec9c`. The
fix is not pushed yet, so only a nightly after the push can show it green.

Expected red: nothing known. The wider suites have not run since `reclaim` changed.

### Next

- [ ] Stage 4: `crates/nvs-runtime/src/object.rs:4693`, one `Explore` search for the mistake of the leak: a walk that
  frees or counts what an array has, and skips an array with a count above one.
- [ ] Stage 4: `.github/workflows/ci.yml:1790`, the flags of `miri-units`. Run the `runtime_ops` tests once under Miri
  in WSL with them.
- [ ] Stage 4: `fuzz/Cargo.toml:203`, build the fuzz workspace. Then run `runtime_arrays`, `runtime_strings` and
  `runtime_objects` for 3600 seconds three times each, one target after another, in the background.
- [ ] Stage 4: `docs/rules/testing/a-fuzz-search-gates-nothing.md:1` says what the three targets check.
- [ ] Stage 5: `website/src/data/changes.json:3`: the newcomer review of the three new entries, with
  `bun nv site --check review`.

### Backlog

- No safe method makes an object, takes a second reference to one or clones one. `NvsObj::new`
  (`crates/nvs-runtime/src/object.rs:5133`), `OwnedValue::retained`, `OwnedValue::from_raw` and `nvs_object_clone`
  are unsafe or raw. `runtime_objects` makes objects with `InputValues::object`, keeps each in a one-entry array, and
  copies with `copy_graph_to`. It never calls `NvsObj`'s own methods.
- The memberships of a revocable object in a collection (`crates/nvs-runtime/src/revoke.rs:200`) are not in
  `runtime_objects`. They need a class with collection hooks.
- The joins that read a `StrPart` have no safe method. `nvs_str_concat_parts` and `nvs_str_append_parts`
  (`crates/nvs-runtime/src/string.rs:2674`) are raw entries, and so are `nvs_str_concat` and `nvs_str_concat_n`.
  `runtime_strings` checks only the packing of a part and `IntPlaceholder::write`.
- `StrWriter::push` (`crates/nvs-runtime/src/string.rs:1923`) says a refused writer writes no more. A later piece that
  fits is still written, so the string is no prefix. The request is already over then. Read in the code, not run.
- A spread has no safe method. `nvs_array_spread` and `nvs_array_spread_owned`
  (`crates/nvs-runtime/src/array.rs:4220`) are raw entries, so `runtime_arrays` makes the writes a spread is defined
  as and never calls them.
- After a build, `cargo test --lib --no-run` prints the test binary of `nvs-fuzz-checks`. Running that binary with
  `runtime_ops` takes 7 seconds, where the whole command also starts every other crate's.
- `crates/nvs-types/src/expr/calls.rs:1881`: a `string` passed by name to a method-reference parameter skips the
  refusal a positional one gets. It is a missing diagnostic and no memory error. Read in the code, not run.
- `in_place` never passed 3 bytes in its old searches. It has the same fix as `programs`, and no search has run
  since. `bun nv fuzz in_place` runs one.
- `$this->rows = Core\Arr::append($this->rows, $row)` copies `rows` when `$row` is an array or an object, because
  the release of the argument list may run a `finally`. `$this->rows[] = $row` does not copy.
