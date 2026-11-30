---
looper: 1
title: "a save goes live at once, and a newer change stops the compile it outdates"
summary: "Reached when nvs serve sees a saved file through the system's file watcher in every mode, with the timed stat pass kept as the fallback; a change or an nvs reload that arrives while a compile runs stops that compile within one unit of work, keeps what it finished, and starts the next compile at once; every waiting nvs reload replies from the first compile that began after it and ran to the end; a stopped compile publishes, reports and keeps nothing it did not finish; counted tests pin each of these without a wait; under [opcache] apply = \"reload\", production's default, an in-place deploy is applied only by nvs reload or a link switch, the configuration and every program swap together only when all compiled, a failed compile keeps the old version, and a slow deploy under load never answers from a mix of old and new files; bun nv serve-mem writes a one-program tree of about 1,400 files and 200,000 lines and runs bursts of edits and reloads against it, and its memory stays within the bound after its warm round over hundreds of bursts on Windows and on Linux."
context: [crates/nvs-cli/src/script.rs, crates/nvs-cli/src/reload_endpoint.rs, docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md, docs/rules/config/a-reload-command-checks-now-and-waits.md]
stages:
  - id: 1
    title: "bun nv serve-mem writes the large one-program tree and runs bursts against it"
    status: open
    context: [tools/nv/cmd/serve-mem.ts, tools/nv/cmd/lsp-start.ts]
  - id: 2
    title: "the rules say a newer change stops the compile it outdates, and a watcher starts it"
    status: open
    context: [docs/rules/config/opcache-revalidation-is-system-class.md, docs/rules/config/a-broken-edit-fails-the-requests-that-resolve-it.md]
  - id: 3
    title: "the counted tests of a stop, a burst and a watched save exist and fail on today's code"
    status: open
    context: [crates/nvs-cli/tests/incremental_reload.rs, crates/nvs-cli/tests/reload_command.rs]
  - id: 4
    title: "a newer change stops a running compile, and the next one starts at once"
    status: open
    context: [crates/nvs-codegen/src/pool.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/reload.rs]
  - id: 5
    title: "the system's file watcher starts a compile, and the timed pass is its fallback"
    status: open
    context: [Cargo.toml, deny.toml, crates/nvs-cli/Cargo.toml]
  - id: 6
    title: "memory stays flat over hundreds of bursts, on Windows and on Linux"
    status: open
    context: [tools/nv/cmd/serve-mem.ts]
  - id: 7
    title: "a production server applies a deploy whole, only when told it is complete"
    status: open
    context: [docs/rules/config/a-broken-edit-fails-the-requests-that-resolve-it.md, docs/rules/config/a-startup-default-is-never-flipped.md, crates/nvs-config/src/defaults.rs, crates/nvs-config/src/cache.rs]
  - id: 8
    title: "the feature proofs and the website"
    status: open
    context: [docs/examples/tools/server/nvs-reload/about.md, website/src/data/changes.json]
  - id: 9
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: stop
    stage: 4
    name: "a change during a compile stops it, it publishes and reports nothing, and the next compile starts at once and reuses what the stopped one finished"
    run: [cargo, test, --bin, nvs, a_change_during_a_compile]
    tests: [a_change_during_a_compile_stops_it_and_publishes_nothing, a_change_during_a_compile_starts_the_next_one_at_once_and_reuses_what_it_finished, a_stopped_compile_writes_no_record_and_fails_no_request]
    timeout: 1800
  - id: rounds
    stage: 4
    name: "reloads that arrive during a check stop it and share the reply of the next check that ends"
    run: [cargo, test, --bin, nvs, reloads_that_arrive_during_a_check_stop_it_and_share_the_next_one]
    tests: [reloads_that_arrive_during_a_check_stop_it_and_share_the_next_one]
    timeout: 1800
  - id: burst
    stage: 4
    name: "a burst of edits and reloads ends serving the last edit, and no stopped compile leaves code mapped"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_burst_of_edits_and_reloads_ends_serving_the_last_edit, a_stopped_compile_leaves_no_mapped_code_behind]
    timeout: 1800
  - id: watched
    stage: 5
    name: "a saved file is compiled without waiting for revalidate_freq, and a watch that cannot be set falls back to the timed pass"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_saved_file_is_compiled_without_waiting_for_the_interval, a_watch_that_cannot_be_set_falls_back_to_the_timed_pass]
    timeout: 1800
  - id: flat-bursts
    stage: 6
    name: "three hundred bursts against the large tree grow no more than the bound after the fiftieth, on Windows"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --bursts, "300", --warm, "50", --max-growth, "0.75", --max-rise, "300"]
    timeout: 3600
  - id: flat-bursts-linux
    stage: 6
    name: "three hundred bursts against the large tree grow no more than the bound after the fiftieth, on Linux"
    run: [bun, nv, serve-mem, --linux, --copies, "16", --mode, development, --bursts, "300", --warm, "50", --max-growth, "0.75", --max-rise, "300"]
    timeout: 3600
  - id: deploy
    stage: 7
    name: "a production server applies an in-place copy only on nvs reload or a link switch, swaps every program and the configuration together, keeps serving the old version when the new one fails, and compares every file the program read with the disk before a swap"
    run: [cargo, test, --test, serve_reload]
    tests: [a_production_server_applies_an_in_place_copy_only_on_a_signal, a_copy_that_pauses_is_never_compiled_before_the_signal, a_failed_compile_after_a_signal_keeps_serving_the_old_version_and_fails_the_reload, a_reload_swaps_every_program_and_the_configuration_together, the_swap_compares_every_file_the_program_read_with_the_disk_including_reused_results]
    timeout: 1800
  - id: no-mixed-deploy
    stage: 7
    name: "a slow in-place deploy and a link-switch deploy under load never answer a request from a mix of the old and the new files"
    run: [bun, nv, serve-mem, --copies, "16", --mode, production, --deploys, "20"]
    timeout: 3600
  - id: proofs
    stage: 8
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, edits-at-speed]
    timeout: 600
  - id: close
    stage: 9
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, edits-at-speed]
    timeout: 900
