---
looper: 1
title: "an array another owner shares is never written, and a search answers the same every time"
summary: "Reached when a loop inside an inout foreach leaves every other owner of the array and every constant array unchanged, a write into a shared constant array stops the program in every build, Core\\Arr::contains and keyOf answer what a scan answers for every number, and a write between two searches costs no index build."
context: [crates/nvs-ir/src/lower/control.rs, crates/nvs-runtime/src/array.rs, crates/nvs-runtime/src/array/value_index.rs, docs/rules/iteration/an-inout-loop-walks-the-array-it-began-with.md, docs/rules/types/a-searched-array-keeps-a-value-index.md]
stages:
  - id: 1
    title: "a loop inside an inout foreach writes only the array the loop owns"
    status: done
    context: [crates/nvs-ir/src/lower/mod.rs, crates/nvs-runtime/src/helpers.rs]
  - id: 2
    title: "a search answers what a scan answers, and a write between two searches builds no index"
    status: done
    context: [crates/nvs-runtime/src/identity.rs]
  - id: 3
    title: "a resting core frees its constant sets, and the rules and the website say what is true"
    status: done
    context: [crates/nvs-runtime/src/array/constants.rs, crates/nvs-host/src/quiet.rs, crates/nvs-codegen/src/lib.rs]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: inner-loops
    stage: 1
    name: "a while, a for and a by-value foreach inside an inout foreach change the looped array alone: the array it was copied from, a second owner and a constant array read the same before and after"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/array/a-loop-inside-an-inout-loop-writes-only-its-own-array.nvst]
    timeout: 1800
  - id: sole-write
    stage: 1
    name: "the runtime's write through an inout element stops the program when the array has another owner, in a debug and in a release build"
    run: [cargo, test, --lib]
    tests: [a_write_through_an_element_of_a_shared_array_stops_the_program]
    timeout: 1800
  - id: scan-agrees
    stage: 2
    name: "contains and keyOf give the answer a scan gives for a whole number and a decimal number on both sides of 2^53, before and after the index exists"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/arr-contains-agrees-with-a-scan-for-every-number.nvst]
    timeout: 1800
  - id: index-builds
    stage: 2
    name: "a round of one write and two searches builds no index after the first rounds, counted"
    run: [cargo, test, --lib]
    tests: [a_write_between_two_searches_stops_building_the_index, an_array_with_a_number_past_two_to_the_53_is_scanned]
    timeout: 1800
  - id: constant-sets
    stage: 3
    name: "after a core's rest, a constant set no loaded unit holds is freed"
    run: [cargo, test, --lib]
    tests: [a_rest_frees_the_constant_sets_no_unit_holds]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, shared-arrays-stay-intact]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, shared-arrays-stay-intact]
    timeout: 900
---

# an array another owner shares is never written, and a search answers the same every time

## Why

The review of 0.0.7 ran this program against the 0.0.7 and the 0.0.6 binary:

```nvs
class Prices {
    public static function base(): array<int> { return [10, 20, 30]; }

    public static function doubledTwice(): array<int> {
        array<int> $prices = Prices::base();
        foreach ($prices as inout int $price) {
            int $round = 0;
            while ($round < 2) { $price = $price * 2; $round++; }
        }
        return $prices;
    }
}
```

Printing `base()`, `doubledTwice()`, `base()`, `doubledTwice()`, `base()` gives `[10,20,30]`,
`[40,80,120]`, `[]`, `[]`, `[]` on 0.0.7. The constant array is destroyed for the rest of the process,
so a later request reads what an earlier one broke. That is a hole in request isolation. The debug
build stops with exit status 127. 0.0.6 prints the right five lines, and `--no-in-place` changes
nothing. With a second owner (`$kept = $prices` before the loop), 0.0.6 already changes the copy too,
and the 0.0.7 debug build panics with "a released array holds the caller's reference"
(`crates/nvs-runtime/src/array.rs:3221`, in `drop_one`). A by-value `foreach` inside
`foreach ($grid as inout array<int> $row)` that writes `$row[0]` changes the copy the same way.

