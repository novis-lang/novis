---
looper: 1
title: "Core\\Arr::hasKey compiles to the array read isset makes"
summary: "Reached when every resolved call of Core\\Arr::hasKey lowers to one infallible ArrayHasKey instruction and no Core helper call, an int key on a list reads its slot with no decimal text and no hash, and a key whose value is null still gives true."
context: [crates/nvs-ir/src/lower/expr.rs, crates/nvs-ir/src/ir.rs, docs/rules/core-api/the-first-call-is-the-best-one.md, docs/rules/core-api/one-paradigm-per-operation.md]
stages:
  - id: 1
    title: "hasKey lowers to one ArrayHasKey instruction, and its proofs are paid"
    status: done
    context: [crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/helpers.rs, crates/nvs-ir/src/print.rs, crates/nvs-ir/src/lower/tests.rs, crates/nvs-codegen/tests/core_arr.rs, crates/nvs-stdlib/src/arr.rs]
  - id: 2
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: lowered
    stage: 1
    name: "a resolved Core\\Arr::hasKey call lowers to one array.has_key instruction and no nvs_core_arr_has_key call, and the contains-of-keys row lowers the same way"
    run: [cargo, test, --lib]
    tests: [a_has_key_call_is_one_array_read_and_no_core_call, a_contains_of_keys_or_values_reads_the_array_itself]
    timeout: 1800
  - id: answers
    stage: 1
    name: "hasKey gives the same answer through the instruction for a string, an int, a uint and an int|string key, on a list and on a map, and true for a key whose value is null"
    run: [cargo, test, --test, core_arr]
    tests: [has_key_answers_every_key_type_on_a_list_and_a_map, has_key_is_true_for_a_key_whose_value_is_null, has_key_on_a_fresh_array_frees_it]
    timeout: 1800
  - id: proofs
    stage: 1
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, has-key-read]
    timeout: 1800
  - id: close
    stage: 2
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, has-key-read]
    timeout: 900
---

# Core\Arr::hasKey compiles to the array read isset makes

## Why

`rule:core-api/one-paradigm-per-operation` names `Core\Arr::hasKey($a, $k)` the one way to test for a
key, and `rule:core-api/the-first-call-is-the-best-one` says the call a program reaches for first is
the fastest one. Today it is not. `isset($a[$k])` lowers to `InstKind::ArrayGet` under
`AbsentKey::Null` and one infallible runtime helper, `nvs_array_optional_get`
(`crates/nvs-runtime/src/helpers.rs:692`), which reads an `int` key straight out of a list's slot
(`entry_at_index`). `hasKey` lowers to a general `InstKind::CoreCall` of `nvs_core_arr_has_key`
(`crates/nvs-stdlib/src/arr.rs:3253`): a tag check, then `key_bytes` (`arr.rs:2952`) writes an `int`
key out as decimal text and the lookup hashes it, even on a list.

Measured on the release `nvs` on 2026-12-15, 50M lookups, best of three with an empty loop taken off,
on a busy machine: a string key over an 8-entry map took about 1.98 s with `hasKey` and 1.46 s with
`isset` (1.4x), and an `int` key over an 8-entry list about 2.7 s against 1.0 s (2.7x).

The user asked for an info that names `isset` where the values cannot be `null`. The session
recommended this goal instead and the user agreed: every `hasKey` becomes as fast as `isset`,
nullable values included, and nobody has to change what they wrote.

## Standing decisions

**One new instruction, `InstKind::ArrayHasKey { array, key }`** (`crates/nvs-ir/src/ir.rs:2859`,
beside `ArrayGet`). Its result is `Ty::Bool`. It never throws, and it carries the error edge every
helper call carries for an uncatchable fault, as `ArrayGet` under `AbsentKey::Null` does: codegen's
status check is mandatory for a helper call and fails the compile without an edge. It borrows
`array` and `key` the way `ArrayGet` does and takes no reference. `key` has the representations
`ArrayGet`'s doc lists, `Ty::Str`, `Ty::Int` or `Ty::Tagged`, produced by `lower_array_key`
(`crates/nvs-ir/src/lower/expr.rs:3127`), so a `uint` key and an `int|string` union key take that
function's existing paths. It prints as `array.has_key v<array>, v<key>` (`crates/nvs-ir/src/print.rs:412`).
Every exhaustive match on `InstKind` gets the arm the compiler names, and each one treats it as
`ArrayGet { absent: Null }` is treated, except that the result owns nothing.