---

# a save goes live at once, and a newer change stops the compile it outdates

## Why

The user wants a save to be live in under a second on projects of 1,000 files and 200,000 lines and
more, and wants fast edits, by an agent or by hand, never to break the server. Two parts of the reload
path stand in the way, whatever the compile costs.

- **A save waits for the next timed pass.** `nvs serve` finds a change by `stat`ing every loaded file
  once per `revalidate_freq` (`crates/nvs-cli/src/script.rs:1155`), 2 s by default
  (`crates/nvs-config/src/defaults.rs:316`), then waits `settle`, 100 ms in development. A save can
  wait 2.1 s before any work starts, and the pass costs one `stat` per loaded file whether anything
  moved or not. The rule says there is no watcher
  (`docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:54`).
- **A newer change waits for the compile it outdates.** A compile runs to its end, then the re-check
  finds a file that moved and throws the whole compile away (`script.rs:1211`, `RECHECKS` at
  `script.rs:500`). After three tries a program that is still being edited is reported as failed,
  though nothing in it is broken. A `nvs reload` that arrives during a check waits for that check to
  end and then runs one more (`crates/nvs-cli/src/reload_endpoint.rs:541`,
  `docs/rules/config/a-reload-command-checks-now-and-waits.md:52`). An agent that saves and reloads ten
  times a second pays a whole compile per save that nobody will be served.

No figure in this goal is a timing on today's code: `one-change-graph` and
`back-end-costs-what-changed` change what a compile costs. What this goal changes holds at any compile
cost: work starts at the save, and no work runs for a state of the disk that is already gone.

## Standing decisions

**The user's calls.**

1. A save reaches a running server at once, in development and in production, through the system's file
   watcher (the user, 2026-11-30, answering the question about the watcher with "including …").
2. A reload or a change that arrives while a compile runs stops that compile and starts a fresh one at
   once. "Even fast edits by hand cannot break the system."
3. Memory stays consistent over long periods: it does not grow with the number of edits, reloads or
   stopped compiles.