The cause is in the lowering. A write to an `inout` loop variable is a write through the element
(`write_through_element`, `crates/nvs-ir/src/lower/control.rs:1569`), and it may replace the subject
array with its own copy. A loop inside the `foreach` has to carry that replaced subject around its back
edge. `collect_reassigned_locals` (`control.rs:2331`) and `rebound_local` (`control.rs:2756`) decide
which variables a loop carries, and neither reads `inout_elements` (`crates/nvs-ir/src/lower/mod.rs:3063`).
So the inner loop's second round writes the array the first round already gave up. Commit `3bbfda27`
fixed this for one shape only, an `inout` foreach nested in another (`control.rs:1091`).

The same review found three things about a searched array
(`rule:types/a-searched-array-keeps-a-value-index`):

- For `[1 << 60, 1152921504606846976.0, 3, 4, 5, 6, 7, 8, 9, 10]` as `array<mixed>`,
  `Core\Arr::contains` of the decimal number `1152921504606847000` answers yes on the first call and
  no on every later one, and `keyOf` is `null`. 0.0.6 answers yes every time and gives key `1`. The
  index skips an entry that is identical to an earlier one (`enter`, `value_index.rs:242`, the skip at
  `:262`), and `numeric_identical` (`crates/nvs-runtime/src/identity.rs:521`) is not transitive past
  2^53: a whole number and a decimal number can be identical to the same third value and not to each
  other.
- One write and two searches per round, 20000 rounds on arrays of 1000 and 4000 entries, takes 4.6 s
  on 0.0.7 and 1.5 s on 0.0.6. `table_mut` (`array.rs:1788`) drops the index at every write, and the
  second search of every round builds it again.
- A core's constant sets are freed only when that core builds another set
  (`crates/nvs-runtime/src/array/constants.rs:85`). A core that rests keeps the sets of units nothing
  runs any more.

## Standing decisions

**The loop carries the subject.** `collect_reassigned_locals` and `rebound_local` treat a write to an
`inout` loop variable, or to an element or property under it, as a reassignment of every subject on
the `inout_elements` chain: the innermost binding's subject and each outer one, as the nested-foreach
fix walks them at `control.rs:1094`. The inner loop then has a loop phi for the subject. The fix is in
those two functions, so it holds for `while`, `do`, `for`, a by-value `foreach` and any loop added
later. No loop kind gets a case of its own.

**The runtime never writes an array it shares, in any build.** As built, stage 1: the write through
an `inout` element is `nvs_array_inout_write` (`crates/nvs-runtime/src/array.rs`), not
`NvsArray::write_through`, which is the nested-path write and already copies every shared level. A
core's constant set holds every array it built, at every depth, with a reference worth
`CONSTANT_OWNER` (2^62) on its count (`ConstantArrays::held`, `SET_BIAS`). Every in-place writer
writes only at a count of 1, or 2 for the `inout` fast path, so a constant is always copied first,
whatever reference a lowering bug hands the writer. `nvs_array_inout_write` also stops the program
with `Fault::fatal` when its subject is the walked array and fewer than two holders outside the set
hold it: the variable's reference is missing. It writes nothing on that path. The module doc of
`CONSTANT_OWNER` says what that path and `ArraySole` leave behind.

**What the count cannot tell.** A stale subject that is not a constant, with a second variable that
shares it, has the count a legitimate variable-and-loop pair has, so no count check can stop that
write. The lowering fix is what prevents it, and the conformance case pins it. A header flag per
array was declined: it grows every array for a check that still cannot tell the two apart.

**Cost of the guard.** One compare per write through an `inout` element, on the count the fast path
reads anyway. The bias costs nothing per write and one pointer per constant array per core. It buys
request isolation, the first priority.

**A float past 2^53 turns the index off for that array.** As built, stage 2: `enter` refuses a
`float` of magnitude over 2^53, and the search state becomes `Search::Scanned` until the next write.
Only such a float breaks transitivity: it is identical to the `int` it is and to the `decimal` it
prints as, which differ. Every other pair of readings agrees, so an `int` or a `decimal` past 2^53
stays indexed. Ids and hashes past 2^53 are common, so refusing every large number would scan those
arrays for nothing. The check is one tag compare per entered value.

