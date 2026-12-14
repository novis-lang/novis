---
looper: 1
title: "the live heap at rest reads the same on macOS as on Linux and Windows"
summary: "Reached when the zero-growth, cold-memory and LSP zero-growth tests are green on macos-aarch64 in a push run, from a fixed cause, and the gap record is deleted."
context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-cli/tests/zero_growth.rs, crates/nvs-cli/tests/cold_memory.rs, crates/nvs-lsp/tests/lsp_zero_growth.rs]
stages:
  - id: 1
    title: "a macOS run says where the bytes at rest come from"
    status: done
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

**A leak is growth with the run count, and a fixed offset is not one** (the user, 2026-12-14). Exact
zero between two readings at rest is no longer the bar. A reading at rest can sit up to about 1.5 KB
off another from which thread built a record or which per-thread block exists at that moment (macOS
read `-1526`). That offset does not grow with the work done, so it is not a leak. Every per-run leak
still fails, so the bound is not looser (priority: security and request isolation, since memory must
stay O(in-flight); then simplicity, since no fix has to chase a scheduling offset). The shape:
- Each kind runs twice to warm up, and the heap is read at rest after runs 2, 52, 102, 152 and 202.
- The case fails when the reading after run 202 is more than `OFFSET` = 1536 bytes above the reading
  after run 2. The message lists all five readings, so a trend is visible.
- Why 200 more runs: a leak of one 16-byte block per run adds 3200 bytes. With the worst offset
  pulling the other way it still reads 1664, above 1536. A smaller run count does not keep that.
- A case of one event, such as `cold_memory`'s first connection and job, has no run count. It is
  judged by the same `OFFSET` once, and its doc comment says so: a one-time residue is not growth.
- `cold_memory`'s round cases use the same counts if 200 rounds fit the suite's limit. A case whose
  rounds do not fit runs as many as fit, and keeps `16 × extra runs > 2 × OFFSET`, never less.
- The floors `zero-growth-serve` and `zero-growth-lsp` are renamed for what they check
  (`serve-heap-flat-over-runs`, `lsp-heap-flat-over-runs`), and `rule:programs/memory-comes-back-to-its-baseline`'s
  *Every operation grows nothing* paragraph states the shape. Test time is spent on purpose: about 20
  times the runs of before, within the floor's 3600 s. Measured in a debug build on Windows:
  `lsp_zero_growth` 303 s, `zero_growth` 210 s, `cold_memory` 556 s, its walk cases the longest
  at about 9 minutes each. The 200 rounds fit, so every round case takes the same counts.
- `nvs_test::growth` is the one home of `READ_AFTER`, `OFFSET` and the verdict `assert_flat`, so
  the three suites cannot drift apart (priority: simplicity). A planted leak of one 16-byte block
  per `didOpen` read exactly `+3200` (`[1099091, 1099891, 1100691, 1101491, 1102291]`) and failed.
The scheduling-offset items (±64, −4/+156, Windows `+24`, macOS `-402`/`-1526`/`+48`) are dropped
unless the new check still reads them growing with the run count.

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

**The cause on macOS is `std`'s lazily made pthread locks** (push run 49118324087, of
`be6ba778a7`). On macOS `std::sync::Mutex` and `Condvar` allocate their pthread object at the
first lock or wait, 64 and 48 bytes, through `OnceBox` (`std::sys::sync::mutex::pthread`). Linux
uses futexes and Windows SRW locks, so neither allocates, and that is why only macOS reads
small figures in multiples of 48 and 64 that go both ways. A primitive whose first lock can come
before or after a reading at rest is counted at one reading and not at the other. The run's
traced site names one: the watchdog's sweep made two 64-byte locks of `enroll`'s publication
lists (`Mutex<Vec<RunningRequest>>`), which no thread had locked at the first reading. The other
blocks that moved are the same kind on the reading's own answer thread (64- and 48-byte
blocks) and per-run 80- and 64-byte mount entries on each worker, which net zero. The diff printed
12 of its 37 sites, so the rest is unnamed. The fix makes each such lock at the moment its owner
is made, never at a first use that races a reading (priority: security and request isolation,
since the bound stays zero). It is never a tolerance on macOS. In the same run Linux's growth tests
were green in the default pass; its one red was the LSP `incremental` test
`changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one`, which is not this
goal's.

