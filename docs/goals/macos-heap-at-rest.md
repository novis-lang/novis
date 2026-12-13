---
looper: 1
title: "the live heap at rest reads the same on macOS as on Linux and Windows"
summary: "Reached when the zero-growth, cold-memory and LSP zero-growth tests are green on macos-aarch64 in a push run, from a fixed cause, and the gap record is deleted."
context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-cli/tests/zero_growth.rs, crates/nvs-cli/tests/cold_memory.rs, crates/nvs-lsp/tests/lsp_zero_growth.rs]
stages:
  - id: 1
    title: "a macOS run says where the bytes at rest come from"
    status: open
    context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-cli/tests/zero_growth.rs]
  - id: 2
    title: "the cause is fixed, and the goal is verified once"
    status: open
    gate: true
checks:
  - id: owners
    stage: 2
    name: "no gap record names this goal"
    run: [bun, nv, owners, --closes, macos-heap-at-rest]
    timeout: 600
  - id: close
    stage: 2
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, macos-heap-at-rest]
    timeout: 900
---

# the live heap at rest reads the same on macOS as on Linux and Windows

## Why

`test / macos-aarch64` is the one red leg of push run 49065972455. The zero-growth tests
(`crates/nvs-cli/tests/zero_growth.rs:409`, `:542`), `cold_memory.rs:1170` and
`crates/nvs-lsp/tests/lsp_zero_growth.rs:388` read a live heap at rest a few hundred bytes off the
earlier rest. The figures change from run to run, and two are negative.
`data/gaps/nvs-cli/on-macos-the-live-heap-at-rest-moves-after-requests.json` records it.
`process-answers` found it in its sweep and moved it here, because a `Core\Process` goal does not fit it.

## Standing decisions

**The bound stays zero.** A test is never loosened to a tolerance on macOS. Either the reading is
wrong on macOS and is fixed, or a real leak is fixed (priority: security and request isolation, since
memory must stay attributable to a request).

**The first stage is a diagnostic, because nothing reproduces off macOS.** The loop has no macOS
machine, so the cause is read from a CI run on `macos-aarch64`, never guessed from Windows.

**The diagnostic is the `blocks` build, in a CI step of its own on the macOS and linux-x86_64
tests legs.** A default
build has no allocation sites, and a backtrace per allocation is too slow and too large to keep in
it (priority: latency and throughput on the request path). So `nvs-runtime`'s `blocks` feature
gained `NVS_BLOCKS_TRACE=all`, a `thread <n> <name>` line per live thread in each dump, and
`blocks::diff`, and the growth tests print that diff beside a kind that grew. The step
`Where the bytes at rest come from (macOS and Linux)` in `.github/workflows/ci.yml` reruns `zero_growth`,
`cold_memory` and `lsp_zero_growth` under it with `continue-on-error`, because under the feature the
live heap counts the backtraces and the cases fail by design. Stage 2 removes the step.

**A session never pushes, so stage 1's run waits on a push.** `main` reaches GitHub only through
`bun nv ci --push` at a full gate, and this goal's full gate is its last stage. A push before the
cause is known is the user's to make, and it is parked as a decision.

**The user pushes `main` once for the diagnostic** (decision d36). The user runs `bun nv ci --push`
by hand, outside a full gate, so a push run has the macOS step. A session still never pushes: it
waits for that run, then reads the step's output in `test / macos-aarch64 (tests)`.

**A push is read from GitHub, never from an answer** (decision d37). The user answered "Pushed",
but `git ls-remote origin refs/heads/main` still gave `16f76a36ba`, 44 commits behind `main`, and
`.agent-tmp/ci/pre-push-green.json`'s last green pre-push is that same commit. So the push did not
reach GitHub, most likely because `bun nv ci --push`'s pre-push checks stopped it. A session checks
`git ls-remote` before it reads any run, and re-parks the wait while the remote lacks `38c888146d`.

**The diagnostic push reached GitHub** (decision d38). `git ls-remote` gives `origin/main` at
`70b5b9c680`, which contains `38c888146d`, and CI push run 49090684369 runs the macOS step.

