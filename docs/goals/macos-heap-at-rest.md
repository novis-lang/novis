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
- [ ] Under a push run's load, the growth tests are green on macOS and Windows.
  - [x] A watcher burst after `shutdown` is skipped, so `walk.rs` ends cleanly (`d1f2ef8ad5`).
  - [ ] `zero_growth` `a_cancelled_or_limited_request_grows_nothing` on macOS (`-1526`, push run 49170587076).
  - [ ] `lsp_zero_growth` `a_disk_change_grows_nothing` on macOS (`-402`) and Windows (`+24`, 2 of 24 local runs).
    - [x] It reproduces in WSL under CPU load (`.agent-tmp/loop-disk.sh`): red 15 of 20.
    - [x] The last check's lists are freed at rest (`Documents::rested`, `0a4e7948d5`).
    - [x] The −80 is named and fixed: a record's looked-up names are the index's own copy (`share_looked_up`).
    - [ ] The two `Framework\Helper` names the open entry's kept resolution declares at one reading only are fixed (±64).
    - [ ] The ±4 / +156 source, which run 1's diff cut at 48 sites, is named and fixed.
    - [ ] The WSL loop is green 30 of 30.
  - [ ] `lsp_zero_growth` `every_edit_kind_grows_nothing`'s body edit and `cold_memory` `walks_of_other_files_leave_the_rest_where_it_was` on Windows.
- [ ] `.github/workflows/heap-at-rest.yml` is deleted.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] A push run is green on `test / macos-aarch64`, and the gap record is deleted.
- [x] The DAP hang record leaves as the standing decision says: fixed from its `HANG:` report, or
  struck in `crates/nvs-cli/src/dap/mod.rs:1`'s prose, and deleted.

## Handoff

### State

`origin/main` is `9d4a6eb0d1`; local `main` is ahead, not pushed. Nightly 49137129601 is of
`683af853c5`, before the lock sweep, and its nine reds are all this goal's growth cases.

**The −80 is fixed (`share_looked_up` in `crates/nvs-lsp/src/index.rs`).** It was not a stale
result. With 40 frames the traced run showed almost every block of the open entry's (`Part1`)
record on a worker (thread 12) at the first reading and on the server thread (`absorb`) at the
second. Only two missed names had no counterpart: `Framework\Part1::Helper`
(`lower::resolve_name_type`) and `Framework\Part1::name` (`note_lookup`, found in `Base`).
`LookedUp::of` clones the check's `Uses` names, and the server's graph keeps that check output
(`nvs_types::partial`, `kept.uses`), so a server-built record shared them and a worker's owned
them. A looked-up name new to the index is now copied when anything outside shares it. With the
fix the traced loop (`TRACE=32,40`) has had no −80 run in 30, where it was 2 of the first 9 before. 27 runs balance at `+31`, and 3
read `+95`, the ±64 below. `cargo clippy --all-targets -- -D warnings` is green.

**The ±64 is the open entry's kept resolution, and it is the next slice** (`.agent-tmp/odd-5.txt`,
`+95` = `+31` `+64`). Two 32-byte `QName`s (`Framework\Helper`, 16 bytes of header) from
`Resolver::declare` ← `collect_declarations` ← `resolve_program_linted` ← `document::resolve_lent`
← `analyse_lent` ← `index::analyse_entry` ← `SymbolIndex::absorb` ← `refresh` ← `server::reanalyse`,
on the server thread, alive at one reading only. `resolve_lent` takes `lent` from
`reads.lender_for(key).declaring()`: a file the lender declares is not declared again. So
whether `Helper` is declared afresh depends on the lender's record at the moment `absorb` ran,
which a worker's turn may replace later. The `MemberResolver`/`NameSet` 40-byte pair and
`MethodCalls::clone` ±64 net zero beside it.

### Next

