---
looper: 1
title: "the bugs release-green left open are fixed, and its two unexplained reds have a cause"
summary: "Reached when Core\\Config::set of a log key applies to the next Core\\Log write in the same run, the pre-push check runs gen-attribution --check-c-deps as CI does, the waiting-request host-stack test's growth has a found cause, and the registry advisory test's slow reply under load has a found cause, each fixed at its cause with no bound raised."
context: [crates/nvs-runtime/src/ctx/output.rs, crates/nvs-stdlib/src/config.rs]
stages:
  - id: 1
    title: "a log key set at run time applies to the next write, and the pre-push check runs the C-dependency ledger"
    status: done
    context: [crates/nvs-runtime/src/ctx/wiring.rs, tools/nv/cmd/ci.ts, tools/nv/cmd/deep.ts]
  - id: 2
    title: "the two reds release-green could not explain have a found cause"
    status: done
    context: [crates/nvs-cli/src/serve.rs, crates/nvs-cli/tests/registry_build.rs, docs/agent/playbook.md]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: log-level-at-run-time
    stage: 1
    name: "a log level, format or target set after the first Core\\Log write applies to the next write, under nvs run and nvs test"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/config/a-log-level-set-after-a-write-applies-to-the-next-write.nvst]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, release-backlog]
    timeout: 900
---

# the bugs release-green left open are fixed, and its two unexplained reds have a cause

## Why

