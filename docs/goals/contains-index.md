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
    status: open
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

- [ ] The per-worker table of the program's constant arrays, built at program load beside the empty
  singleton at `crates/nvs-runtime/src/array.rs:3259`, with its index for 8 or more entries.
  - [x] `ConstantArrays` in `crates/nvs-runtime/src/array/constants.rs`: built per core from the
    recipes, every array of 8 or more entries indexed at every depth, counted against the process.
  - [x] `Ctx::install_constant_arrays` and `nvs_array_constant(ctx, slot)`, with four unit tests.
  - [ ] A server core builds the set when it takes a version: `crates/nvs-cli/src/serve.rs:1205` (boot)
    and `:1951` (`free_replaced_units`, each swap) call `ConstantArrays::on_this_core`.
  - [ ] A child context running the same code is armed on its own core from
    `ctx.constant_arrays().recipes()`, wherever `unit_statics` is carried (`crates/nvs-runtime/src/ctx/isolate.rs:733`,
    `:1274`, `crates/nvs-stdlib/src/socket.rs:859`).
- [ ] The class constant read at `crates/nvs-ir/src/lower/expr.rs:503` and `crates/nvs-ir/src/lower/call.rs:814`,
  and the all-constant literal at `crates/nvs-ir/src/lower/expr.rs:7489`, read that table instead of
  emitting `ArrayNew`; `crates/nvs-codegen/src/emit.rs:5074` keeps `ArrayNew` for every other literal.
  The doc on `Helper::ClassConstant` at `crates/nvs-ir/src/ir.rs:2923` says what a constant array costs.
  - [ ] `Program::constant_arrays: Vec<nvs_types::FieldDefault>` in `crates/nvs-ir/src/ir.rs:15`, slot
    order, filled by the lowering through `value_default` (`crates/nvs-ir/src/lower/mod.rs:419`).
  - [ ] `InstKind::ConstArray { slot }`, emitted where a constant array was `ArrayNew`.
  - [ ] Codegen calls `nvs_array_constant(ctx_p, slot)` with a plain two-argument signature, as
    `nvs_str_eq` has; the unit keeps `Arc<[FieldDefault]>` beside `statics`, on both the JIT path
    (`crates/nvs-codegen/src/lib.rs:3613`) and the artifact path (`:1817`), and `Unit::install_in`
    (`:1313`) calls `ctx.install_constant_arrays`.
  - [ ] Under per-file placement (`compile_pieces_placed`, `:1641`) a slot number must not move an
    unchanged file's code: number slots the way a static's slot is numbered there.
- [ ] The conformance case the check `constant-arrays` names, and a bench under `benches/members/` that
  reads a constant array in a loop with `// bench: allocations 0`.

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

Stages 1 and 2 are done. The index is in `crates/nvs-runtime/src/array/value_index.rs` (`Search`:
`Never`, `Once`, `Indexed`), kept in a `Cell` beside the table in `ArrayHeader`
(`crates/nvs-runtime/src/array.rs:1753`). `ArrayHeader::table_mut` (`:1785`) is the one write borrow and
drops it; `ArrayHeader::append` keeps it and enters the new value. `NvsArray::find_value` (`:2073`) is
what `slot_of` in `crates/nvs-stdlib/src/arr.rs` now calls. An array under 8 entries never has its search
state touched, so the shared empty singleton is only read. The budget ask uses `budget::headroom`, so a
refused index records no breach. The ten `value_index` tests and the `same-answers` case pass, and the
case is in the rule's `guardedBy`. The stage's "`foreach` by reference" is `foreach ($a as inout int $v)`;
the case also covers an `inout` parameter.

Stage 3's runtime half landed (9677bb9d26). `crates/nvs-runtime/src/array/constants.rs` holds
`ConstantArrays`: one set per program version per core, keyed by the unit's `Arc<[FieldDefault]>` of
recipes, in a thread-local table. `on_this_core` returns the core's set or builds it inside
`budget::Detached`. Every array in it, at every depth, with 8 or more entries gets its index from
`value_index::indexed_now` (no ceiling asked), so no request ever builds or writes a constant's search
state. A set whose unit is gone leaves the core's table at the next load, and the last context holding
it frees it. `Ctx::install_constant_arrays(&Arc<[FieldDefault]>)` arms a context (`ctx/isolate.rs`);
`nvs_array_constant(ctx, slot) -> *mut ArrayHeader` is the read, and gives an empty array for an unarmed
context or a slot past the end. Its four tests pass, and the ten `value_index` tests still pass. Nothing
calls any of it yet.

### Next

Stage 3's IR and codegen half, the checkpoints under the stage's second item, then the serve and child
checkpoints under the first. Read how `InstKind::StaticGet` and `Program::statics` reach the unit
(`crates/nvs-codegen/src/lib.rs:1817`, `:3613`, `emit.rs` `emit_static_get`) and mirror it. The recipe
for a constant array is `value_default`'s `FieldDefault::Array` (`crates/nvs-ir/src/lower/mod.rs:419`);
a constant it cannot lower (a class reference inside) stays an `ArrayNew`. Then the case
`tests/conformance/core/a-constant-array-is-built-once-and-a-changed-copy-is-separate.nvst` and the
bench with `// bench: allocations 0`. When stage 3 lands, set the rule's `status` to `shipped` and drop
its `goal`. Tests expected to go red: the bench guard of `benches/members/core/Arr/contains.scale.nvs`,
whose growth stage 5 rewrites.

### Backlog