**A write-heavy array stops being indexed.** As built, stage 2, in `value_index::written`, with the
wait in the spare bytes of `Search`'s two words. When `table_mut` drops an index that was built, the array
remembers it, and the next build waits for twice as many searches as the last one did: 2, 4, 8, up to
64. The count lives where the search count already lives, so the array header does not grow. An array
that is searched and never written again still gets its index at the second search. An in-place
update of the one changed entry is the alternative, and it is taken only if it costs nothing for an
array that has no index. The proof is a count of builds, never a timing
(`rule:programs/less-work-is-taken`). `value_index.rs` has no build counter today, so the goal adds
one that only test builds compile.

**A rest frees constant sets.** The rest of a core (`wait`, `crates/nvs-host/src/quiet.rs:275`) drops
every constant set that only the core's own table holds, with the partition `constants.rs:85` already
does when it builds a set. It costs one pass over the core's sets per rest and no work on the request
path. A set a loaded unit still holds stays.

**Tests.** One conformance case per loop kind and owner in
`tests/conformance/array/a-loop-inside-an-inout-loop-writes-only-its-own-array.nvst`: `while`, `do`,
`for`, a by-value `foreach` that writes an element of the row, each with a constant array as the
source, with a second owner, and with both. One attack under `tests/hostile/lang/statements/foreach/`
where one request tries to change a constant array that the next request reads. The fixtures use
`Prices`, `Shop` and `Grid`.

**Website.** Three `website/src/data/changes.json` entries of kind `fixed`: `foreach` with `inout`,
`Core\Arr::contains` and `Core\Arr::keyOf`. The first says that a loop inside an `inout` loop changed
other arrays, and it names 0.0.7 as the release with the error.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `crates/nvs-ir/src/lower/control.rs` and `array.rs`' write path. Stage 2 owns
`value_index.rs` and `table_mut`. They share `array.rs`, so they run in order. Stage 3 shares no file
with the other goals of this review.

## Stages

### 1. a loop inside an inout foreach writes only the array the loop owns

- [x] `tests/conformance/array/a-loop-inside-an-inout-loop-writes-only-its-own-array.nvst:1`: the
  cases of § *Tests*, written first and red. `rule:iteration/an-inout-loop-walks-the-array-it-began-with`.
- [x] `crates/nvs-ir/src/lower/control.rs:2331` and `control.rs:2756`: both functions add the subjects
  of the `inout_elements` chain, as § *The loop carries the subject* says. The cases are green in a
  debug build, which is the build that stopped with status 127.
- [x] `crates/nvs-ir/src/lower/control.rs:1091`: the nested-foreach case of `3bbfda27` goes through
  the same code, and its own branch is removed if the two functions now cover it.
- [x] `crates/nvs-runtime/src/array.rs:2375`: the guard of § *The runtime never writes an array it
  shares*, with the unit test `a_write_through_an_element_of_a_shared_array_stops_the_program` and the
  cost in the doc comment. `cargo test --lib a_write_through_an_element_of_a_shared_array` once.
- [x] `crates/nvs-runtime/src/array.rs:3790`: the module doc says what `ArraySole` and `set_lent`
  leave behind on the path where the copy is refused.
- [x] `tests/hostile/lang/statements/foreach/`: one attack with the next free number, a request that
  tries to change a constant array the next request reads. Its comments follow AGENTS.md § *Text an
  end user reads*.

### 2. a search answers what a scan answers, and a write between two searches builds no index

- [x] `tests/conformance/core/arr-contains-agrees-with-a-scan-for-every-number.nvst:1`: `contains` and
  `keyOf` for a whole and a decimal number at 2^53 - 1, 2^53, 2^53 + 1, 2^60 and 2^63 - 1, asked three
  times each, on an array of ten entries. Written first and red.
- [x] `crates/nvs-runtime/src/array/value_index.rs:242`: `enter` refuses to build as § *A number past
  2^53* says, with `an_array_with_a_number_past_two_to_the_53_is_scanned`.
  `rule:types/a-searched-array-keeps-a-value-index`.
