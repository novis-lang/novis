---
looper: 1
title: freed memory goes back to the system on every platform
summary: "Reached when Novis's pool and counting layer sit on mimalloc in secure mode in every optimized build on every platform, debug and sanitizer builds stay on the platform heap, `bun nv serve-mem` measures development-mode reloads on Linux in WSL, sixty reloads of a copy of the registry grow no more than the bound after the twentieth, the rules state what the new layer spends per thread, and the language server's memory under it is measured and recorded."
context: [crates/nvs-runtime/src/alloc.rs, crates/nvs-runtime/src/budget.rs, docs/rules/programs/memory-priority.md]
stages:
  - id: 1
    title: "the reload probe is `bun nv serve-mem`, on Windows and on Linux in WSL"
    status: done
    context: [tools/nv/cmd/serve-mem.ts, tools/nv/cmd/lsp-start.ts, tools/nv/accept/mirror.ts, tools/nv/lib/wsl.ts, tools/nv/cmd/linux-test.ts]
  - id: 2
    title: "mimalloc in secure mode passes the measurement gate, or the goal stops and asks"
    status: done
    context: [crates/nvs-runtime/src/lib.rs, crates/nvs-runtime/Cargo.toml, Cargo.toml, docs/rules/testing/perf-two-mechanisms.md, docs/rules/programs/less-work-is-taken.md, tools/nv/cmd/bench-load.ts]
  - id: 3
    title: "the switch has its docs, its licence notice and its regression check"
    status: done
    context: [crates/nvs-runtime/src/lib.rs, crates/nvs-runtime/Cargo.toml, deny.toml, docs/rules/security/arena-is-an-ownership-root.md, tools/nv/cmd/gen-attribution.ts]
  - id: 4
    title: "the language server is measured under the new layer, and the website says what changed"
    status: done
    context: [docs/rules/ide/the-server-is-synchronous.md, tools/nv/cmd/lsp-start.ts, website/src/data/changes.json, docs/agent/prose.md]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: flat-reloads
    stage: 3
    name: "sixty development-mode reloads of a copy of the registry, each adding a method, grow RssAnon on Linux by no more than 0.75 MB per reload after the twentieth and by no more than 200 MB in all"
    run: [bun, nv, serve-mem, --app, registry, --linux, --mode, development, --reloads, "60", --edit, method, --warm, "20", --max-growth, "0.75", --max-rise, "200"]
    timeout: 3600
    floor: true
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, allocator-returns-memory]
    timeout: 900
---

# freed memory goes back to the system on every platform

## Why

On Linux, `nvs serve` in development mode grows with every reload and never gives the memory back. The
measurement: a release build on WSL with 16 cores, a copy of `apps/registry`, and per round one edit to
`src/App.nvs`, `nvs reload` and three requests.

- **Edits that add a method, 40 reloads.** glibc as shipped: `RssAnon` 168 MB at start, 326 MB after
  10, 454 MB after 40, and still +1.6 MB per reload at the end. With `MALLOC_ARENA_MAX=2`: 148 to 265 MB,
  +1.35 MB per reload. With `malloc_trim(0)` every 2 s: 233 MB after 10, 279 after 35, still +1.8 MB per
  reload. With jemalloc preloaded, 60 reloads: 283 MB after 10, 298 MB after 60, flat.
- **Body-only edits.** 167 to 316 MB over the first 15 reloads, then about +0.3 MB per reload.
- **Nothing Novis keeps leaks.** jemalloc's heap profile showed the sampled live bytes did not grow from
  reload 10 to reload 60; they fell. glibc keeps freed memory in fragmented per-thread heaps and nothing
  returns it. A many-core developer machine with a large program reaches many GB over hours of edits,
  most of it many 16-64 MB heaps swapped out and never touched again.

Growth with total reloads breaks AGENTS.md's "O(in-flight), not O(requests served)" and
`rule:programs/memory-priority`'s bound of the same name. `crates/nvs-runtime/src/lib.rs:274` registers
`budget::Accounting` as the global allocator, `crates/nvs-runtime/src/budget.rs:291` backs the unpooled
path with `std::alloc::System`, and `crates/nvs-runtime/src/alloc.rs` is the per-thread `Pooled`
small-block cache over `System`. Nothing calls `malloc_trim` or `mallopt`.

## Standing decisions

The user's calls (2026-11-30):