4. A production deploy, normal or slow, never breaks and never serves a mix of old and new content
   because of this work (the user, 2026-11-30).

**How a production deploy stays whole, the session's calls, unconfirmed by the user:**

- **No program can tell a pause in a copy from its end**
  (`docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:41`). Today a production
  server compiles an in-place copy that pauses for longer than `settle` (1 s). If that half-copied tree
  compiles, it serves the mix. If it does not, every new request fails
  (`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`). The watcher and the restart do not
  change this either way. The only signal that a deploy is complete comes from the deployer, so
  production waits for it.
- **`[opcache] apply` says when a changed tree is applied, with a startup default by mode**
  (`rule:config/a-startup-default-is-never-flipped`). `"settled"` is development's default and today's
  behaviour: a change is applied once its files are quiet for `settle`. `"reload"` is production's
  default: an in-place change is applied only by `nvs reload`, and a link switch is applied as it is
  detected, because a link to a finished directory is complete by construction. A host that can only
  upload files sets `apply = "settled"` and takes the mixed-copy risk the rule names. It is the one new
  key, because the safe behaviour for production and the fast one for development are opposite.
- **Under `"reload"`, a changed file is noticed and logged, never compiled.** One record per change set:
  "N files changed under <program>. They are applied by `nvs reload` or a link switch." Nothing is
  compiled in the background, so a deploy costs the serving cores nothing until the signal. The timed pass
  then only resolves each entry's link, one `realpath` per program, so a production server's idle cost
  falls.
- **After the signal, the deploy is applied whole or not at all.** `nvs reload` compiles every loaded
  program, and the configuration check runs as now. Only when all of them compiled are the configuration
  and every program swapped together, as one generation that a request takes whole at its start. A
  request sees the old configuration and old programs, or the new configuration and new programs, never
  one of each. Cost: one copy of the path table per reload, which is one entry per entry file.
- **A failed compile after the signal keeps the old version.** Under `"reload"`, a program that does
  not compile swaps nothing, every request is still answered by the old version, and `nvs reload` exits
  1 with every error. This is not the silent failure the rule declines: the deployer is told at once and
  in full. Under `"settled"`, a broken edit still fails the requests that resolve it, so a developer sees
  the error in the page.
- **A file that moves while a signalled compile runs restarts it.** The reply waits, as in development.
  A deploy script that calls `nvs reload` before its copy ends gets the tree as it was when it last held
  still.
- **The swap compares every file with the disk, never with the watcher's events.** Before a swap, every
  file the program read is compared with the disk by stamp and digest. That includes files whose check
  output, lowered part or machine code came from the change graph or the kept pieces. Events only decide
  when work starts. `one-change-graph` stage 10 and `back-end-costs-what-changed` keep this compare, and
  the test `the_swap_compares_every_file_the_program_read_with_the_disk_including_reused_results` holds
  them to it.
- **`bun nv serve-mem --deploys <n>` proves it under load.** The probe puts a version constant into each
  of eight files spread over the tree, and serves a route that prints all eight. Each deploy writes a new
  version into the files one by one: half the deploys pause longer than `settle` between files, and the
  other half copy a finished tree beside the old one and switch a link. Requests run the whole time, and
  every deploy ends with `nvs reload`. An answer that prints two different versions fails the run, and
  so does any answer that is not a `200`.

**The session's calls, unconfirmed by the user, each with its fallback:**

- **One counter decides what is current.** The `Compiler` keeps one `wanted` generation, an `AtomicU64`.
  A watcher event, a timed pass that finds a moved stamp, and every `nvs reload` that arrives raise it.
  A compile records the generation it started under, and it stops at the first stop point where
  `wanted` moved. Cost: one relaxed atomic load per stop point, off the request path. Fallback: none
  needed.
- **The stop points are the units the compile already has.** Before each file's check, before and after
  the lowering, at each job the codegen pool hands out (`crates/nvs-codegen/src/pool.rs:141`), before the
  placement and before the swap. A Cranelift compile of one function is not interrupted, so a stop costs
  at most one function per pool thread. The lowering is one call today and is a stop point only at its
  two ends. `back-end-costs-what-changed` makes it per file.
