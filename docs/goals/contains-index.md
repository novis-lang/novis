---
looper: 1
title: "Core\\Arr::contains finds a value in one lookup"
summary: "Reached when a second Core\\Arr::contains or keyOf over an unchanged array of 8 or more entries builds a value index and every later search compares one entry, every write but an append drops it, a class constant array and an all-constant literal are built once per worker with their index, contains over keys or values is compiled as hasKey or as the array itself, and the members have their cards, proofs and pages."
context: [crates/nvs-runtime/src/array.rs, crates/nvs-stdlib/src/arr.rs, crates/nvs-runtime/src/identity.rs, docs/rules/types/arrays.md]
stages:
  - id: 1
    title: "the rules say a searched array keeps a value index and a constant array is built once"
    status: done
    context: [docs/rules/types/a-replaced-value-is-changed-in-place.md, docs/rules/classes/a-constant-value-is-folded-when-the-program-compiles.md, docs/rules/expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named.md, docs/rules/programs/memory-priority.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "a second search of an unchanged array builds its value index"
    status: done
    context: [crates/nvs-stdlib/src/identity_store.rs]
  - id: 3
    title: "a constant array is built once per worker, with its index"
    status: done
    context: [crates/nvs-ir/src/lower/expr.rs, crates/nvs-ir/src/lower/call.rs, crates/nvs-ir/src/ir.rs, crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/object.rs]
  - id: 4
    title: "contains over keys or values is compiled as hasKey or as the array itself"
    status: open
    context: [crates/nvs-ir/src/forms.rs, docs/rules/expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named.md, tests/conformance/forms/calls/]
  - id: 5
    title: the feature proofs, the help and the website
    status: open
    context: [docs/agent/testing.md, docs/agent/prose.md, docs/examples/core/Arr/contains/, docs/examples/core/Arr/keyOf/, benches/members/core/Arr/, website/src/data/changes.json]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: value-index
    stage: 2
    name: "a first search builds nothing, a second builds the index, a later one compares one entry, an append keeps the index and every other write drops it"
    run: [cargo, test, --lib, value_index]
    tests: [a_first_search_builds_no_index, a_second_search_builds_the_index, a_search_after_the_index_compares_one_entry, an_append_keeps_the_index, every_other_write_drops_the_index, an_array_under_eight_entries_is_never_indexed, an_array_that_may_hold_an_array_is_never_indexed, an_index_the_request_cannot_afford_leaves_a_scan, only_the_write_accessor_borrows_the_table_for_writing]
    timeout: 1800
  - id: same-answers
    stage: 2
    name: "Core\\Arr::contains and keyOf give the same answers with the index as without it, after every kind of write"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/arr-contains-gives-the-same-answer-after-every-kind-of-write.nvst]
    timeout: 1800
  - id: constant-arrays
    stage: 3
    name: "a constant array read twice is one array, and a copy that is changed leaves the constant as it was"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/a-constant-array-is-built-once-and-a-changed-copy-is-separate.nvst]
    timeout: 1800
  - id: forms
    stage: 4
    name: "every cheaper-form row, the two contains rows among them, has its cases and they pass"
    run: [bun, nv, suite, tests/conformance/forms/]
    timeout: 1800
  - id: proofs
    stage: 5
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, contains-index]
    timeout: 600
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, contains-index]
    timeout: 900
---

# Core\Arr::contains finds a value in one lookup

## Why

Agents writing Novis reach for `Core\Arr::contains` to test whether a value is in a list, and the
same check written as `isset($set[$x])` over a keyed array is often many times faster. Measured on the
release `nvs` (2026-11-30), per lookup, half hits and half misses, string values:

| Entries | `contains` | `isset` | Gain |
|---|---|---|---|
| 3 | 39 ns | 26 ns | 1.5x |
| 8 | 50 ns | 21 ns | 2.4x |
| 32 | 173 ns | 22 ns | 8x |
| 256 | 768 ns | 14 ns | 53x |
| 4096 | 17.7 µs | 28 ns | 630x |

