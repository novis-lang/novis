---
looper: 1
title: the small bugs release-backlog found are fixed
summary: "Reached when a nested unset removes in place, and the zip reader, the E0401 help, the selector message, the bench, example and growth records and the site checks that release-backlog named are each right."
context: []
stages:
  - id: 1
    title: "a nested unset removes in place, and three messages say what is wrong"
    status: open
    context: [crates/nvs-ir/src/lower/stmt.rs, crates/nvs-stdlib/src/zip.rs, crates/nvs-stdlib/src/xml/selector.rs]
  - id: 2
    title: "the bench records, one example and the site checks are right"
    status: open
    context: [tools/nv/proofs/perf.ts]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: nested-unset
    stage: 1
    name: "removing many elements from one nested row copies the row at most once, counted in bytes allocated"
    run: [cargo, test, a_nested_unset_removes_in_place]
    tests: [a_nested_unset_removes_in_place]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, small-bugs-of-release-backlog]
    timeout: 900
---

# the small bugs release-backlog found are fixed

## Why

`release-backlog` and the goals before it found these while doing other work. None is a security bug.
Each was read in the code or run once, as its item says.

## Standing decisions

**The zip reader refuses a name it cannot extract safely.** `./a.txt` beside `a.txt`, `a//b.txt` and a
control character in a name give a `ParseError` from `directory`, as the writer already refuses them.
Cost: an archive with such a name no longer lists at all. `extract` already fails on it with an
`IOError` and overwrites nothing. Declined: rewriting the name, which makes two entries one.

**A nested `unset` follows `Helper::ArrayWriteThrough`.** One runtime call removes in place, so a row
keeps one owner. The proof is bytes allocated, never a clock.

**A bench is changed only where its record is wrong.** A `growth` of `flat` on a ramp that does more
work means the ramp's counts miss work, and the tool is fixed first.

**Lanes.** Stages 1 and 2 touch disjoint files.

## Stages

### 1. a nested unset removes in place, and three messages say what is wrong

- [ ] `crates/nvs-ir/src/lower/stmt.rs` `lower_unset`: it retains each row before `ArrayUnset`, so the
  row has two owners and is copied, in every class. 2,000 removals from one row allocated 153 MB and
  4,000 allocated 610 MB. `an_append_in_a_change_observed_class_copies_no_array` checks only that an
  observed class allocates no more than a plain one there.
- [ ] `crates/nvs-stdlib/src/zip.rs` `directory`: a `ParseError` for the three kinds of name.
- [ ] `E0401`'s help for `foreach ([...] as string $path)` says a literal array's items are `mixed`,
  then suggests `as var $path`, which compiles to `string`. The help says one true thing.
- [ ] `crates/nvs-stdlib/src/xml/selector.rs` `Reader::part`: a refused backslash prints as `'\\'`,
  because it formats with `{ch:?}`. `xml-a-node-finds-elements-by-a-selector.nvst` pins that text.

### 2. the bench records, one example and the site checks are right

- [ ] `benches/members/core/Zip/stream.scale.nvs` ramps from one chunk to sixteen, and `--record-perf`
  reports `growth: flat`. Check in `tools/nv/proofs/perf.ts` whether the counts see the `foreach` steps
  inside `Bench::run`. The `Core\Zip\Writer` benches use the same ramp.
- [ ] `benches/members/core/Html/parse.nvs` seems never to parse its third input: `$total % 3` is only
  0 or 1. This was read from the code and not run.
- [ ] `docs/examples/core/Test-Response/json/02-a-body-that-is-not-json.nvs` calls its body an HTML
  page, and the plain string it echoes is sent escaped. Its output is right.
- [ ] `assertLessThanOrEqual` on two `Core\Time\Duration` values makes two allocations of 66 bytes in
  all per check, and the members on numbers make none. The cause is not known.
- [ ] The perf record of `lang:testing/assertions` says `growth: unclear`. Its bench has
  `iterations 256`, and `assertFalse` and `assertNotSame` settled only with 2048.
- [ ] `bun nv scaling --budget` is red on many benches, most of them in
  `benches/members/novis/Spreadsheet-*`: each runs more statements than its share. No check runs it.
- [ ] `bun nv site --check`: `reference` wants an introduction for `Core\Zip\Chunks` at
  `docs/reference/core/Zip-Chunks.md`, and names pages that need a `bun nv site --build`. `shots` fails
  14 times with "the debug viewer set no cookie for its link: 401", and its cause is not known.
- [ ] `website/src/data/changes.json`: an entry for each of stage 1's items that a program sees.

### 3. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Nothing is built.

### Next

Stage 1, starting with `lower_unset` in `crates/nvs-ir/src/lower/stmt.rs`. It waits on nothing.

### Backlog

- None.