- **A stopped compile keeps exactly what it finished.** Each file's checked result enters the per-file
  check cache only once that file's check ended, and each compiled function enters `kept` under its key
  (`crates/nvs-cli/src/cache/per_file.rs:87`). Both are keyed by what they read, so the next compile
  reuses whatever the new change did not reach. Partial results are freed before the next compile
  starts: no half-built unit, mapping or descriptor outlives the stop. Under `one-change-graph` the graph
  files the finished results, and nothing in this goal changes.
- **A stopped compile is not a failure.** It publishes nothing, writes no `program reloaded` or
  `program reload failed` record, fails no request, and keeps serving what was served
  (`rule:config/a-broken-edit-fails-the-requests-that-resolve-it` reaches only a compile that ended).
  `RECHECKS` goes: a program whose files keep moving is not broken, and it keeps serving its last good
  version until the disk is quiet for one compile.
- **No new limit.** A writer that never stops keeps the last good version live and never swaps. That is
  correct: the server cannot match a disk that does not hold still. Each restart costs only what moved
  since the last one, so the swap comes with the first gap as long as one incremental compile.
- **A reload replies from the first compile that began after it and ran to the end.** A reload that
  arrives during a check raises `wanted`, so the running check stops and the next starts at once. Every
  waiting reload shares the reply of the check that ends. A burst of N reloads finishes one check and
  stops at most N-1, each within one unit. `Rounds` (`reload_endpoint.rs:541`) keeps its one lock and its
  numbering, and gains the stop. A timed pass and a reload share the one counter, so neither waits for
  the other.
- **The watcher is the `notify` crate 9.x, in every mode.** It is CC0, which `deny.toml` allows, and
  needs Rust 1.91. It runs ReadDirectoryChangesW on Windows (one handle per tree, a 64 KiB buffer),
  inotify on Linux (one watch per directory) and FSEvents on macOS (latency zero, file events, no
  defer). Never kqueue: it holds one descriptor per file. Each backend reports an overflow as a rescan.
  It goes in `[workspace.dependencies]` at a caret range, and `cargo deny` must pass. Fallback: if
  `deny` refuses it, a watcher of our own in `nvs-host` over the same three system APIs.
- **An event is a hint, never a fact.** An event says only "check these paths now". The kind of event
  is never read, because FSEvents merges kinds and editors save through temp files and renames. What
  changed is decided by the stamps and digests the timed pass already compares, so a late, merged or lost
  event costs a delay, never stale code. A rescan event checks every loaded program.
- **Events are filtered to what a program can read.** A path counts when a loaded program read it, when
  it is a new `.nvs` or `package.toml` in a directory a program lists, or when it is a configuration
  file the server loaded. The server's own cache writes, editor temp files and `.git` never wake it. A
  changed configuration file starts the configuration check the timed pass runs now.
- **A file system without events is named once.** On Linux, `statfs` on NFS, CIFS, SMB, 9p (WSL's
  `/mnt/<drive>`) and FUSE. On Windows, `GetDriveTypeW` on a network drive. On macOS, `statfs`'s
  `nfs`, `smbfs` and `webdav`. On those, and when a watch cannot be set or the watch limit is reached,
  the server logs one line naming the cause and saying changes are found every `revalidate_freq`.
- **No new `nvs.toml` key.** The watcher only adds speed, and the timed pass at `revalidate_freq`
  stays exactly as it is, so no setup is slower than today and nobody needs a switch. `revalidate_freq`
  becomes the fallback's interval, and `settle` the wait after the last event.
- **`settle` in development drops to 25 ms once stage 4 lands** (`crates/nvs-config/src/defaults.rs:318`).
  With stop and restart, `settle` only saves a wasted start, and a compile that read a half-written file
  is stopped by the write's next event. Fallback: if the burst probe stops more than one compile per save
  on average, 50 ms. Production keeps 1 s.