The on-demand goal `release-green` was removed on 2026-12-17 (the user's call). Its `### Backlog` held
five problems. A read of the tree that day found one fixed and four open:

- **Fixed:** the five live-heap tests red on macOS. `028a74e602` moved every std lock to
  `parking_lot` or `crossbeam`, and goal `macos-heap-at-rest` is retired.
- **A log setting changed at run time changes nothing.** After one `Core\Log::write`,
  `Core\Config::set('log.level', 'Debug')` returns `true` and `Core\Config::get` reads it back, but
  later `debug` writes in the same run are still dropped. `Ctx::log_writes`
  (`crates/nvs-runtime/src/ctx/output.rs:627-634`) reads the target, the minimum and the format once,
  while `self.log` is `LogTarget::Unread`, and keeps them. Only a new snapshot resets it
  (`crates/nvs-runtime/src/ctx/wiring.rs:763`). `Core\Config::set` (`crates/nvs-stdlib/src/config.rs:384`)
  changes the overlay and refreshes only the limits. A release ships a setting that does nothing.
- **The pre-push check misses a CI failure.** `PRE_PUSH` runs `gen-attribution --check` alone
  (`tools/nv/cmd/ci.ts:342`). CI also runs `--check-c-deps`, which caught a stale `ittapi-sys` ledger
  entry after a push. `bun nv deep` already runs it (`tools/nv/cmd/deep.ts:249`).
- **A waiting request's host stack grew past its bound on Linux, and the bound was raised.**
  `serve::tests::a_waiting_request_holds_its_connection_and_its_isolate_on_the_heap`
  (`crates/nvs-cli/src/serve.rs:5750`) measured 358 host pages for 32 waiting requests against 352
  (CI run 45749655184), and 353 on aarch64 (nightly 45813627231). `REQUEST_HOST_STACK_PAGES` is now
  `12` (about `serve.rs:5972`), and its comment says a reading flips between 10.0 and 11.0 pages when
  a frame crosses a page. The playbook records the trap (`docs/agent/playbook.md:1209-1214`). Nobody
  found what grew.
- **One registry reply took over 30 s under load.**
  `an_advisory_confirmed_with_a_passkey_is_in_the_feed_at_once`
  (`crates/nvs-cli/tests/registry_build.rs:1346`, `BOUND` at `:36`) went past 30 s during a
  whole-tree verify, and passed alone in 5.4 s. Nothing owns it.

## Standing decisions

**A `log.*` key set or restored at run time drops the cached log target (my call).** `Core\Config::set`
and `Core\Config::restore`, when they change a key under `log.`, set `self.log` back to
`LogTarget::Unread` through one `Ctx` method beside `refresh_limits_at_run_time`. The next write reads
the target, the minimum and the format again, exactly as after a new snapshot, and the sink the old
target opened is closed as `wiring.rs:763` closes it. Cost: nothing on the write path, which keeps its
one cached comparison. A set of a log key pays one re-read at the next write. Declined: reading the
minimum on every write, which puts a config lookup on every `Core\Log` call to serve a rare set.
A change of `mode.default` drops it too, because a mode flip derives `log.level` and `log.format`.
`log.target` is not a key a program may set, so the target itself never changes this way.

**The pre-push check runs what CI runs.** `PRE_PUSH` runs `gen-attribution --check --check-c-deps`
if the tool takes both flags in one run, or a second row for `--check-c-deps` if not. Cost: the
ledger check's run time on every push, which `bun nv deep` already pays.

**A red is fixed at its cause, and a bound is never the fix.** Stage 2 finds what grew or what was
slow. If the cause is what the host-stack comment says, a frame crossing a page boundary, the session
proves it with the page readings of the frames involved (a count, never a clock) and the bound then
states that margin in its comment. Otherwise the cause is fixed, and the bound goes back to the
tightest value the readings support. The registry reply is the same: find what one reply waits on
under load, such as something built on first use (AGENTS.md § *Code and tests hold on every CI
runner*), and fix it. `BOUND` stays 30 s.

**Lanes.** Stage 1's two items touch disjoint files. Stage 2's two investigations touch disjoint
files too, and a session may hand one to a `reader` subagent to locate before it fixes.

**What stops it.** One attempt per item and two sessions per stage. An investigation that does not
find its cause in one session writes what it measured and ruled out into `### Backlog`, and the next
session goes on from there.

**The goal closes with the registry reply unexplained (my call).** Its two sessions are used, and 110
green runs gave no slow reply to read. So the part of *Reached when* that asks for its cause is not
met, and the goal's `DONE` line says so. Stage 3 gives the backlog entry another owner, as every open
entry gets. Cost: the red may come back once under load before its cause is known. Declined: a third
session of the same runs, and a probe left in the product, which would put a file write on every child
start.

## Stages

### 1. a log key set at run time applies to the next write, and the pre-push check runs the C-dependency ledger

**Split:** none, one session.

- [x] `crates/nvs-runtime/src/ctx/output.rs:627`: a `Ctx` method that drops the cached log target,
  with the doc comment of § *A `log.*` key set or restored*.
- [x] `crates/nvs-stdlib/src/config.rs:384` `nvs_core_config_set` and `Core\Config::restore` below
  it: an accepted change to a `log.` key calls it.
- [x] Rust test in `config.rs`: a write at `Info`, a set of `log.level` to `Debug`, then a `debug`
  write is written. The same for a restore back to the configured level.
- [x] `tests/conformance/config/a-log-level-set-after-a-write-applies-to-the-next-write.nvst:1`: the
  check `log-level-at-run-time` runs it, under `nvs run` and `nvs test`.
- [x] `tools/nv/cmd/ci.ts:342`: `--check-c-deps` runs in `PRE_PUSH`, per § *The pre-push check*.
- [x] `website/src/data/changes.json`: a `fixed` entry for `Core\Config::set` (a log setting changed
  while the program runs applies to the next log line).

### 2. the two reds release-green could not explain have a found cause

**Split:** none, one session. Both run in WSL with `bun nv linux-test`, since the first red is
Linux-only.

- [x] `crates/nvs-cli/src/serve.rs:5750`: the host pages of one waiting request, read frame by frame
  on Linux. The cause of the readings above 11 pages is named in the test's comment and fixed, or
  proved to be a page crossing per § *A red is fixed at its cause*.
- [x] `docs/agent/playbook.md:1209`: the bullet says what was found, or is deleted if the fix removes
  the trap.
- [x] `crates/nvs-cli/tests/registry_build.rs:1346`: what the reply waits on under a whole-tree load
  is looked for, and the test runs ten times by name under `bun nv verify` load, every run under
  `BOUND`. Thirty runs were. The cause of the 30 s reply is **not found**: § *What stops it* moves it
  to `### Backlog` with what was measured.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 2's first two items are done, in `4e938f5d80`: 32 waiting requests add 374 host pages in WSL,
380 before, and the bound stays 12. Its third item ended without a cause: the registry test's 30 s
reply did not come back in 110 green runs, and the first entry of `### Backlog` has the figures. Every
probe is out of the tree.

`4e938f5d80` had left `serve::tests::every_allocation_of_a_served_request_has_a_row` red: it moved two
allocations from `Ctx::new` to `Ctx::in_trace`, and the rows in `crates/nvs-cli/src/serve.rs:6789`
still named `Ctx::new`. The rows name `Ctx::in_trace` now, and the test is green by name. A
`bun nv verify --fast` found it and stopped there, so what it had not run yet has no verdict.

Nightly `50262283050` needs no work now: its Windows red is `start_cost`'s cold code call, whose count
`4e44743ab8` changed later, and its macOS red is in the backlog. No test is expected to go red.
`bun nv site --check review` is red on `website/src/data/changes.json` until stage 3's review.

### Next

Stage 3, the gate stage. No goal follows on the chain, so the pack should name it the full gate:

- Start `looper verify` with `run_in_background`, and fix every red it names in one pass.
- Give each entry of `### Backlog` an owner, since this file is deleted at `DONE`. The two security
  entries and the Miri one come first.
- Do the newcomer review that `bun nv site --check review` wants for `website/src/data/changes.json`.
- Run `bun nv verify --doc`, `bun nv ci --check` and `bun nv close --goal release-backlog`.
- Write in the `DONE` line that the registry reply's cause was not found, per § *Standing decisions*.

### Backlog

- **The registry test's 30 s reply has no found cause, and did not come back.**
  `an_advisory_confirmed_with_a_passkey_is_in_the_feed_at_once` passed `BOUND` once, during a
  whole-tree verify, at `crates/nvs-cli/tests/registry_build.rs:1346`, which any browser request of
  the test reaches. `BOUND` is still 30 s. 80 runs with `bun nv copies` and 30 beside the test step of
  `bun nv verify --fast` were green. The slowest request beside verify was `POST /api/tokens`, 2,101 ms.
  - Of one child process, the creation took at most 58 ms, the wait for a pool thread 40 ms and the
    task's resume 308 ms. The time is in the child: one `nvs registry log append` took 1,382 ms from
    its start to its `main`, and then ran 5 ms. Why a start takes that long was not measured.
  - Ruled out: the write lock (72 ms at most), the webhooks (no row), the scheduled scripts (compiled
    on the blocking pool), and a child that keeps another child's pipe open on Windows. `std` makes the pipe
    ends, starts the child and closes them under one lock.
  - If it comes back, time the same parts in that run: a child's creation, its `main`, its exit and
    the resume.
- **Security, take this first: a `compareTo` runs on an object of another class.**
  `Core\Arr::sort` and `Core\Test::assertEquals` call `compareTo(self $other)` without comparing the
  two run-time classes, which `rule:classes/comparable-is-same-class-only` requires of an ordering.
  With a `Price` (`int $cents`) and a `Label` (`int $size`) in one array, `Price::compareTo` read the
  label's `$size` as `$other->cents` and printed `7`. Two properties of different types were not
  tried. The calls are in `compare_values` (`crates/nvs-stdlib/src/ordering.rs:60`), whose other
  callers are exposed too, and `equals` (`crates/nvs-stdlib/src/test.rs:5458`).
  `is_mixed_core_pair` (`crates/nvs-stdlib/src/instance.rs:1971`) guards only pairs with a `Core`
  class. `is_one_class_pair` beside it is the check the operators make, and `operator_order` in
  `test.rs` uses it. Decide first what a class and its subclass do, since a sort of both runs today.
- `E0401`'s help for `foreach ([...] as string $path)` says a literal array's items are `mixed`,
  then suggests `as var $path`, which compiles to `string`. The help contradicts itself. Found
  while building `route-path-rules`.
- `Core\Zip`'s reader accepts `./a.txt` beside `a.txt`, `a//b.txt` and a control character in a name.
  `extract` then fails safely with an `IOError` on the rename and overwrites nothing. A `ParseError`
  from `directory` (`crates/nvs-stdlib/src/zip.rs`) would say what is wrong with the archive. The
  writer refuses these names.
- `benches/members/core/Zip/stream.scale.nvs` ramps from 64 KiB to 1 MiB (one chunk to sixteen),
  and `--record-perf` still reports `growth: flat`, as it did at 1 to 16 KiB. Linear in chunks is
  what `stream` should show. Check whether the ramp's counts see the `foreach` steps inside
  `Bench::run`, or only the call (`tools/nv/proofs/perf.ts`). The `Core\Zip\Writer` benches use the
  same ramp.
- macOS nightly: `zero_growth`'s `every_request_kind_grows_nothing` stepped 3,283 bytes once on the
  HTTP client kind, readings `[2024326, 2024326, 2024326, 2024326, 2027609]`
  (`crates/nvs-cli/tests/zero_growth.rs:522`, run `50262283050`). Four equal readings and then one
  step is a single event, not a trend. The peer answers `Connection: close`, so the pool keeps
  nothing, and `crates/nvs-stdlib/src/http/` makes nothing on first use. It did not recur in run
  `50278506105`. If it does, take a `blocks` build's report on macOS (`Served::report`), which names
  the thread and site that grew.
- Nightly run `50278506105`, at `f4c80d06e7`, is red on these, and nobody has looked for a cause:
  - Miri, `nvs-stdlib` parts 3, 5, 8, 10, 16, 17 and 18 of 18. The two logs read, 10 and 18, are
    Undefined Behavior: a class descriptor is retagged `SharedReadOnly` through a tag that is gone
    from the borrow stack, at `crates/nvs-runtime/src/object.rs:2731`
    (`a_class_reaches_its_private_member_on_an_instance_of_a_subclass`) and
    `crates/nvs-stdlib/src/json.rs:4231` (`secret_spans_names_each_value_a_secret_property_takes`).
    Take this one first. The other five logs are unread.
  - Linux, `cold_memory`: `a_long_idle_after_many_programs_leaves_the_rest_of_a_few` grows about
    38,960 bytes on x86_64 and aarch64, and `the_first_connection_and_job_leave_nothing_at_the_long_idle`
    grows 40,500 bytes on x86_64.
  - macOS: `a_cancelled_or_limited_request_grows_nothing` grows 2,276 bytes on the cancelled request,
    rising over the readings, and `nvs-lsp`'s
    `a_settle_republishes_only_the_open_documents_whose_diagnostics_changed` gets one publish too many.
  - The job `proofs / linux-x86_64`, whose log is unread.
- A nested `unset` copies the row it removes from, in every class: `lower_unset`
  (`crates/nvs-ir/src/lower/stmt.rs`) retains each row before `ArrayUnset`, so the row has two owners.
  2,000 removals from one row allocated 153 MB and 4,000 allocated 610 MB.
  `an_append_in_a_change_observed_class_copies_no_array` checks only that an observed class allocates
  no more than a plain one there. A runtime call like `Helper::ArrayWriteThrough` would remove in place.
- `bun nv site --check` was red on two checks when last run. `reference` wants an introduction for
  `Core\Zip\Chunks` at `docs/reference/core/Zip-Chunks.md`, and names pages that are not in the built
  site, which needs a `bun nv site --build`. `shots` fails 14 times with "the debug viewer set no cookie
  for its link: 401", and nobody has looked for its cause.
- **Security: `Core\Test::assertSame` takes a `secret` string and prints it when it fails.**
  `assertNotSame` does the same, because `T` is bound to any type. `rule:security/secret-sinks-refuse`
  names a test report as a sink. Decide for every member over `T` or `mixed` at once: refuse it, or
  redact it in `shown` (`crates/nvs-stdlib/src/test.rs`).
- `Reader::part` in `crates/nvs-stdlib/src/xml/selector.rs` prints a refused backslash as `'\\'`,
  because it formats with `{ch:?}`. `xml-a-node-finds-elements-by-a-selector.nvst` pins that text.
- `benches/members/core/Html/parse.nvs` seems never to parse its third input: `$total % 3` is only
  0 or 1. This was read from the code and not run.
- `docs/examples/core/Test-Response/json/02-a-body-that-is-not-json.nvs` calls its body an HTML page,
  and the plain string it echoes is sent escaped. Its output is right.
- `assertLessThanOrEqual` on two `Core\Time\Duration` values makes two allocations of 66 bytes in all
  per check, and the members on numbers make none. The cause is not known.
- The perf record of `lang:testing/assertions` says `growth: unclear`. Its bench has `iterations 256`.
  `assertFalse` and `assertNotSame` settled only with 2048.
- `bun nv scaling --budget` is red on many benches, most of them in
  `benches/members/novis/Spreadsheet-*`: each runs more statements than its share. No check runs it.
