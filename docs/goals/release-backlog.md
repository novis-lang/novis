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
    title: the two reds release-green could not explain have a found cause
    status: done
    context: [crates/nvs-cli/src/serve.rs, crates/nvs-cli/tests/registry_build.rs, docs/agent/playbook.md]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: done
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

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

The full gate's `looper verify` is green on its first run, over everything since the last full gate.
`bun nv verify --doc` names no broken link. The newcomer review of `website/src/data/changes.json` is
done and stamped.

The registry test's 30 s reply has no found cause, per § *Standing decisions*.

### Next

Nothing in this goal. The next goal on the chain is `one-class-ordering-and-secret-reports`.

### Backlog

- Every open entry has an owner: the two security bugs are in `one-class-ordering-and-secret-reports`,
  the nightly reds and the registry reply in `nightly-is-green`, and the rest in
  `small-bugs-of-release-backlog`.