The slowdown is not only in loops: a function that checks one list is called again and again by the
requests that reach it. The call a programmer reaches for first must be the fastest one, so `contains`
itself becomes the lookup, and no warning asks for an edit.

A class constant array and an inline literal of constants are rebuilt on every read today (one
`ArrayNew` per read: `crates/nvs-ir/src/lower/call.rs:814`, `crates/nvs-ir/src/lower/expr.rs:7489`).
`Core\Arr::count(self::X)` measured 119 ns against 7 ns over a local. That costs every program that reads
a constant array, and it would throw away an index built over one.

## Standing decisions

The user's calls (2026-11-30), not to be reopened:

- **`Core\Arr::contains` becomes fast by itself, with no warning.** A warning on every `contains` was
  declined: under 8 entries `isset` gains 1.5x or less, and the compiler cannot see a list's size.
- **The index is built at the second search, never the first.** The first search of an array reads its
  entries, as today. A second search of the same unchanged array builds the index and looks the value
  up. Every later search until a write is one lookup. Building costs several times one scan (measured
  10x with `fillKeys`), so building at the first search would make every single check slower. The rule
  is deterministic: the same program with the same input does the same work. The reference card states
  it.
- **A class constant array, and an inline array literal whose entries are all constants, are built once
  per worker** when the program loads, with their index where they have 8 or more entries. A read then
  costs a reference count. Copy-on-write keeps them read-only, so a program cannot tell.

The session's calls, each with its fallback:

- **The threshold is 8 entries**, where the measured gain first passes 2x
  (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`'s bar). It is a constant
  in `crates/nvs-runtime/src/array.rs`, not a setting.
- **The index is the same equality as `contains`.** It hashes with `nvs_runtime::value_hash` and confirms
  with `value_identical` (`crates/nvs-runtime/src/identity.rs:163`, `:334`), so `1` finds `1.0` as
  today. Its seed is drawn per core, as `crates/nvs-stdlib/src/identity_store.rs:190`'s is, because a
  request chooses the values. It maps each value to its first slot, so `keyOf` returns the first match
  as it does today. A value identical to nothing (`NaN`) is not entered.
- **Only an array of values that cannot change in place is indexed.** The table's tag word
  (`Table::written`, `crates/nvs-runtime/src/array.rs:269`) decides it: an array that may hold an array,
  or that a nested write reached (`WRITTEN_UNKNOWN`, `crates/nvs-runtime/src/array.rs:762`), is scanned
  as today. An inner array changed in place would otherwise leave the outer index wrong. Objects compare
  by identity, and a value class's instance cannot change, so both are indexed.
- **One accessor hands out the table for writing, and it drops the index.** Every writer of
  `crates/nvs-runtime/src/array.rs` goes through it, and a test reads the file and fails on any other
  `borrow_mut` of the table. An append adds its value to the index instead of dropping it, so a loop that
  appends what it has not seen yet stays linear. A copy made by `make_unique`
  (`crates/nvs-runtime/src/array.rs:2923`) starts with no index. If the one-accessor shape cannot hold
  for a writer, that writer drops the index itself and the test names it.
- **The index lives beside the table in the header** (`crates/nvs-runtime/src/array.rs:1750`), as an
  optional pointer and a "searched once" bit. Only an array that is searched twice pays for it.
- **What it spends:** per indexed array, one slot number and one hash per entry (about 12 to 16 bytes),
  charged to the request that built it and freed with the array. Per array, one pointer in the header.
  Per write, one test of that pointer. Where the request cannot afford the index, the search scans, as
  today, and nothing fails. Per worker, each constant array of the program and its index, for the
  program's lifetime: sized by the program, never by traffic.
- **Constant arrays are owned by the program version they belong to.** A reload builds the new version's
  set and frees the old one when its last request ends, as the empty-array singleton's thread-local
  reference shows (`crates/nvs-runtime/src/array.rs:3259`). Nothing is built on first use on the request
  path. If a worker-load hook does not exist for this, stage 3 adds one at program load, never a lazy
  build.
- **Two cheaper-form rows, compiled silently:** `Core\Arr::contains(Core\Arr::keys(m), k)` as
  `Core\Arr::hasKey(m, k)` where `k`'s static type is `string` (keys are strings, so an `int` needle
  stays as written), and `Core\Arr::contains(Core\Arr::values(m), v)` as `Core\Arr::contains(m, v)`,
  always. Each skips building an array of every key or value.
- **Only `contains` and `keyOf` use the index.** `difference`, `intersection` and `unique` keep their
  own per-call sets.
- **Where it is written:** a new fragment `docs/rules/types/a-searched-array-keeps-a-value-index.md`, the
  constant arrays in `rule:classes/a-constant-value-is-folded-when-the-program-compiles`, and the two rows
  plus a Declined entry for the warning in the cheaper-forms rule.

- **A constant array is per core, read through the context.** An array's count, table and search state
  are `Cell`s and its index uses the core's seed, so one shared process-wide array is not possible
  without making arrays immortal, which every array retain would then pay for. Each core builds the
  version's set when it takes the version: a server core in its per-core table fill, a command-line run
  as it arms its one context, which is its program's load. Compiled code reads slot `n` through
  `nvs_array_constant(ctx, n)`: one call and one reference count. Fallback: if the serve hook cannot
  reach the unit's recipes, arming builds the set on the core's first context of the version, before
  any user code runs.

- **The IR carries a constant array's recipe, and codegen numbers the slots.** A slot number in the
  IR would move when another file adds a constant, and a reused file's stub has no instructions to
  renumber. So the slot is a recorded read keyed by the recipe's digest, as a static's slot is, and
  a function whose slot moved is emitted again. Fallback: a stub whose slot moved makes the compile
  lower the whole program, the existing path for a read that no longer holds.

**Lanes:** stages 2 and 3 share `crates/nvs-runtime/src/array.rs` and run in order. Stage 4 touches only
`crates/nvs-ir/src/forms.rs` and its cases, so it may run as a side lane after stage 1.

## Stages

### 1. the rules say a searched array keeps a value index and a constant array is built once

- [x] A new fragment `docs/rules/types/a-searched-array-keeps-a-value-index.md:1`: the second-search rule,
  the 8-entry threshold, the equality, which arrays are indexed, the write accessor, append, the request
  charge and its fallback, what it spends, and a Declined list: a warning on `contains`, building at the
  first search, an index on every array, a `Core\Set` class programs must choose. Its
  `docs/ground-rules.md` line, and `bun nv rules --check` green.
- [x] `docs/rules/classes/a-constant-value-is-folded-when-the-program-compiles.md:1` says a constant
  array, and an all-constant literal, is built once per worker when the program loads, and is read for a
  reference count. Its `docs/ground-rules.md:169` line agrees.
- [x] `docs/rules/expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named.md:30` gets the two
  rows, and its Declined list at `:161` gets "a warning on `Core\Arr::contains`" with the table above.

### 2. a second search of an unchanged array builds its value index

**Split:** one session; every file is in the goal's `context`.

- [x] The write accessor and the index pointer in the header at `crates/nvs-runtime/src/array.rs:1750`;
  every `table.borrow_mut()` in the file goes through the accessor.
- [x] `NvsArray::find_value` in `crates/nvs-runtime/src/array.rs`: scan on the first search, build on the
  second, look up after; append at `crates/nvs-runtime/src/array.rs:2255` adds to the index.
- [x] `slot_of` at `crates/nvs-stdlib/src/arr.rs:6971` calls it, so `contains` (`:5961`) and `keyOf`
  (`:5980`) use the index.
- [x] The `value_index` module's tests the check `value-index` names. They count the entries a search
  compares, never a time (`rule:programs/less-work-is-taken`).
- [x] The conformance case the check `same-answers` names: every write kind (set, unset, append, sort,
  a nested write, `foreach` by reference, a copy then a write) followed by `contains` and `keyOf`, on an
  array of 8 or more entries searched twice before the write.

### 3. a constant array is built once per worker, with its index

- [x] The per-worker table of the program's constant arrays, built at program load beside the empty
  singleton at `crates/nvs-runtime/src/array.rs:3259`, with its index for 8 or more entries.
  - [x] `ConstantArrays` in `crates/nvs-runtime/src/array/constants.rs`: built per core from the
    recipes, every array of 8 or more entries indexed at every depth, counted against the process.
  - [x] `Ctx::install_constant_arrays` and `nvs_array_constant(ctx, slot)`, with four unit tests.
  - [x] A server core builds the set when it takes a version: `mounts::Slot::read`
    (`crates/nvs-cli/src/serve/mounts.rs`) calls `Compiled::take_on_this_core`, which boot and each
    swap's refresh both reach.
  - [x] A child context running the same code is armed on its own core from
    `ctx.constant_recipes()`: `method_isolate`, `Seed::build_method` and the socket's child. A task
    (`Ctx::child`) runs on its request's core and shares the request's set.
- [x] The class constant read at `crates/nvs-ir/src/lower/expr.rs:503` and `crates/nvs-ir/src/lower/call.rs:814`,
  and the all-constant literal at `crates/nvs-ir/src/lower/expr.rs:7489`, read that table instead of
  emitting `ArrayNew`; `crates/nvs-codegen/src/emit.rs:5074` keeps `ArrayNew` for every other literal.
  The doc on `Helper::ClassConstant` at `crates/nvs-ir/src/ir.rs:2923` says what a constant array costs.
  - [x] The slot table is `nvs_codegen::constants::ConstantSlots`, built from
    `Function::constant_arrays()` (a stub carries its recipes in `Stub::constant_arrays`).
  - [x] `InstKind::ConstArray { recipe }`, emitted by `emit_const_arg` and by
    `Lowering::constant_literal` where a constant array was `ArrayNew`.
  - [x] Codegen calls `nvs_array_constant(ctx_p, slot)` with a plain two-argument signature; the
    unit keeps `constant_arrays` beside `statics` on both paths, and `Unit::install_in` arms it.
  - [x] Under per-file placement a slot is a recorded read, `pieces::Read::ConstArray { key, slot }`,
    as a static's slot is, and the per-file cache stores it (tag 6).
  - [x] The four conformance cases this made red pass: a task now shares its request's set, and
    a nested `inout` foreach gives every enclosing subject a header phi.
- [x] The conformance case the check `constant-arrays` names, and a bench under `benches/members/` that
  reads a constant array in a loop with `// bench: allocations 0`
  (`benches/members/lang/classes/constants-and-class.nvs`).

### 4. contains over keys or values is compiled as hasKey or as the array itself

- [ ] The two rows in `ROWS` at `crates/nvs-ir/src/forms.rs:216`, emitted by the lowering.
- [ ] Their cases under `tests/conformance/forms/calls/`: each row where it holds, and the `int` needle
  where the `keys` row does not, as `every_form_row_has_its_cases` counts them.

### 5. the feature proofs, the help and the website

- [ ] The reference cards of `contains` (`crates/nvs-stdlib/src/arr.rs:1124`) and `keyOf` (`:1144`) state
  the rule in plain words: the first search reads the entries, and later searches of the same unchanged
  array find the value in one step.
- [ ] `docs/examples/core/Arr/contains/about.md:1` and `docs/examples/core/Arr/keyOf/about.md:1` are
  rewritten to say so. `benches/members/core/Arr/contains.scale.nvs:1` gets the growth it now has.
- [ ] An `Explore` subagent lists every website page and `about.md` that tells a reader to build a keyed
  array for lookups, or that calls `contains` again and again on one list. Each is reread.
- [ ] `website/src/data/changes.json` entries: changed `Core\Arr::contains`, changed `Core\Arr::keyOf`,
  and changed class constants. `bun nv site --check stale changes review` green.
- [ ] `bun nv proofs --owed --goal contains-index` names nothing.

### 6. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done. `looper check --name constant-arrays` is green over all 1335
conformance cases. The value index is `crates/nvs-runtime/src/array/value_index.rs`, and the
per-core constant arrays are `crates/nvs-runtime/src/array/constants.rs`, read through
`InstKind::ConstArray`. `rule:types/a-searched-array-keeps-a-value-index` is `shipped`.

Stage 3's last session fixed the four red cases with two causes:

- `Ctx::child` (`crates/nvs-runtime/src/ctx/isolate.rs`) did not copy `constant_arrays`, so a task
  read every slot as `[]`. A task now shares its request's set. Test:
  `a_task_reads_its_requests_constant_arrays`.
- A nested `foreach (… as inout $v)` gave only its own subject a header phi. Its write-through also
  re-points every enclosing subject, so the next inner iteration wrote into the consumed array: a
  double release at teardown, and an in-place write into an array a copy still shared. This bug
  was on HEAD before this goal. `lower_foreach` (`crates/nvs-ir/src/lower/control.rs`) now seeds
  the chain. The case `array/a-foreach-by-reference-writes-through-to-its-array.nvst` pins two
  and three levels with a copy kept.

The bench is `benches/members/lang/classes/constants-and-class.nvs`. It reads an 8-entry class
constant and searches it each round. `nvs run --count` at 1024 and 2048 rounds gives 0 allocations,
0 bytes and 1 call per round. Its old `::class` figure is gone, because a feature has one bench.
`bun nv scaling --budget` could not run here, because Docker is down for `samba-ad`.

### Next

Stage 4, a side lane that touches only `crates/nvs-ir/src/forms.rs` and its cases.

1. The two rows in `ROWS` (`crates/nvs-ir/src/forms.rs:216`, the table ends at `:410`):
   `Core\Arr::contains(Core\Arr::keys(m), k)` as `Core\Arr::hasKey(m, k)` where `k`'s static type
   is `string`, and `Core\Arr::contains(Core\Arr::values(m), v)` as `Core\Arr::contains(m, v)`.
   Emit both in the lowering, where the other call rows are emitted. Read an existing call row
   first, such as `no-try-parse` just above `:213`.
2. Their cases under `tests/conformance/forms/calls/`: each row where it holds, and an `int` needle
   where the `keys` row does not, as `every_form_row_has_its_cases`
   (`crates/nvs-ir/src/lower/tests.rs:6858`) counts them. Run that test once by name.
3. `looper check --name forms` must be green, then set stage 4 done.

Then stage 5: the cards, `about.md` pages, the `contains.scale.nvs` growth, `changes.json` and the
perf proofs. `bun nv proofs --owed --goal contains-index` lists 66 features, most of them `Core\Arr`
perf records the reached `arr.rs` moved.

Tests expected to go red: the bench guard of `benches/members/core/Arr/contains.scale.nvs`, whose
growth stage 5 rewrites, and the perf record of `lang:classes/constants-and-class`, whose bench now
measures a different operation.

### Backlog

- The swept nightly CI reds tested 9967a08c26, which is 359 commits old. All six are fixed on HEAD:
  wasmtime 50.0.4 (4dd94ddd91), the Pdf `fromHtml` attack's bound (8df7841423), and the three LSP
  tests pass. The last push run (47588567711, d5a5f4ef98) is red on three things that HEAD has not
  fixed, for the next full gate: `zero_growth` tests at `crates/nvs-cli/tests/zero_growth.rs:371`
  (deltas of ±24 and ±1179 to 1203 bytes that flip sign), `cold_memory`'s
  `a_long_idle_after_many_programs_leaves_the_rest_of_a_few` (`:1061`) and
  `the_first_connection_and_job_leave_nothing_at_the_long_idle` (`:1101`, macOS), and an ASAN leak
  of 56 bytes in the `nvs-runtime` unit tests. Its Miri reds are fixed by 192f0c62ee.