**That run's step named no site, so the step is fixed and the diagnostic needs one more push.**
`cargo test` stopped at `cold_memory`, the first failing binary, so `zero_growth` never ran.
`cargo test -p nvs-lsp` did not compile, because `nvs-lsp` used `nvs_ext::load` and never named
`engine`. `cold_memory`'s server cases had no dump. Commit `62de98f883` fixes all three: the step
passes `--no-fail-fast`, `nvs-lsp` names `engine`, and `cold_memory` dumps and diffs as
`zero_growth` does. `engine` costs nothing at run time, because every binary that runs the
language server is `nvs`, which links wasmtime already (priority: simplicity). What the default
run of that push read on macOS: `cold_memory`'s unload rounds `-96` bytes, its first connection
and job red, `zero_growth`'s `a_cores_first_request_grows_nothing` `+256`, and the LSP cases
`-116` (a disk change) and `+64` (a close, an edit, `textDocument/hover`). The figures are small
and go both ways, so a reading that includes a lazily freed per-thread block is the first guess
to test, never to build on.

**The second diagnostic push reached GitHub** (decision d39). `git ls-remote` gives `origin/main`
at `97ae38a6fb`, which contains `b7dacadca1`, and CI push run 49097439530 runs the fixed step.

**A session pushes `main` itself when the goal needs a push run** (the user, in session). It runs
`bun nv ci --push`, never a bare `git push` and never a force, and then confirms the push with
`git ls-remote` before it reads a run. No decision is parked for a push.

**Run 49097439530's step ran, and its sites named only the allocator, so the frames are fixed.**
macOS resolves a frame to its bare name, `alloc` or `{closure#0}`, so `own_frames`' path filter
skipped nothing. Commit `608f01f9f9` starts a site past the last `__rust_*` entry and prints 12
frames. What the step did show: in `a_cores_first_request_grows_nothing`, 13 threads are alive at
both readings, and only the endpoint's per-connection threads change (`nvs-reload-answer` and
`nvs-reload-deadline`, 29 and 30, then 45 and 46). The diff nets `+256` bytes, which matches the
default run's figure: untraced blocks of threads 29, 9 and both workers end, and 19 traced blocks
of 1061 bytes start. So the bytes at rest are blocks whose owner changes with each reading's
connection, and the next run names the owner.

**The step runs on linux-x86_64 too** (priority: security and request isolation). That run read
growth on linux-x86_64 as well: `a_cancelled_or_limited_request_grows_nothing` 906 bytes,
`every_reload_kind_grows_nothing`'s stopped compile 692, and `cold_memory`'s first connection and
job 6957. It is green on linux-aarch64 this time. Linux frames have their paths, so the same run
names the site on two platforms. The step costs one `blocks` build on that leg until stage 2
removes it.

**Run 49108409115's sites stopped at each thread's entry closure, so the frames are fixed again.**
`own_frames` took the *last* frame starting with `__rust_`, which is
`__rust_begin_short_backtrace` at the bottom of every thread's stack, and it missed Linux's
`__rustc::__rust_alloc`. Commit `e75a3d4a31` starts a site past the *first* allocator entry,
compared by its last path segment, prints 16 frames, and names the thread of a traced site. What
the run did show, in `a_cores_first_request_grows_nothing` on both platforms: every byte that
differs is on the endpoint's per-reading connection threads (`accept`'s `nvs-reload-answer`,
`bind`'s `nvs-reload-deadline`) or in the bodies of the worker threads (`nvs_host::Worker::start`)
and of a `watchdog::enroll` thread. On macOS the first reading's answer thread had 440 bytes in 6
blocks and the second's 525 in 9; the workers freed 304 bytes in 4 blocks and their bodies
allocated 368 in 5. On Linux std's per-thread `stack_overflow::thread_info` map also moves its
nodes, netting zero. So the reading is not the same size at every reading, as `zero_growth.rs`
assumes, or a worker keeps a per-run block: the next run tells the two apart with the real frames.
The default runs' reds this time: macOS `a_cores_first_request_grows_nothing` `+256`,
`cold_memory`'s `a_first_request_after_an_unload_grows_nothing_on_any_core` `-224` and four LSP
cases; linux-x86_64 `a_cancelled_or_limited_request_grows_nothing`; linux-aarch64 the LSP
`a_disk_change_grows_nothing`.

**The step's language server half runs its two short cases alone.** Under
`NVS_BLOCKS_TRACE=all` `lsp_zero_growth` ran 28 minutes without ending, and the 40-minute step
limit cut it, because every allocation captures a backtrace. `a_disk_change_grows_nothing` and
`open_and_close_grow_nothing` are red on macOS and short (priority: simplicity, one step).