- [x] `crates/nvs-runtime/src/array/value_index.rs:164`: `indexed_now` waits as § *A write-heavy array
  stops being indexed* says, and `table_mut` (`array.rs:1788`) records the drop. A build counter that
  only test builds compile, and `a_write_between_two_searches_stops_building_the_index` reads it:
  20000 rounds of one write and two searches build at most seven indexes.
- [x] `docs/rules/types/a-searched-array-keeps-a-value-index.md:16`: the rule states both decisions and
  what each costs, and its Declined list names the in-place update if it was not taken.

### 3. a resting core frees its constant sets, and the rules and the website say what is true

- [x] `crates/nvs-host/src/quiet.rs:275` and `crates/nvs-runtime/src/array/constants.rs:85`: the rest
  drops the sets of § *A rest frees constant sets*, with `a_rest_frees_the_constant_sets_no_unit_holds`.
  `rule:classes/a-constant-value-is-folded-when-the-program-compiles`,
  `rule:programs/memory-comes-back-to-its-baseline`.
- [x] `docs/rules/iteration/an-inout-loop-walks-the-array-it-began-with.md:1`: the rule says that a
  loop inside the `inout` loop carries the subject, and that the runtime stops a write into a shared
  array.
- [x] `website/src/data/changes.json:1`: the three `fixed` entries of § *Website*.
- [x] The pages and `about.md` files of `foreach`, `Core\Arr::contains` and `Core\Arr::keyOf` are
  reread and stamped with `bun nv site --stamp`. `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal shared-arrays-stay-intact`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are built and committed. Stage 3:
`ConstantArrays::free_unheld` (`crates/nvs-runtime/src/array/constants.rs`) drops the core's handle on
every set whose recipes only the set holds. `on_this_core` calls it before it pushes a new set, and
`Quiet::wait` (`crates/nvs-host/src/quiet.rs`) calls it first in a rest, before
`release_pooled_blocks`. Both rules it touches say so. The inout rule states the carried subject and
the runtime's guard, and declines the header flag. `changes.json` has the three `fixed` entries. The
scan case now has `// covers: Core\Arr::contains, Core\Arr::keyOf`, which moved their hashes. The
`contains` and `keyOf` cards and `about.md` files state the doubling wait and the float past 2^53.
`foreach`'s `about.md` says a write changes only the loop's array. Two newcomer reviews were done and
their findings on the new text fixed. Older sentences the reader flagged were left as they were.

Checked: build and clippy green; `a_rest_frees_the_constant_sets_no_unit_holds` green; `scan-agrees`
green after the `covers:` line; `nv rules --check`, `site --check stale changes review` and
`proofs --gate --goal shared-arrays-stay-intact` green. Not run: any other test. `arr.rs`' card edit
is text alone.

### Next

Stage 4: the close. This goal is not the full gate, so it runs a build, clippy, this goal's own tests
by name (`a_rest_frees_the_constant_sets_no_unit_holds`,
`a_write_through_an_element_of_a_shared_array_stops_the_program`,
`a_write_between_two_searches_stops_building_the_index`,
`an_array_with_a_number_past_two_to_the_53_is_scanned`, and the cases of `inner-loops` and
`scan-agrees`), then `bun nv close --goal shared-arrays-stay-intact`. Before the goal file is
deleted, move § *Standing decisions*' prose that no rule or module doc holds yet. The rules hold all
of it but the tests list and the website list, which need no home.

### Backlog

- The review read that a task child builds its constant set when it is armed. The anchors it gave do
  not hold: the set is installed in `install_in` and `take_on_this_core`
  (`crates/nvs-codegen/src/lib.rs:1321`, `:1339`), called from `crates/nvs-cli/src/serve/mounts.rs:253`.
  Whether a task's thread builds a set of its own is not checked.
- `value_identical` not being transitive past 2^53 is also what `==` on `mixed` reads. This goal
  changes the index alone. Whether `1 << 60 == 1152921504606846976.0` should be true is the
  language's question, and `rule:types/a-searched-array-keeps-a-value-index` only follows it.