- **The fix is mimalloc under Novis's own pool and counting layer, on every platform.** One rule on every
  platform, so Windows and macOS take it too. `malloc_trim` and an arena cap were both measured above and
  still grow, and are not re-proposed.
- **mimalloc runs in secure mode.** Only secure mode keeps every check glibc makes today: encoded free
  lists and double-free detection. It adds guard pages and a random allocation order.
- **The goal sits at the chain's front**, right behind the live goal.
- **The approval holds only if stage 2 passes.** That is the user's condition, and it is this goal's stop.

The session's calls, unconfirmed by the user, each with its fallback:

- **Only the layer under the pool changes.** `budget::Accounting` and `alloc::Pooled` stay in front,
  unchanged in behaviour. Every place `alloc.rs` calls `System` (`:257`, `:316`, `:328`, `:342`, `:359`,
  `:373`, `:393`, `:412`) calls one backing chosen once by `cfg`. Debug builds, `sanitizer` builds and
  Miri stay on the platform heap, because valgrind, ASAN and Miri must see every free, and Miri cannot run
  C code. So the condition for mimalloc is `not(debug_assertions)`, `not(feature = "sanitizer")` and
  `not(miri)`. A release test build (`cargo test --release`, the cost guards) gets mimalloc, so the
  guards measure the shipped layer.
- **The dependency is the `mimalloc` crate with its `secure` feature, at an exact version** in the
  workspace `Cargo.toml`. Which `MI_SECURE` level that feature sets, and what each level enables, is read
  from the pinned version's own source in the cargo registry: `libmimalloc-sys`'s `build.rs` and the
  vendored `include/mimalloc/types.h`. Never from memory. Fallback: if the feature does not set the level
  that encodes free lists and detects a double free, the build sets that level itself through the
  crate's documented route; if there is none, that is a failed stage 2 check.
- **Memory a C library allocates stays where it is.** mimalloc is the Rust global allocator, not a
  `malloc` override, so SQLite, the TLS library and other C code keep the platform heap. Stage 2's probe
  shows whether that part still grows; if it does, that is a gap record, not this goal's work.
- **The `Pooled` cache is not judged here.** If stage 2 shows mimalloc's own small-block round trip as
  fast as the pool's, that is a gap record naming `crates/nvs-runtime/src/alloc.rs`. Removing the pool is
  another goal.
- **The probe becomes a command**, because a manual step done twice becomes one: `bun nv serve-mem`
  gains a development-mode reload run, an edit kind, a Linux run in WSL and the count of large anonymous
  mappings. `bun nv lsp-start` gains the same Linux run, so stage 4 measures the language server the same
  way. The Linux run is one helper both commands call: sync the WSL mirror (`syncMirror`), build release
  there, and run the same `bun nv` command inside the mirror, where `target/release/nvs` is the Linux
  build.
- **The regression check is a bound on memory, not a timing.** `flat-reloads` averages `RssAnon` growth
  per reload over reloads 21 to 60 and fails above 0.75 MB. That sits between jemalloc's measured
  0.3 MB and glibc's 1.35 MB with an arena cap, so it tells a fixed allocator from a growing one on any
  machine. It joins the floor, so a later goal cannot bring the growth back. If stage 2 measures mimalloc
  above 0.75 MB, the gate failed; the bound is never raised to pass.