**One new runtime helper, `nvs_array_has_key_at`**, an `nvs_helper!` beside
`nvs_array_optional_get` (`crates/nvs-runtime/src/helpers.rs:692`), registered beside it
(`helpers.rs:3998`). It is that helper's body with `Value::bool(found.is_some())` as the answer:
`entry` for a string key, `entry_at_index` for an `int` key, and `false` for a `null` array. Codegen
emits it through `emit_helper` with `RuntimeSig::Helper`, as `ArrayGet` does
(`crates/nvs-codegen/src/emit.rs:1755`). The existing `nvs_array_has_key`
(`crates/nvs-runtime/src/array.rs:3674`) stays, because the stdlib helper and its other callers use it.

**The one lowering site is `lower_core_call`** (`crates/nvs-ir/src/lower/expr.rs:5852`). After it
resolves `method`, `symbol` and `args`, a call whose `symbol` is `nvs_core_arr_has_key` with two
positional arguments lowers the subject with `lower_expr`, the key with `lower_array_key`, and emits
`ArrayHasKey`, in `lower_has_key`. Ownership is `lower_index`'s for a subscript read: a fresh subject,
a borrowed one the key could free, and a rendered key are staged as temporaries and released after the
read. Because the `contains-of-keys` row
already calls `lower_core_call` with `hasKey` as its form (`expr.rs:5629`), it gets the instruction
too, and its `I1001` info is unchanged. A `Core\Arr::hasKey(...)` callable reference and a named-argument
call keep the `CoreCall`, since the helper stays.

**It is not a cheaper-forms row.** The written form and the compiled form are the same member, so
`--no-cheaper-forms` does not switch it off, and `crates/nvs-ir/src/forms.rs` gets no row.

**The `hasKey` bench declares `calls 0`.** A `Core` call counts as one bench call, and the
instruction emits no call probe, so `benches/members/core/Arr/hasKey.nvs` measures zero calls now.
Its perf figure is owed at the close.

**The proof is a count.** `rule:programs/less-work-is-taken` takes it without a timing: the lowering
test counts zero `nvs_core_arr_has_key` calls and one `array.has_key` per written call.