- **The watcher watches the directories of the loaded programs.** It watches each directory that holds a
  file a loaded program read and each listed directory it stamps, never the whole tree. An event raises
  `wanted` and wakes the watch thread (`script.rs:2177`), which then waits `settle` from the last event,
  as it does now. The watch set is replaced after each swap, so it follows the programs and is freed when
  a program is. A watch that cannot be set, an overflow and an error are logged once, and the timed pass
  goes on at `revalidate_freq`. The timed pass stays the fallback in every mode, because a network file
  system may send no events. Cost: one OS watch per directory, about a hundred bytes each, and one
  thread the `notify` crate starts.
- **`nvs reload` still `stat`s every loaded file.** A watcher can drop events, and the caller says its
  writes are done, so the reload trusts the disk, not the events. It still skips `settle`.
- **The measuring tree is one program.** `bun nv serve-mem --copies <n>` writes `n` copies of
  `apps/registry/src` under `src/C<k>/` in the namespace `App\C<k>`, as `bun nv lsp-start` does
  (`tools/nv/cmd/lsp-start.ts:129`). Each copy's route paths start with `/c<k>/`, and one entry,
  `public/index.nvs`, autoloads `App` and dispatches through `App\C1\Gate`, so one program reads every
  file. `--copies 16` is about 1,360 files and 200,000 lines.
- **A burst is made by the order of events, never by a wait.** `--bursts <n>` runs `n` rounds. Each round
  writes `k` edits (`--burst-edits`, 5 by default), starts an `nvs reload` after each without waiting
  for it, then waits for all of them and requests a route whose answer names the round's last edit. A
  round whose answer names an older edit, or a reload that exits non-zero, fails the run. It prints the
  wall time of each round's last reload as a note.
- **The memory bounds are set from a measurement, never loosened.** `--max-growth 0.75` matches
  `allocator-returns-memory`'s. `--max-rise 300` is a ceiling: stage 6 measures the rise on the tree and
  lowers it to the measured figure plus a quarter. A session never raises it, and a rise above it is a
  leak to fix.
- **Tests wait on events.** A test that needs a compile to be running when the change arrives holds it at
  a stop point through a test-only hook, raises `wanted`, then releases it. A test of the watcher sets
  `revalidate_freq = "1h"` and waits for the `program reloaded` record, so only an event can have started
  the compile.

**Declined, for the rule's list in stage 2:**

- **Letting the running compile finish and throwing it away.** It is what the code does now, and a burst
  pays a whole compile per save that nobody is served.
- **A shorter `revalidate_freq` in development in place of a watcher.** It moves the cost to every idle
  second, and the delay never reaches zero.
- **A watcher of the whole project tree.** It costs watches for files no program reads, and inotify's
  per-user watch count is limited.
- **Trusting the watcher alone.** Events can be dropped, so the timed pass and `nvs reload`'s `stat`s
  stay.
- **A bound on how many times a compile may be stopped.** It would report a healthy program as failed
  while somebody types.
- **An `[opcache] watch` switch.** The timed pass already covers a file system whose events are lost,
  and a watch that fails falls back by itself.
- **Reading an event's kind.** Backends merge and reorder kinds, and the digests already decide.
- **A longer production `settle` in place of a signal.** It narrows the window for a mixed copy, and
  never closes it.
- **Compiling a production change in the background before the signal.** It spends the serving cores on
  half-copied trees, and a reload compiles only what moved anyway.