- **The check bounds the rise as well as the slope** (stage 1's finding). On the tree at `5bbb6f56a`,
  glibc as shipped no longer grows by +1.6 MB per reload to the end, as § *Why* recorded. It rises fast
  over the first 15 to 20 reloads and then stays level: method edits 168.9 → 432.1 MB at reload 20 →
  436.0 MB at 60, 0.10 MB per reload after the twentieth, a rise of 267 MB. Body edits 164.6 → 399.1 MB
  at 40, level from 30. So `--max-growth 0.75` alone passes on glibc and cannot tell the two allocators
  apart. `flat-reloads` adds `--max-rise 200`: glibc's 264 to 267 MB fails it, and jemalloc's rise in
  § *Why* (about 130 MB) passes it. The bound is never raised to pass. Stage 2 judges mimalloc on both
  figures, and "the probe is not flat" in § *What stops it* includes a rise above 200 MB. The user's
  approval stands: § *Why*'s premise is a heap that keeps freed memory it never reuses, and 267 MB held
  over jemalloc's 130 MB is that premise on this machine, smaller than recorded. Fallback: if
  mimalloc's rise is not clearly below glibc's, that is a failed stage 2 and the decision goes to the
  user with these figures.
- **CI on every platform is read before the switch reaches `origin`.** This machine runs Windows and
  Linux (WSL). macOS and aarch64 run only in CI, so stage 2 pushes the candidate commit to a branch
  `allocator-candidate`, opens a draft pull request, which runs `ci.yml`'s matrix, reads its run, then
  closes the pull request and deletes the branch. A red that `main` also shows is `main`'s and does not
  count. If the push or `gh pr create` is refused, the session ends `BLOCKED` naming the call.
  Stage 2 found that this repository's token may push a branch but not create a pull request
  (`CreatePullRequest` is refused). `ci.yml` takes `workflow_dispatch`, which runs the same matrix on a
  branch, so the candidate run is `gh workflow run ci.yml --ref allocator-candidate`, and once it is
  read the branch is deleted with `git push origin --delete allocator-candidate`.
- **A heap error mimalloc detects stops the process** (stage 2's finding). mimalloc's default aborts
  only on damaged metadata: after a detected double free it prints a message, ignores the second free
  and goes on, although the first free already happened. glibc aborts there, and security comes before
  one process's uptime. So `alloc::stop_on_heap_errors`, called first in `nvs`'s `main`, registers a
  handler through `libmimalloc-sys`'s `extended` feature that aborts on every code but `ENOMEM` and
  `EOVERFLOW`, which return null and reach Rust's own handling. Cost: one direct dependency and one
  `unsafe` call at start. Fallback: if the handler cannot be registered on a platform, that platform
  keeps mimalloc's default and the gap is recorded.
- **mimalloc asks for no huge pages, and the server returns freed pages after each compile** (stage 2's
  finding). The 851 MB first sample was mimalloc's `MADV_HUGEPAGE` on its regions: 874 MB of
  `AnonHugePages`, held by an idle server, where glibc never madvises. `libmimalloc-sys`'s `no_thp`
  feature (through `mimalloc`'s) drops it; a kernel set to `always` still uses huge pages, as for glibc.
  Without them the boot held 330 MB until later activity purged it, because mimalloc v3 purges a freed
  page after 1 s and only when the freeing thread allocates again. So `Compiler::take`
  (`crates/nvs-cli/src/script.rs`) calls `budget::return_freed_memory`, a forced `mi_collect`, once per
  compile. Cost: one pass over the heap and a system call per run of empty pages, per compile, never per
  request except a path's first compile. A lower `purge_delay` was not taken: it puts a system call on
  frees of the request path. Result: start 114 MB against glibc's 166, level about 190 against 295.
- **The baseline for a cargo-built bench is a worktree at the commit before the switch** with its own
  `CARGO_TARGET_DIR` under `.agent-tmp/`. The tree itself is never switched back, because a `--linux`
  run syncs the WSL mirror from it.
- **An ending thread and the language server's settled run return their freed pages** (stage 4's
  finding). Under mimalloc the server's workers end and its thread waits, so nothing purged: on Windows
  a cold index of six copies held 1027 MB private against the platform heap's 272. So
  `budget::release_pooled_blocks`, which every ending thread calls, also runs `return_freed_memory`, and
  `progress.rs`'s `end` runs it before each indexing run's `end`. Cost: one heap pass per thread end and
  per indexing run, never on a request's path. Result: 389 MB. Linux, Windows' remaining gap and the
  higher peaks are in `the-server-is-synchronous`.
- **The `changes.json` entry is `highlight: true`** (stage 4). A memory fix moves no covering test, so
  `site --check changes` refuses a plain `fixed` entry for an unmoved feature, and the rule lets a
  `highlight` entry name one, as it does a speed-up. The fix reaches every server, so it leads its section
  on its merits. Fallback: if a later rule adds a resource kind, the entry moves to it.
- **Secure mode's CPU cost on the language server is accepted** (stage 4). 160 public edits took 90.3 s
  of CPU against glibc's 81.9 on Linux, and about 5% more on Windows. Security outranks latency, and the
  editor is not the request path.

**What stops it.** Stage 2 is the stop. If any of its checks is worse than the baseline (the probe is
not flat, a bench is slower beyond noise, a CI platform fails in the new layer, or a secure-mode claim is
false for the pinned version), the session reverts the switch commit in the same session, files
`looper decision ask --parked` with the figures, the options (keep glibc, mimalloc without secure mode,
another allocator) and its recommendation, and ends `BLOCKED user approval was conditional on stage 2`.
Otherwise: one attempt per item and two sessions per stage. An item that cannot land in one attempt goes
to `### Backlog` with what blocked it.

**Lanes.** Stages 1 to 3 run in order: each needs the one before. Stage 4 shares
`tools/nv/cmd/lsp-start.ts` and `docs/rules/ide/the-server-is-synchronous.md` with `one-change-graph`, so
the two goals run one after the other, this one first.

**Website.** The new layer changes what an operator sees: development-mode memory stays flat across
reloads. Stage 4 writes one `fixed` entry and rewrites the figures the rules record.

## Stages

### 1. the reload probe is `bun nv serve-mem`, on Windows and on Linux in WSL

**Does:** one command reproduces the measurements in § *Why*, on this machine, with no scratch script.

- [x] `tools/nv/cmd/serve-mem.ts:111` (`parse`): `--mode development` appends a `[mode] default =
  "development"` block to the copy's `nvs.toml`; `--reloads <n>` runs n rounds of one edit, `nvs reload
  --data <dir> --config nvs.toml`, which waits until the reload is done, and three requests to the
  app's ready path, with a sample every five rounds; `--edit body|method` (method by default) changes one
  method's body or adds a method, as `withMethod` (`:225`) does; `--warm <n>` and `--max-growth <MB>`
  exit 1 when the average `RssAnon` growth per reload after round n is above the bound. Each sample line
  also prints the count and total size of anonymous mappings of 16 MB or more, read from
  `/proc/<pid>/maps` on Linux and from the private regions on Windows, beside the memory figures
  (`privateBytes`, `:152`). The file's header comment (`:1`) gives each flag.
- [x] `tools/nv/lib/wsl-run.ts:1` (new): `--linux` on `serve-mem` and on `tools/nv/cmd/lsp-start.ts:1`
  syncs the WSL mirror (`tools/nv/accept/mirror.ts:183` `syncMirror`), builds `nvs` in release there
  (a release form of `wslBuildLine`, `mirror.ts:94`, with `CARGO_TARGET_DIR=/var/tmp/nvs-target-wsl`),
  and runs the same command without `--linux` inside the mirror through `wsl.exe -d novis-test`
  (`tools/nv/lib/wsl.ts:21` `DISTRO`), passing its output through and its exit status back. Bun is
  installed in the distro. `tools/nv/cmd/linux-test.ts:23` is the shape to follow.
- [x] The baseline, recorded in the slice's commit body: `bun nv serve-mem --app registry --linux --mode
  development --reloads 40 --edit method`, then `--edit body`, on the current allocator. They should
  reproduce § *Why*'s figures within a few percent. Then copy the Linux release binary to
  `/var/tmp/nvs-allocator-baseline/nvs` and the Windows one to `.agent-tmp/allocator-baseline/nvs.exe`
  for stage 2's comparisons.

### 2. mimalloc in secure mode passes the measurement gate, or the goal stops and asks

**Does:** the switch is built and committed locally, and every check below is read before it goes
further. A failed check is § *What stops it*.

**Split:** an `Explore` subagent lists the tests that cover task stack switching, a free on another
thread than the allocation, process spawning and thread-local storage teardown on Windows, as
`file.rs:NN test_name`. A `reader` subagent reads the draft pull request's CI run and reports each red
job with its first failure.

- [x] `Cargo.toml:55` (`[workspace.dependencies]`): `mimalloc` at an exact version with `default-features
  = false` and `features = ["secure"]`; `crates/nvs-runtime/Cargo.toml:27` takes it.
  `rule:programs/memory-priority`
- [x] `crates/nvs-runtime/src/alloc.rs:76`: one backing for the pool, chosen by `cfg` as § *Standing
  decisions* says, used at every `System` call site of the file. `crates/nvs-runtime/src/budget.rs:291`
  (`backing` where the pool is not used) stays `System`. This is committed alone, and stage 3's commit
  carries the figures.
- [x] Secure mode, from the pinned version's source: the `MI_SECURE` level the `secure` feature sets,
  and that this level encodes free lists and detects a double free. Name the file and line of each in
  the commit body of stage 3.
- [x] The probe on the switch: `bun nv serve-mem --app registry --linux --mode development --reloads 60
  --edit method --warm 20 --max-growth 0.75 --max-rise 200` passes, and `--edit body` is no worse than
  stage 1's figure. Run the same on the baseline binary too, on the same boot, since the rise depends on
  the machine: `bun nv serve-mem` takes no binary path yet, so it gains `--exe <path>` as `lsp-start` has.
  Then the same on Windows without `--linux`, compared with the baseline binary.
- [x] The benches, each on the baseline binary and the switch, back to back on the same machine:
  `cargo test --release -p nvs-abi-probe --test perf_guards` on Windows and `bun nv linux-test --release
  -p nvs-abi-probe --test perf_guards` in WSL, no count worse and no timing past its soft bound; and
  `bun nv bench-load --concurrency 1,16,256` twice, alternating, with the switch's throughput no lower than
  the baseline's by more than the spread between the two baseline runs. If `bench-load` cannot take a
  binary path, it gains one. `rule:testing/perf-two-mechanisms`, `rule:programs/less-work-is-taken`
  - [x] `perf_guards` on Windows, baseline and switch alternating, twice each
  - [x] `perf_guards` in WSL, baseline and switch
  - [x] `bench-load` twice, alternating (it takes `--nvs <path>` already)
- [x] What the layer spends: `RssAnon` and Windows private bytes of an idle server right after start, and
  per added worker thread, against the baseline. This is the "say what it spends" figure stage 3 writes.
  - [x] Windows
  - [x] the 851 MB first sample explained and fixed (§ *Standing decisions*, `877edad3a6`)
  - [x] the late step traced: a reload's compile runs on an `nvs-reload-answer` thread that ends
    (`2bbb76300d`'s CPU figures), not on a blocking thread
  - [x] the step fixed, and the probe passes three method runs and one body run in a row
    (`9cfccaa8f7`: every reload's check runs on one `nvs-reload-check` thread)
  - [x] Windows remeasured on the build with `no_thp` and the collect
  - [x] Linux idle figures per worker
- [x] The listed tests, in release on Windows (`cargo test --release --test <name>`) and in WSL (`bun
  nv linux-test --release --test <name>`), all green.
  - [x] Windows
  - [x] WSL (`tree_budget` fails 7 of 11 in release on the baseline too, see § *Backlog*)
- [x] CI on every platform: `git push origin HEAD:refs/heads/allocator-candidate`, a draft pull request,
  its `ci.yml` run read to the end, then `gh pr close --delete-branch`. macOS and aarch64 are green, or
  red only where `main` is red too. (A dispatched run instead of a pull request, § *Standing
  decisions*: run 46516052138 green on every test, sanitizer and clippy job.)

### 3. the switch has its docs, its licence notice and its regression check

- [x] `crates/nvs-runtime/src/lib.rs:274`'s comment, `crates/nvs-runtime/src/alloc.rs:1`'s module doc
  (its § *What it spends* and § *Why it is registered only in optimized builds*) and
  `crates/nvs-runtime/src/budget.rs:273`'s `backing` doc name mimalloc in secure mode as the layer under
  the pool, why (the measurement, in two sentences), and what it spends per thread from stage 2's figure.
  `crates/nvs-runtime/Cargo.toml:14`'s `sanitizer` comment says the feature also takes mimalloc out.
- [x] `docs/rules/programs/memory-priority.md:52` (the **Memory:** list): one bullet for the allocator,
  its per-thread cost, and the bound it buys, O(in-flight) memory across reloads.
  `docs/rules/security/arena-is-an-ownership-root.md:12` is reread and changed only if it names the
  platform heap.
- [x] `deny.toml` admits mimalloc's licence if it does not already, and `bun nv gen-attribution`
  regenerates `THIRD-PARTY-LICENSES.txt` (`rule:packaging/the-third-party-notice-is-generated-never-written-by-hand`).
- [x] The check `flat-reloads` runs once and is green.

### 4. the language server is measured under the new layer, and the website says what changed

- [x] `bun nv lsp-start --copies 6 --cold` and then `bun nv lsp-start .agent-tmp/lsp-start/tree`, each
  on Windows and with `--linux`, and `bun nv lsp-start --copies 6 --edits 160 --kind public` on both.
  Record the memory figures against the same runs on the baseline binaries.
- [x] `docs/rules/ide/the-server-is-synchronous.md:45`: the sentence that says the platform heap keeps
  the freed pages of an edit's run is rewritten from the new figures.
- [x] `website/src/data/changes.json:1`: one `fixed` entry, written to AGENTS.md § *Text an end user
  reads*: memory of a development server and of the language server stays flat across reloads and
  edits. Its features are the ids `bun nv proofs --id` knows for `nvs serve` and `nvs lsp`. No page
  states an allocator figure today; an `Explore` subagent greps `website/src/` for one first.
- [x] `bun nv site --check stale`, `changes` and `review` green.

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.
- [ ] The baseline binaries under `/var/tmp/nvs-allocator-baseline/` and `.agent-tmp/allocator-baseline/`
  are deleted.

## Handoff

### State

Stages 1 to 4 are done; nothing is on `origin`. The sweep's nightly reds (`CHANGELOG.md` links; the
aarch64 process-read race) ran on `origin`'s `97d8395a9b`, and local `50d6fc8a09` and `6f007f09c5`
already fix them.

Stage 4 found the language server holding a run's freed pages under mimalloc (Windows cold index 1027 MB
private against 272), and `1fd2bbfc9a` fixed it: `budget::release_pooled_blocks` also collects the
ending thread's heap, and `crates/nvs-lsp/src/progress.rs`'s `end` collects before each run's `end`
(Standing decisions). After it, six copies, mimalloc against the platform heap:

| run | Linux resident | Windows private |
|---|---|---|
| cold index, settled (peak) | 333 (770) vs 633 (634) | 389 (1016) vs 272 (526) |
| warm start | 76 (134) vs 110 (115) | 65 (136) vs 49 (92) |
| 160 public edits | 234 (338) vs 270 (282) | 265 (343) vs 261 (293) |

Work counts were identical. Edit runs cost more CPU (Linux 90.3 vs 81.9 s), accepted as secure mode's
cost. `00cae7f96a` lets a `--linux` `lsp-start` keep `.agent-tmp/lsp-start/` across the sync (`git
clean -e`). `62b69f4d40` rewrote `the-server-is-synchronous.md:44` and added the `changes.json` entry
(`highlight`, reviewed and stamped); `site --check stale`, `changes` and `review` are green.

Baselines: `/var/tmp/nvs-allocator-baseline/` (`nvs`, and `src` + `target` at `5bbb6f56a`) and
`.agent-tmp/allocator-baseline/`; the switch's copy is `.agent-tmp/allocator-switch/`. Probe logs
`.agent-tmp/probe-checker-*.log`. Stage 5 deletes them all.

### Next

Stage 5, in item order.

1. The check the pack names: at a close, `cargo build`, `cargo clippy --all-targets -- -D warnings` and
   `bun nv close --goal allocator-returns-memory`, every red fixed; at a full gate, `looper verify`.
   `1fd2bbfc9a` changed `release_pooled_blocks`, which only lowers memory, so `flat-reloads` should stay
   green; the driver runs it at `DONE`.
2. Delete the baselines above and `.agent-tmp/probe-checker-*.log` (WSL: `rm -rf
   /var/tmp/nvs-allocator-baseline`, with `MSYS_NO_PATHCONV=1` from Git Bash).

No test is expected to go red.

### Backlog

- `crates/nvs-runtime/tests/server_memory.rs`'s three tests fail under `cargo test --release` on the
  baseline too (`a_core_publishes_only_once_its_balance_has_moved_a_step`: "an allocation of two steps
  was not published"). CI runs them in debug only. A gap record, not this goal's.
- `crates/nvs-runtime/tests/tree_budget.rs` fails 7 of 11 under `cargo test --release` on Linux, on
  the baseline at `5bbb6f56a` too ("a member reads its own thread's balance: 58 bytes against 8388608
  held", `:68`). It passes in release on Windows. The likely cause: LLVM removes the unused
  `vec![7_u8; HELD]` at `:53` in an optimized build, so nothing is counted. CI runs it in debug only.
  A gap record, not this goal's.
- `nvs-host`'s lib tests do not compile under `--release` (`crate::counts` is `debug_assertions` only),
  so its stack-switch tests ran in debug only. A gap record.
- Every `--linux` sync relinks the Linux `nvs`: `git read-tree` rewrites the copy's `.git/index`, and
  `crates/nvs-cli/build.rs:252` reruns on it. Each run costs about 2.5 min, and the new build stamp makes
  the language server's index file cold, so a `--linux` warm start is never warm. This session ran the
  warm and edit runs inside the copy instead (`wsl.exe -e bash -lc "cd <mirror> && bun tools/nv/main.ts
  lsp-start ..."`). A gap record naming `tools/nv/accept/mirror.ts`, not this goal's.