**Run 49127450586 named the second lock: each core's share slot.** With `enroll`'s lock fixed,
macOS read `a_cores_first_request_grows_nothing` `+128`, and its traced diff nets exactly that:
the answer, reload and deadline threads balance, and each worker keeps one 64-byte pthread lock
made by `nvs_server::share::Seat::ready_to_park` on its first park over the share. Commit
`62313b8a33` locks each slot once in `Share::for_cores`, at boot. The same site is in
`cold_memory`'s unload rounds, beside a `notify-rs fsevents loop` thread that each rest makes
anew and the compile check's `watcher` renewal, whose blocks the diff only partly printed. The
step's language server half named nothing again: under `all` its two short cases outlasted the
40-minute limit on both legs. It now runs first and traces only 48, 64, 80, 96 and 144 bytes,
which is the size of every lock and condvar and the figures it reads (priority: simplicity, one
step, no new mode).

**Every lock and channel is `parking_lot`'s and the patched `crossbeam-channel`'s** (the user, in
session, after six push runs found one lock each). On macOS `std`'s `Mutex`, `Condvar` and the
waker of `std`'s and upstream crossbeam's channels allocate a pthread object at the first lock or
wait. The class is fixed in one change. Two ways were weighed:
- (a) `parking_lot`: one atomic word, never allocates, `const` `new`, no first-lock trick, and a
  ban in `clippy.toml` that a new lock cannot slip past.
- (b) keeping `std` and locking each lock where its owner is made. That needs a check no lint can
  express, and an invariant every contributor must remember at each new lock.
(a) is taken (priority: security and request isolation, since the bound stays zero; then
simplicity, since one lint replaces a rule kept by hand). Poisoning goes with it. Nearly every
site recovered a poisoned lock with `PoisonError::into_inner` already. Four did something else
after a panic under the lock, and now go on as usual: `nvs-server` `otlp.rs` `Pending` dropped
and counted a trace, `nvs-host` `tls.rs`'s key log and `nvs-types` `ext_lib.rs` `hand_over`
skipped their write, and `nvs-stdlib` `cache.rs` panicked through an `expect`. A panic there
already ends its request or thread, so carrying on with the data as it is risks nothing more
(priority: simplicity). Channels are in the class too, so `std::sync::mpsc` is banned and
`vendor/crossbeam-channel` puts its waker lock on `parking_lot`, which covers `lsp-server`'s
channels as well. The global allocator's own bookkeeping (`blocks.rs`, `budget/registry.rs`)
keeps `std`'s lock under an `expect`, because a lock whose first park allocates would re-enter
the allocator. `Barrier` stays `std`'s: only tests use it. Every first-lock trick is deleted.

**`parking_lot_core`'s table of parked threads is made at full size** (`vendor/parking_lot_core`).
Upstream makes it at the first park, sized for 3 threads. It makes a larger one at each new peak of
threads that ever parked, and keeps the old one. After the sweep, `cold_memory`'s unload rounds read
`+4128` bytes on Windows: one 64-bucket table, because a later round had one more thread alive than
the first. The patch sizes the first table for 256 threads: 1024 buckets, 64 KiB once per process,
spent on purpose (memory footprint is last). It grows only past 256 threads parked at once.

**That first table lives in static storage, not on the heap** (push run 49159147153). linux-x86_64's
`cold_memory` long idle case read `65568` bytes: the boxed table, 65536 bytes of buckets and its
32-byte header, made at a first park that came after the baseline. `create_hashtable` now writes
the first table into a `static`, so making it allocates nothing the live heap counts. A table grown
past 256 threads is still boxed, and is never freed, as upstream's is. The 64 KiB moves from the
heap to the binary's zeroed data and costs the same (priority: security and request isolation,
since the bound stays zero; then simplicity, since no caller has to park early).