- **A marker file the deployer touches last.** It is a second signal next to `nvs reload`, and a host
  without a shell can choose `apply = "settled"` knowingly.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`,
and the session ends `BLOCKED <the stage> not landed in two sessions`. A memory bound that fails is a
leak, and the stage finds its owner through `serve-mem`'s per-thread and per-heap lines before it ends.

**Lanes.** Stage 1 touches only `tools/nv/cmd/serve-mem.ts` and runs beside everything. Stages 4 and 5
share `crates/nvs-cli/src/script.rs` with `one-change-graph` stage 10, so this goal runs before that
stage starts. Stage 7 shares `script.rs` too and runs after stage 5. Stage 6 needs `allocator-returns-memory` landed: `Cargo.toml` names `mimalloc`.

**Website.** `new` entries: `nvs serve` sees a saved file at once; `nvs serve` stops a compile that a
newer change outdates. `changed`: `nvs reload` during a running check stops it and replies from the next.

## Stages

### 1. bun nv serve-mem writes the large one-program tree and runs bursts against it

- [ ] `tools/nv/cmd/serve-mem.ts:93`: `--copies <n>` writes the one-program tree of § *Standing
  decisions* as a third app, edits `src/C1/App.nvs`, and is ready at `/c1/policy`.
  `rule:testing/perf-two-mechanisms`
- [ ] `tools/nv/cmd/serve-mem.ts:446`: `--bursts <n>` and `--burst-edits <k>`, with the order of events,
  the failing rounds and the wall-time note of § *Standing decisions*, and samples as `--reloads` takes
  them. The header comment says both.
- [ ] Run once: `bun nv serve-mem --copies 16 --mode development --bursts 20` on today's code. The
  rounds pass, and the wall times go in the commit body as the figure before.

### 2. the rules say a newer change stops the compile it outdates, and a watcher starts it

- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:17`: the watcher, the
  timed pass as its fallback, the `wanted` counter, the stop points and what a stopped compile keeps.
  Line 54's "There is no file-system watcher" goes, and § *Declined* above joins its Declined list.
- [ ] `docs/rules/config/a-reload-command-checks-now-and-waits.md:52`: a reload during a check stops it,
  and every waiting reload shares the reply of the check that ends. `RECHECKS`' failure goes.
- [ ] `docs/rules/config/opcache-revalidation-is-system-class.md:1`: `revalidate_freq` is the fallback's
  interval, and a watcher event starts a pass at once.

### 3. the counted tests of a stop, a burst and a watched save exist and fail on today's code

- [ ] `crates/nvs-cli/src/script.rs:3074`: the three tests of the `stop` check, beside
  `an_edit_to_a_watched_file_starts_the_next_pass_and_only_one`, with the test-only hook that holds a
  compile at a stop point.
- [ ] `crates/nvs-cli/src/reload_endpoint.rs:614`: `reloads_that_arrive_during_a_check_share_the_next_one`
  becomes `reloads_that_arrive_during_a_check_stop_it_and_share_the_next_one`.
- [ ] `crates/nvs-cli/tests/incremental_reload.rs:352`: the two `burst` tests and the two `watched`
  tests. The burst test counts compiled functions and the served version, never a time.
- [ ] Each test carries `#[ignore = "fails until edits-at-speed stage <n>"]`, and each is run once by name
  and fails for the reason its name gives.

### 4. a newer change stops a running compile, and the next one starts at once

- [ ] `crates/nvs-cli/src/script.rs:1870`: `wanted`, the generation each compile records, and the stop
  points of the front end, the lowering, the placement and the swap.
- [ ] `crates/nvs-codegen/src/pool.rs:141`: `run` takes a stop test and hands out no job once it says
  stop. The caller frees what the stopped run built.
- [ ] `crates/nvs-cli/src/script.rs:1211`: `revalidate_now` loops on `wanted`, not on `RECHECKS`, and
  `RECHECKS` (`script.rs:500`) is deleted.
- [ ] `crates/nvs-cli/src/reload_endpoint.rs:565`: `Rounds::shared` raises `wanted` for every arrival, and
  every waiter takes the reply of the check that ends.
- [ ] `crates/nvs-cli/src/reload.rs:1095`: a stopped compile writes no record.
- [ ] The `stop`, `rounds` and `burst` tests lose their `#[ignore]` and pass, run once by name.

### 5. the system's file watcher starts a compile, and the timed pass is its fallback

- [ ] `Cargo.toml:55`: `notify` in `[workspace.dependencies]`, and `crates/nvs-cli/Cargo.toml` takes it.
  `cargo deny check` passes, or the fallback of § *Standing decisions* is taken.