0. The loops. `bun nv linux-test --test lsp_zero_growth a_disk_change_grows_nothing` builds the
   test binary, then `MSYS_NO_PATHCONV=1 wsl -e sh /mnt/e/mwl/.agent-tmp/loop-disk.sh 30 16` runs
   it 30 times beside 16 busy loops. `bun nv linux-test --features nvs-lsp/blocks` with the same
   test builds the traced binary (it then fails on its dump folder, which the script makes), and
   `MSYS_NO_PATHCONV=1 wsl -e env TRACE=32,40 sh /mnt/e/mwl/.agent-tmp/loop-traced.sh 30` prints
   each run's site total and keeps an unbalanced run as `.agent-tmp/odd-<n>.txt`. At most 8
   sizes; few sizes keep the default build's timing. Check the hash path in `loop-traced.sh`.
1. A deep site needs more than 16 frames: raise `SITE_FRAMES` in `crates/nvs-runtime/src/blocks.rs`
   to 40 in a scratch change for the traced build, and set it back before committing.
2. The ±64: read `resolve_lent` (`crates/nvs-lsp/src/document.rs`, `lender_for`, `declaring()`)
   and how a lender's `declaring` list is built and changes when `Helper` changes on disk
   (`index.rs`, grep `fn declaring` and `lender_for`). Check which way round the two readings go:
   the lender lists `Helper` at one reading and not the other, or `Helper`'s record is waiting
   (`rows_before`) when `absorb` ran. Two fixes to weigh: (a) the kept resolution never depends
   on the lender's list for the size of what it keeps, so a lent declaration is copied as a
   declared one would be (the same pattern as `share_looked_up`); (b) when the lender's record
   changes after the open entry's `absorb`, the open entry is queued again, so the kept
   resolution is rebuilt from the lender's current list. (b) also fixes a resolution that read a
   stale list, so take it if the lists differ in content; (a) if only the sharing differs.
   Record the choice. Then loop `TRACE=32,40` (and `64,96` once) until no run is off balance.
3. The −4: rerun `loop-traced.sh` with `TRACE=156,160,152,148` (and other sizes near them) and
   read the unbalanced run's sites. If the 48-site limit cuts them again, raise it in
   `nvs_runtime::blocks::diff` for the run.
4. Then `loop-disk.sh 30 16` must be green 30 of 30. Commit each fix, then `bun nv ci --push`
   (edit nothing while it runs), confirm with `git ls-remote`, and `gh workflow run
   heap-at-rest.yml --ref main`.
5. macOS `+48` (`a plain page`, `nvs reload`): look for a `std::sync` lock or `Condvar` left in a
   dependency the server's request path reaches (`cargo tree -e normal -p nvs-cli`, then grep the
   vendored and registry sources the request path calls). `clippy.toml` bans only our own code's.
6. The Windows `+24` is not a kept record the index keeps. The next places to count are the kept
   `Analysed` values in `Documents` and the parse cache (`parse_cache::Made`) that `run_jobs`
   returns. Count them with a test-only atomic read beside `at_rest`, never with a print. Loop the
   plain case until red, about 1 in 12.
7. Once a push run is green on `test / macos-aarch64` and a dispatch on all three legs: delete
   `heap-at-rest.yml` and the gap record, then close: build, clippy, this goal's tests by name, and
   `bun nv close --goal macos-heap-at-rest`.

Expected red until the fixes land: `lsp_zero_growth` `a_disk_change_grows_nothing` on every
Linux and macOS leg under load, `zero_growth` `a_scheduled_job_grows_nothing` and `cold_memory`
`a_long_idle_after_many_programs_leaves_the_rest_of_a_few` on macOS, and `cold_memory`
`walks_of_other_files_leave_the_rest_where_it_was` on Windows.

### Backlog

- `nextest` printed `LEAK` for `lsp_front` `a_planned_replace_waits_for_open_requests` and two
  `lsp_replace` cases on Linux. They passed, and a LEAK result does not fail the run.
- `extension / macos-aarch64` timed out once in `editors/vscode` `shadow.test.js` (push run
  49170587076). Rerun it before reading it as a bug.