**A channel's waker makes its lists when the channel is made, and the thread's context stays
cached** (dispatch run 49159160864). macOS read `a body edit: 96 bytes`, and the traced diff named
`register_with_packet` on `nvs-reload-check`: upstream crossbeam makes a waker's `selectors` list at
the first blocking operation, 4 entries of 24 bytes. `vendor/crossbeam-channel`'s `Waker::new` now
makes both lists with room for 4. That costs two allocations of 96 bytes per waker when the channel
is made (priority: security and request isolation, since the bound stays zero). The same diff
named the thread's cached `Context`, 48 bytes, made at the thread's first wait. Making one per
wait was tried and declined: on Windows it turned the LSP cases red at ±48, because a context then
lives only while its thread blocks, and a reading at rest does not find every thread blocked. A
cached context is stable once each thread has waited once.

**The round trip is a dispatch, not a push** (the user, in session). `.github/workflows/heap-at-rest.yml`
builds and runs only `zero_growth`, `cold_memory` and `lsp_zero_growth`, the default pass and the
`blocks` pass, on macos-aarch64, linux-x86_64 and linux-aarch64. It is pushed once with
`bun nv ci --push`, and each run after that starts with
`gh workflow run heap-at-rest.yml --ref main`. A full push run waits for the final check. The
workflow is deleted at the end of stage 2.

**`f57415045b` is not the trigger, so it is not reverted.** macOS read `a_disk_change_grows_nothing`
`-402` in push run 49170587076, before it, and linux-aarch64 was red in that case in run
49108409115. inotify reports no folder modify for a write inside it, so its filter changes nothing
on Linux. The disk-change case is read in WSL under CPU load instead, where it is red 15 of 20
runs, and a `blocks` build there names its sites with Linux frames (priority: simplicity, since a
local loop takes minutes and a dispatch takes most of an hour).

**The server frees the last check's lists when it rests** (`0a4e7948d5`). `Graph::check_with`
kept `recomputed` and `fresh` until the next check. A settle freed them, but a refresh of an open
document after a change on disk settles nothing, so how a write was split into turns decided
whether one entry and its path stayed alive. `Documents::rested` frees both at the server's
`Rest::Busy` to `Rest::Returned` step. Both lists are read only right after their check, so no
caller loses them (priority: security and request isolation, since the bound stays zero).

**A record's looked-up names are the index's own copy.** A record the server's thread built shared
its used and missed names with the check output the server's graph keeps, and a worker's record
owned its own, so the bytes at rest depended on which thread built the open entry's record last.
`SymbolIndex::share_looked_up` copies a name new to the index when anything outside the record
shares it. The copy is limited to the `Uses` names: a caller name is shared by every occurrence
of its method and is never posted, so copying it would copy it once per occurrence. It costs one
allocation per new looked-up name of a server-built record, on the indexing path only (priority:
security and request isolation, since the bound stays zero; memory footprint is last).