**The rule home.** `rule:core-api/the-first-call-is-the-best-one` gets one paragraph: `hasKey` is the
one way to test for a key, so it compiles to the same array read `isset($a[$k])` makes, and the two
cost the same. Its Declined list gets one bullet: **an info that names `isset($a[$k])` where the
values cannot be `null`**. The two forms give the same answer there and now cost the same, `hasKey`
is the clearer form (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`
raises an info only for the clearer form), and on an array whose values can be `null`, `isset` gives
`false` for a key that exists.

**Cost.** At run time, less work for every `hasKey`. No memory per request or per task. While
compiling, nothing measurable: one check of the symbol per `Core` call lowered.

**Website.** One `website/src/data/changes.json` entry of kind `changed`, `breaking: false`, for the
feature `Core\Arr::hasKey`: it is now as fast as `isset($a[$k])`. The text follows AGENTS.md § *Text
an end user reads*. The `hasKey` reference card (`crates/nvs-stdlib/src/arr.rs:1104`) and its
`about.md` change only if they say something about its cost.

**Lanes.** One content stage. It runs as a side goal if the chain is busy: it shares
`crates/nvs-ir/src/lower/expr.rs` and `crates/nvs-codegen/src/emit.rs` with any goal that lowers
calls, so its branch merges `main` before it lands.

## Stages

### 1. hasKey lowers to one ArrayHasKey instruction, and its proofs are paid

- [x] `crates/nvs-ir/src/ir.rs:2859`: `InstKind::ArrayHasKey` with its doc comment, per § *One new
  instruction*. Then every arm the build names, `crates/nvs-ir/src/print.rs:412` among them.
  `rule:core-api/the-first-call-is-the-best-one`.
- [x] `crates/nvs-runtime/src/helpers.rs:692` and `helpers.rs:3998`: `nvs_array_has_key_at` and its
  registration, per § *One new runtime helper*.
- [x] `crates/nvs-codegen/src/emit.rs:1755`: the `ArrayHasKey` arm, beside `ArrayGet`'s.
- [x] `crates/nvs-ir/src/lower/expr.rs:5852`: the `hasKey` branch in `lower_core_call`, per § *The one
  lowering site*. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-ir/src/lower/tests.rs:7158`: `a_contains_of_keys_or_values_reads_the_array_itself`
  now counts no `nvs_core_arr_has_key` and two `array.has_key` with forms on. A new test beside it,
  `a_has_key_call_is_one_array_read_and_no_core_call`, lowers a string, an `int`, a `uint` and an
  `int|string` key call and counts one `array.has_key` each and no `nvs_core_arr_has_key`. Then
  `cargo test --lib a_has_key_call` once.
- [x] `crates/nvs-codegen/tests/core_arr.rs:231`: three tests,
  `has_key_answers_every_key_type_on_a_list_and_a_map`, `has_key_is_true_for_a_key_whose_value_is_null`
  (an `array<?int>` with a `null` entry: `hasKey` is `true` and `isset` is `false`) and
  `has_key_on_a_fresh_array_frees_it` (the subject is a call's result, and nothing leaks). Then
  `cargo test --test core_arr has_key` once.
- [x] `docs/rules/core-api/the-first-call-is-the-best-one.md:16`: the paragraph and the Declined
  bullet of § *The rule home*.
- [x] `website/src/data/changes.json:1`: the entry of § *Website*.
- [x] `bun nv proofs --owed --goal has-key-read` names nothing.

### 2. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done and committed. `InstKind::ArrayHasKey` (`crates/nvs-ir/src/ir.rs`, beside
`ArrayGet`), `nvs_array_has_key_at` (`crates/nvs-runtime/src/helpers.rs`), its codegen arm
(`crates/nvs-codegen/src/emit.rs`) and `lower_has_key` (`crates/nvs-ir/src/lower/expr.rs`, called
from `lower_core_call`) are built. `cargo build` and `cargo clippy --all-targets -- -D warnings` are
green. The two lowering tests, the three `core_arr` tests and `bun nv proofs --gate --goal
has-key-read` each ran once, green. The rule paragraph, its Declined bullet and the changes entry
are in. The `hasKey` bench now declares `calls 0`.

Stage 2's first `looper verify` and `bun nv close --goal has-key-read` were red on three things, all
fixed in one pass: `docs/rules/core-api.md` was not rendered (`bun nv rules --render`); the testing
chapter's example 03 (`docs/reference/lang/95-testing.md`, its `.out` under
`docs/examples/lang/testing/bench-and-nvs-test-bench/`, and `website/public/llms-full.txt`) counted
`calls=200` and now counts `calls=100`, since `priceOf`'s `hasKey` is no call; and the changes entry
is now kind `faster` (a `changed` entry may not name a feature whose behaviour hash did not move) in
three sentences, reviewed and stamped. These fixes are committed.

This goal is not the chain's full gate (`[loop] gate = "chain"`), so stage 2 closes it without
`looper verify`. `cargo build` and `cargo clippy --all-targets -- -D warnings` are green,
`a_has_key_call_is_one_array_read_and_no_core_call` and the three `core_arr` `has_key` tests ran
once, green. The `links` finding a second `looper verify` hit
(`docs/goals/README.md:68 -> edit-served-in-200ms.md`) is another session's untracked goal file and
is left to it, with its uncommitted edits under `crates/nvs-cli`, `crates/nvs-runtime`,
`crates/nvs-stdlib` and `extensions/pdf`.

The refused `DONE`'s acceptance found `proofs` and `close` red. `proofs`: 59 stale perf figures, the
`lang:testing/*` features (`docs/reference/lang/95-testing.md` changed) and the `Core\IO*` features
(`crates/nvs-stdlib/src/io.rs`, moved by the lock fix `76ac260f0f`); `bun nv proofs --record-perf
--goal has-key-read` measured them. `close`'s site part: three testing pages were reread and
stamped (none quotes the old count), the lock entry in `changes.json` was reviewed and stamped, and
`code-writes-fast`, `class-query` and `reach-follows-dispatch` each got a roadmap theme, committed,
with `docs/rules/ide.md` rendered and `crates/nvs-cli/tests/test_command.rs` formatted (both from
other sessions' commits). The themes *Faster reloads* (`edit-served-in-200ms`) and *Debug viewer
from the editor* (`viewer-finds-services`) are in `website/src/data/roadmap.json` and `README.md`
uncommitted, since those goals are still another session's uncommitted chain entries: it commits
them with its goals. `bun nv proofs --gate` and `bun nv close --goal has-key-read` are green.

### Next

`DONE`: the driver runs the acceptance checks. A red one reruns alone with `looper check --name
<its id>`. No test of this goal's is expected to go red.

### Backlog
