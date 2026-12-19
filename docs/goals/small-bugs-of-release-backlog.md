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
    status: done
    context: [tools/nv/proofs/perf.ts]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: done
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
- [x] `benches/members/core/Html/parse.nvs` seems never to parse its third input: `$total % 3` is only
  0 or 1. This was read from the code and not run.
- [x] `docs/examples/core/Test-Response/json/02-a-body-that-is-not-json.nvs` calls its body an HTML
  page, and the plain string it echoes is sent escaped. Its output is right.
- [x] `assertLessThanOrEqual` on two `Core\Time\Duration` values makes two allocations of 66 bytes in
  all per check, and the members on numbers make none. The cause is not known.
- [x] The perf record of `lang:testing/assertions` says `growth: unclear`. Its bench has
  `iterations 256`, and `assertFalse` and `assertNotSame` settled only with 2048.
- [x] `bun nv scaling --budget` is red on many benches, most of them in
  `benches/members/novis/Spreadsheet-*`: each runs more statements than its share. No check runs it.
- [x] `bun nv site --check`: `reference` wants an introduction for `Core\Zip\Chunks` at
  `docs/reference/core/Zip-Chunks.md`, and names pages that need a `bun nv site --build`.
- [x] `website/src/data/changes.json`: an entry for each of stage 1's items that a program sees.

### 3. the goal is verified once, and every failure is fixed

- [x] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Every stage is done. `looper verify`, `bun nv verify --doc`, `bun nv ci --check` and the goal's `close`
are green.

- Verify passed 11,298 tests and 4,457 conformance cases. It skipped 57 cases, because Docker does not
  run on this machine: 54 need the LDAP server and 3 need Redis. The website's `.http.out` snippets and
  the proxy files under `deploy/` were not checked here for the same reason.
- The first `close` was red on the questions of two pages, `Core\Test\Response::json` and
  `Core\Zip::entries`. Both were reread and stamped, and the second has a new question.

- Nightly run `50262283050` is fixed by `4e44743ab8` (Windows `start_cost`) and `8675a8bd74` (macOS
  `zero_growth`). Its commit has neither, so the sweep may name that run again.
- Push run `50432111862` and Website run `50432111731` are red on `641b2dbf26`. Each red has a later fix,
  and no CI run has shown these fixes green yet: `24400704e2` (Miri's Undefined Behavior), `bdc2f749ca`
  and `851df1e05c` (Miri's timeouts and the zip blocks), `908f5e7a97` (the soak), `611f4b6308`,
  `a175e29882` and `8675a8bd74` (growth), and `Writer` in `NO_PAGE` (the website). The screenshots job
  only timed out in its `git fetch`.

### Next

Nothing is left in this goal, and no test is expected to go red. The next CI run on `main` is the first
to have every fix named above, so read its Miri, soak, growth and website jobs first.

### Backlog

Each open item is a playbook bullet, because this file is deleted with the goal:

- A perf record with an empty `impl_hash` never goes stale:
  `docs/agent/playbook/tooling/a-perf-record-with-an-empty-impl-hash-never-goes-stale.md`.
- The registry test's reply over 30 s, seen once:
  `docs/agent/playbook/running-things/a-registry-test-reply-over-30-s-is-a-slow-child-start.md`.
- The macOS step in `zero_growth`'s HTTP client kind, seen once:
  `docs/agent/playbook/running-things/a-step-in-zero-growths-http-client-kind-on-macos-needs-a.md`.
