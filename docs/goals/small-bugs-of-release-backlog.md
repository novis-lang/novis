---
looper: 1
title: the small bugs release-backlog found are fixed
summary: "Reached when a nested unset removes in place, and the zip reader, the E0401 help, the selector message, the bench, example and growth records and the site checks that release-backlog named are each right."
context: []
stages:
  - id: 1
    title: "a nested unset removes in place, and three messages say what is wrong"
    status: done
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

- [x] `crates/nvs-ir/src/lower/stmt.rs` `lower_unset`: it retains each row before `ArrayUnset`, so the
  row has two owners and is copied, in every class. 2,000 removals from one row allocated 153 MB and
  4,000 allocated 610 MB. `an_append_in_a_change_observed_class_copies_no_array` checks only that an
  observed class allocates no more than a plain one there.
- [x] `crates/nvs-stdlib/src/zip.rs` `directory`: a `ParseError` for the three kinds of name.
- [x] `E0401`'s help for `foreach ([...] as string $path)` says a literal array's items are `mixed`,
  then suggests `as var $path`, which compiles to `string`. The help says one true thing.
- [x] `crates/nvs-stdlib/src/xml/selector.rs` `Reader::part`: a refused backslash prints as `'\\'`,
  because it formats with `{ch:?}`. `xml-a-node-finds-elements-by-a-selector.nvst` pins that text.

### 2. the bench records, one example and the site checks are right

- [x] `benches/members/core/Zip/stream.scale.nvs` ramps from one chunk to sixteen, and `--record-perf`
  reports `growth: flat`. Check in `tools/nv/proofs/perf.ts` whether the counts see the `foreach` steps
  inside `Bench::run`. The `Core\Zip\Writer` benches use the same ramp.
- [ ] `benches/members/core/Html/parse.nvs` seems never to parse its third input: `$total % 3` is only
  0 or 1. This was read from the code and not run.
- [x] `docs/examples/core/Test-Response/json/02-a-body-that-is-not-json.nvs` calls its body an HTML
  page, and the plain string it echoes is sent escaped. Its output is right.
- [ ] `assertLessThanOrEqual` on two `Core\Time\Duration` values makes two allocations of 66 bytes in
  all per check, and the members on numbers make none. The cause is not known.
- [ ] The perf record of `lang:testing/assertions` says `growth: unclear`. Its bench has
  `iterations 256`, and `assertFalse` and `assertNotSame` settled only with 2048.
- [x] `bun nv scaling --budget` is red on many benches, most of them in
  `benches/members/novis/Spreadsheet-*`: each runs more statements than its share. No check runs it.
- [x] `bun nv site --check`: `reference` wants an introduction for `Core\Zip\Chunks` at
  `docs/reference/core/Zip-Chunks.md`, and names pages that need a `bun nv site --build`.
- [x] `website/src/data/changes.json`: an entry for each of stage 1's items that a program sees.

### 3. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. Of stage 2, every item but the perf records is done. The workspace builds and clippy
is clean.

- `operator_order` in `crates/nvs-stdlib/src/test.rs` built the member's name with `format!` on every
  check of two objects. That was the two allocations of 66 bytes. The name is now a constant.
- The `Core\Zip` size ramps count `bytes` with slope 1.00, so their `flat` records are right. `flat`
  means within the declared complexity, and the header of `tools/nv/proofs/perf.ts` says so.
- `bun nv scaling --budget` is green. It stores each bench's N, and a share may rise at the same N.
- `bun nv site --check stale changes reference` is green. `Writer` is in `NO_PAGE` of
  `website/src/lib/core.ts`, because the spreadsheet extension's `Writer` has no page.
- Both reds of nightly run `50262283050` were fixed by commits that its commit, `b0e86ef59c`, does not
  have: `4e44743ab8` for Windows and `8675a8bd74` for macOS.

### Next

Stage 2's last group is the perf records. The fixes of its three open items are committed, and no record
was taken, because the release binary was not built yet.

1. `bun nv relink --build`. `target/release/nvs` is older than the last crate changes, and the build ran
   over ten minutes without an end.
2. With nothing else running, `bun nv proofs --record-perf --force --id <feature>` for each of
   `Core\Html::parse`, `Core\Test::assertLessThan`, `assertLessThanOrEqual`, `assertGreaterThan`,
   `assertGreaterThanOrEqual` and `lang:testing/assertions`. `--force` is needed, because
   `bun nv proofs --owed` named no perf record.
3. Expect 0 allocations for `assertLessThanOrEqual`, which its bench now declares, and a `growth` that is
   not `unclear` for `lang:testing/assertions`, whose bench now has `iterations 2048`. Neither was measured.
4. Tick the three items, commit the records and set stage 2 to done.

Then stage 3. It starts with the newcomer review of `docs/examples/core/Zip/entries/about.md` and
`docs/examples/core/Test-Response/json/about.md`: `bun nv site --review` lists every text that owes one.
Run `bun nv site --build` first, because the last edit of the `entries` page came after the last build.
No test is expected to go red.

### Backlog

Two reds came once each in CI or a whole-tree verify. Neither is work of this goal unless it comes back.

- **The registry test's 30 s reply has no found cause.**
  `an_advisory_confirmed_with_a_passkey_is_in_the_feed_at_once` passed `BOUND` once, during a
  whole-tree verify, at `crates/nvs-cli/tests/registry_build.rs:1346`, which any browser request of
  the test reaches. `BOUND` is still 30 s. 80 runs with `bun nv copies` and 30 beside the test step of
  `bun nv verify --fast` were green. The slowest request beside verify was `POST /api/tokens`, 2,101 ms.
  - Of one child process, the creation took at most 58 ms, the wait for a pool thread 40 ms and the
    task's resume 308 ms. The time is in the child: one `nvs registry log append` took 1,382 ms from
    its start to its `main`, and then ran 5 ms. Why a start takes that long was not measured.
  - Ruled out: the write lock (72 ms at most), the webhooks (no row), the scheduled scripts (compiled
    on the blocking pool), and a child that keeps another child's pipe open on Windows. `std` makes the
    pipe ends, starts the child and closes them under one lock.
  - If it comes back, time the same parts in that run: a child's creation, its `main`, its exit and
    the resume.
- **macOS: `zero_growth`'s `every_request_kind_grows_nothing` stepped 3,283 bytes once** on the HTTP
  client kind, readings `[2024326, 2024326, 2024326, 2024326, 2027609]` (run `50262283050`). The likely
  cause is the long idle, and it is not shown on macOS. That kind is the case's fourth, so its fifth
  reading is the 20th, and 20 moves of 30 s are the 600 s of the long idle. Each kind now starts after
  a long idle of its own, so it should not come back. If it does, take a `blocks` build's report on macOS
  (`Served::report`), which names the thread and site that grew.