- [ ] `crates/nvs-cli/src/script.rs:2177`: `watch` sets the watches on the loaded programs' directories
  and the loaded configuration files, replaces them after each swap, filters each event to the paths of
  § *Standing decisions*, raises `wanted` and wakes its thread, and treats a rescan as every program.
- [ ] `crates/nvs-host/src/lib.rs:1`: the file-system test of § *Standing decisions*, and the one log
  line for a file system without events, a failed watch and a reached limit.
  `a_watch_that_cannot_be_set_falls_back_to_the_timed_pass` covers the line.
- [ ] `crates/nvs-config/src/defaults.rs:318`: `settle` in development is 25 ms, or 50 ms by the fallback.
  `docs/rules/config/a-startup-default-is-never-flipped.md:1` names the new value.
- [ ] The `watched` tests lose their `#[ignore]` and pass, run once by name.

### 6. memory stays flat over hundreds of bursts, on Windows and on Linux

- [ ] Run `flat-bursts` on Windows and `flat-bursts-linux` in WSL. Lower `--max-rise` in both checks to
  the measured rise plus a quarter, and put the figures in the commit body.
- [ ] Where a bound fails, the owner is found through `serve-mem`'s thread and heap lines and fixed, and
  the run is repeated once.
- [ ] `crates/nvs-cli/src/cache/per_file.rs:91` and `script.rs:2177`: the module docs say what a stopped
  compile frees and what one watch costs.

### 7. a production server applies a deploy whole, only when told it is complete

- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:38`: § *An atomic deploy
  is atomic* says how `apply` makes an in-place deploy whole, and the "seen half done" sentence goes.
  `docs/rules/config/a-broken-edit-fails-the-requests-that-resolve-it.md:1` names the `"reload"`
  exception. `docs/rules/config/a-startup-default-is-never-flipped.md:1` gains the `apply` row.
- [ ] `crates/nvs-config/src/defaults.rs:318` and `crates/nvs-config/src/cache.rs:605`: `[opcache] apply`
  and its startup row.
- [ ] `crates/nvs-cli/src/script.rs:1155`: under `"reload"`, a timed pass and an event log the change
  set and compile nothing, and a link switch still applies.
- [ ] `crates/nvs-cli/src/script.rs:1211` and `crates/nvs-cli/src/reload.rs:1102`: a reload swaps the
  configuration and every program it compiled as one generation, only when all compiled, and keeps the
  old one on a failure.
- [ ] `crates/nvs-cli/tests/serve_reload.rs:1`: the five tests of the `deploy` check, run once by name.
- [ ] `tools/nv/cmd/serve-mem.ts:446`: `--deploys <n>` as § *Standing decisions* says. Run the
  `no-mixed-deploy` check once, and put its counts in the commit body.

### 8. the feature proofs and the website

- [ ] `docs/examples/tools/server/nvs-reload/about.md:1`: what happens to a reload during a running
  check, that a save reaches the server without one, and how a production deploy is applied.
- [ ] `website/src/content/docs/guides/production/deploy.mdx:1`: `apply`, the two safe ways to deploy,
  and what `apply = "settled"` risks. `bun nv site --stamp` on it.
- [ ] `website/src/data/changes.json:1`: the entries of § *Standing decisions*, and a `changed` entry:
  a production server applies an in-place deploy on `nvs reload`.
- [ ] `bun nv proofs --owed --goal edits-at-speed` names nothing.

### 9. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Nothing is built. No figure was measured for this goal: it changes when work starts and what work is
thrown away, so its tests count events and functions.

### Next

Stage 1, `tools/nv/cmd/serve-mem.ts`: the large tree and the bursts. It runs beside
`allocator-returns-memory`. `rule:testing/perf-two-mechanisms`

- [ ] `tools/nv/cmd/serve-mem.ts:93`: `--copies <n>` and the one-program tree.
- [ ] `tools/nv/cmd/serve-mem.ts:446`: `--bursts <n>` and `--burst-edits <k>`.
- [ ] `tools/nv/cmd/serve-mem.ts:1`: run `bun nv serve-mem --copies 16 --mode development --bursts 20`
  once on today's code, and put the wall times in the commit body.

### Backlog