**Every walk over one parse cache shares one copy of each declared name** (`261ab35600`). A cached
checked output keeps the names of the walk that checked it, so how many copies of one declared name
stayed alive depended on which check last walked each file (the ±64 of `Framework\Helper`).
`nvs_hir::DeclaredNames` is a table the editor's parse cache keeps, and the resolver takes each
declared name from it. `Graph::forget_last_check` frees each name nothing else holds when the server
rests, so the table is as large as the names in use. A name declared again is not allocated again.
A process-wide interner stays declined (`QName`'s doc).

**A disk change is judged by the text its index record was built from** (`efd9c6f6cb`). Under the
run-count check the WSL load loop was red 4 of 20, and every red was a 60 s `wait_for` timeout, not
growth. A trace showed why: `SourceTexts` kept the hash its own event had read, but the turn reads
the file later. A write landing between the two was analysed under the old hash, so the next event
of a write back to that text started no turn, and the server kept diagnostics of a text no longer
on disk. An editor can hit this too, so it is a server fix, not a test one (priority: security and
request isolation, then simplicity). `moved_sources` compares the file with
`SymbolIndex::disk_content`, the hash of the text the last analysis loaded, and keeps nothing
between events. A second event of one write still starts no turn once an open reader's turn has
rebuilt the record. With no open reader, the record waits for the idle turn, so that event starts
a turn that only marks and queues. An event with no path (a rescan) is no longer skipped as one over
unmoved closed sources.

**Every open reader's kept analysis decides the skip too** (`f5ba0ad638`). After `efd9c6f6cb` the
case was still red once in WSL with no load, a 60 s timeout whose one publish was of the empty
`Helper.nvs`. A worker can build a file's record from a later read than the one an open reader's
kept analysis loaded, so the record named the text on disk while the reader showed the text
before, and the next event started no turn. `Documents::readers_loaded` gives the record's hash
to `moved_sources` only when each open reader whose last analysis read the file has that analysis
kept and it loaded the same text. A reader with no kept analysis, after the long idle, never
agrees, so that event starts a turn. It costs one hash of the file per open reader on a watcher
event (priority: security and request isolation, since a stale diagnostic is a wrong answer; the
work is off the request path). After it the WSL load loop was 30 of 30.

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
- [x] A push run's `macos-aarch64` log is read, and the cause is written under `## Standing decisions`.
  - [x] A push of `main` with the diagnostic step (the user runs `bun nv ci --push`, d36).
  - [x] A site starts past the allocator on macOS too (`blocks.rs` `own_frames`, `608f01f9f9`).
  - [x] The step runs on linux-x86_64 as well (`7f04bc6bcf`).
  - [x] The step's output is read from the raw job log, `grep -A60 " grew "` (run 49108409115).
  - [x] A site starts past the *first* allocator entry and names its thread (`e75a3d4a31`).
  - [x] The next push run's sites are read, and the cause is written under `## Standing decisions`.

### 2. the cause is fixed, and the goal is verified once

- [ ] The cause stage 1 named is fixed in the code that makes it.
  - [x] `enroll` locks its publication list once, so its lock is made with the registration.
  - [x] `blocks::diff` prints 48 sites, so a run names every lock that moved.
  - [x] Each core's share slot locks its wake list at boot (`share.rs` `for_cores`, run 49127450586).
  - [x] The step's language server half runs first and traces five sizes, so it ends in its limit.
  - [x] A `blocks` build takes no backtrace on a thread that panics, so the LSP half ends (`739bc73ac7`).
  - [x] The step is removed from `.github/workflows/ci.yml`, and `heap-at-rest.yml` runs it on dispatch.
- [x] No lock or channel in the workspace allocates at its first use, and `clippy.toml` keeps it so.
  - [x] `parking_lot` is a workspace dependency, and `clippy.toml` bans `std`'s locks and channels.
  - [x] `vendor/crossbeam-channel` puts each channel's waker lock on `parking_lot`.
  - [x] Every `std` lock and channel in `crates/` and `benches/` is converted, and each first-lock trick is gone.
  - [x] `vendor/parking_lot_core` makes its table of parked threads for 256 threads at once.
  - [x] `cargo build` and `cargo clippy --all-targets -- -D warnings` are green, and the three tests on Windows.
  - [x] Each channel's waker makes its two lists when the channel is made (`vendor/crossbeam-channel` `waker.rs`, dispatch 49159160864).
  - [x] `vendor/parking_lot_core` passes each futex argument with the type Miri checks (push run 49159147153's Miri reds).
  - [x] `vendor/parking_lot_core`'s first table is static, so a first park allocates nothing (`c29d0f18b6`).
  - [x] A dispatch of `heap-at-rest.yml` is green on macos-aarch64's default pass (dispatch 49170600570).
- [x] `zero_growth`'s `a_cancelled_or_limited_request_grows_nothing` grows nothing on Linux.
  - [x] Green on both Linux legs after the lock sweep, in dispatch 49159160864 and push run 49159147153.
  - [x] Green on both Linux legs again, in dispatch 49170600570 and push run 49170587076.
- [x] The offsets a disk change read in WSL under load are named, and two are fixed.
  - [x] It reproduces in WSL under CPU load (`.agent-tmp/loop-disk.sh`): red 15 of 20.
  - [x] The last check's lists are freed at rest (`Documents::rested`, `0a4e7948d5`).
  - [x] The −80 is named and fixed: a record's looked-up names are the index's own copy (`share_looked_up`).
  - [x] The ±64 is named and fixed: one copy of each declared name per parse cache (`261ab35600`). The loop read 23 of 30 after it.
- [x] The three suites judge growth by the run count, as the standing decision says.
  - [x] One helper reads the heap after runs 2, 52, 102, 152 and 202 and fails above `OFFSET` (`nvs_test::growth`).
  - [x] `zero_growth.rs`, `lsp_zero_growth.rs` and `cold_memory.rs` use it, and each module doc says the shape.
  - [x] A planted leak of one 16-byte block per run turns a case red, and is removed.
  - [x] The rule fragment and the two floor checks are rewritten and renamed.
  - [x] Every red of the loop under the new check is named: a lost disk change, never growth (`efd9c6f6cb`).
  - [x] A skip of a disk event also needs each open reader's kept analysis to agree (`f5ba0ad638`).
  - [x] The WSL load loop (`loop-watch.sh 30 16`) is green 30 of 30.
- [ ] Under a push run's load, the growth tests are green on macOS, Linux and Windows.
- [ ] `.github/workflows/heap-at-rest.yml` is deleted.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] A push run is green on `test / macos-aarch64`, and the gap record is deleted.
- [x] The DAP hang record leaves as the standing decision says: fixed from its `HANG:` report, or
  struck in `crates/nvs-cli/src/dap/mod.rs:1`'s prose, and deleted.

## Handoff

### State

Before this session's push, `origin/main` was `9d4a6eb0d1`. Nightly 49137129601's reds (both
Linux tests legs and macOS) are this goal's growth cases under the old exact-zero check, of
`683af853c5`. The push of the run-count check is what fixes them.

**The lost disk change is fixed twice over.** `efd9c6f6cb` judges an event by the record's text,
and `f5ba0ad638` also needs each open reader's kept analysis to have loaded that text (standing
decision *Every open reader's kept analysis decides the skip too*). Before the second fix, the
disk-change case was red once in WSL with no load. After it, `a_disk_change_grows_nothing` is
green in WSL and the load loop `loop-watch.sh 30 16` is **30 of 30**. Clippy is green.

**The run-count check is built.** `nvs_test::growth` (`crates/nvs-test/src/growth.rs`) has
`READ_AFTER`, `LAST_RUN`, `OFFSET` and `assert_flat`. `zero_growth.rs`'s and `lsp_zero_growth.rs`'s
`growth` read after each run `READ_AFTER` names, and `cold_memory.rs`'s unload rounds and
`walk_rests` do the same over rounds. The one-event cases (`a_cores_first_request_grows_nothing`,
the burst case now named `after_the_long_idle_the_live_heap_is_back_at_the_baseline`, twelve
programs, the first connection and job) are judged by `OFFSET` once. The rule fragment's
*Every operation grows nothing* paragraph and the floor ids `serve-heap-flat-over-runs` and
`lsp-heap-flat-over-runs` say the shape. Build and clippy are green, and all three suites are
green on Windows in a debug build (303 s, 210 s, 556 s). A planted `didOpen` leak read `+3200` and
failed, and is removed.

### Next

1. If the push below has not reached GitHub (`git ls-remote origin refs/heads/main` lacks
   `f5ba0ad638`), run `bun nv ci --push` (edit nothing while it runs) and confirm with
   `git ls-remote`.
2. `gh workflow run heap-at-rest.yml --ref main` once, and read it with the push run. Watch the per-test time on CI: nextest's
   `ci` profile stops a test at 30 minutes, and `cold_memory`'s walk cases take about 9 minutes
   here. A Windows runner several times slower may reach that bound; if so, the case's rounds are
   the cost to cut, keeping `16 × extra runs > 2 × OFFSET`.
3. Green on all three legs: delete `.github/workflows/heap-at-rest.yml` and
   `data/gaps/nvs-cli/on-macos-the-live-heap-at-rest-moves-after-requests.json`, then close: build,
   clippy, this goal's tests by name, `bun nv close --goal macos-heap-at-rest`.

On Windows, `cargo test` without `-j 4` ran out of page file while WSL held memory. Build in WSL
alone, or pass `-j 4`.

No growth test is expected red now. A red is either a real per-run leak or an offset above 1536,
and its message lists all five readings, which tell the two apart.

### Backlog

- `nextest` printed `LEAK` for `lsp_front` `a_planned_replace_waits_for_open_requests` and two
  `lsp_replace` cases on Linux. They passed, and a LEAK result does not fail the run.
- `extension / macos-aarch64` timed out once in `editors/vscode` `shadow.test.js` (push run
  49170587076). Rerun it before reading it as a bug.