**The DAP hang record is struck** (`bfdc3b0ade`). Every Windows leg of push runs 49097439530 and
49108409115 ran `crates/nvs-cli/tests/dap.rs` green with no `HANG:` line, so the record is a stated
bound in `crates/nvs-cli/src/dap/mod.rs`'s module doc: a hang fails its test in 120 s with the
adapter's frames.

## Stages

### 1. a macOS run says where the bytes at rest come from

**Does:** a failing growth test prints, beside its figure, which threads were alive at each reading
and the live heap by allocation site, so one macOS CI run names the cause.

- [x] The failing assertion's message names the threads alive at both readings.
  - [x] Each dump of a `blocks` build has a `thread <n> <name>` line per live thread.
  - [x] `Served::report` and the LSP case's `growth` print the diff beside a kind that grew.
- [x] It names the allocation sites whose bytes differ between the two readings.
  - [x] `NVS_BLOCKS_TRACE=all` traces every size, and a dump resolves each backtrace once.
  - [x] `nvs_runtime::blocks::diff` sums the live bytes by site, largest first.
  - [x] The macOS tests leg runs the three tests under the feature, in a step that never fails.
- [ ] A push run's `macos-aarch64` log is read, and the cause is written under `## Standing decisions`.
  - [x] A push of `main` with the diagnostic step (the user runs `bun nv ci --push`, d36).
  - [x] A site starts past the allocator on macOS too (`blocks.rs` `own_frames`, `608f01f9f9`).
  - [x] The step runs on linux-x86_64 as well (`7f04bc6bcf`).
  - [x] The step's output is read from the raw job log, `grep -A60 " grew "` (run 49108409115).
  - [x] A site starts past the *first* allocator entry and names its thread (`e75a3d4a31`).
  - [ ] The next push run's sites are read, and the cause is written under `## Standing decisions`.

### 2. the cause is fixed, and the goal is verified once

- [ ] The cause stage 1 named is fixed in the code that makes it.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] A push run is green on `test / macos-aarch64`, and the gap record is deleted.
- [x] The DAP hang record leaves as the standing decision says: fixed from its `HANG:` report, or
  struck in `crates/nvs-cli/src/dap/mod.rs:1`'s prose, and deleted.

## Handoff

### State

Push run 49108409115 (`bc2572f6a6`) ended with every job green except the three tests legs:
macOS, linux-x86_64 and linux-aarch64, each red only on growth tests. Its step's sites stopped at
each thread's entry closure; the standing decision *Run 49108409115's sites stopped* says why and
what the threads showed. This session landed:
- `e75a3d4a31`: `blocks.rs` `own_frames` starts past the first allocator entry, 16 frames, and a
  traced site names its thread; the new unit test and the three old ones run once, green. The
  step's LSP half runs `a_disk_change_grows_nothing` and `open_and_close_grow_nothing` alone.
- `bfdc3b0ade`: the DAP hang record is struck into `dap/mod.rs`'s module doc.

This session then pushes `main` with `bun nv ci --push`, so a CI push run of this handoff's commit
runs the fixed step.

Expected red in that run: the growth tests on the three tests legs (`a_cores_first_request_grows_nothing`,
`a_first_request_after_an_unload_grows_nothing_on_any_core`, `a_cancelled_or_limited_request_grows_nothing`,
the LSP `a_disk_change_grows_nothing`, `open_and_close_grow_nothing`, `every_edit_kind_grows_nothing`,
`every_request_kind_grows_nothing`).

### Next

1. `git ls-remote origin refs/heads/main` must name this handoff's commit; `gh run list --limit 4`
   gives the CI push run. Once it ends, fetch the macOS and linux-x86_64 tests jobs' raw logs with
   `gh api --allow-escape-sequences repos/novis-lang/novis/actions/jobs/<id>/logs` redirected into
   `.agent-tmp/`. Grep `-n " grew "` and read past each line.
2. Read `a_cores_first_request_grows_nothing` first: is the difference on the `nvs-reload-answer`
   thread the reply's own allocations (the reading's size varies, so fix the reading in
   `crates/nvs-cli/src/reload_endpoint.rs` `heap`), or a worker body's per-run block (fix it in
   `crates/nvs-host/`)? Write the cause under `## Standing decisions` and tick stage 1.
3. Stage 2: fix the cause, and remove the step from `.github/workflows/ci.yml`.

### Backlog
