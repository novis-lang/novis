---
looper: 1
title: "the reload endpoint and the compile it drives hold under a hostile or busy caller"
summary: "Reached when a release server refuses the idle test line, a waiting reload never fills every connection slot, one program's change stops only its own compile, a compile a request starts is bounded, and after-response output is bounded per record."
context: [crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-cli/src/script.rs, docs/rules/config/a-reload-command-checks-now-and-waits.md, docs/rules/programs/memory-comes-back-to-its-baseline.md]
stages:
  - id: 1
    title: "a release server answers the idle line as an unknown line, and a waiting reload leaves the other lines their slots"
    status: done
    context: [crates/nvs-host/src/worker.rs, crates/nvs-runtime/src/budget.rs, crates/nvs-host/src/quiet.rs, tools/nv/cmd/serve-mem.ts]
  - id: 2
    title: "one program's change stops only its own compile, a request-started compile is bounded, and a scheduled program stays loaded"
    status: done
    context: [crates/nvs-cli/src/serve.rs, crates/nvs-server/src/schedule.rs, crates/nvs-cli/tests/cold_memory.rs]
  - id: 3
    title: "after-response output is bounded per record, and the rules and the website say what is true"
    status: done
    context: [crates/nvs-runtime/src/deferred.rs, crates/nvs-runtime/src/pool.rs, crates/nvs-host/src/fs_events.rs]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: endpoint
    stage: 1
    name: "a server without the probe switch answers the idle line as an unknown line, a skipped idle time of any size ends in no panic, and sixteen waiting reloads leave a slot for another line"
    run: [cargo, test, --test, reload_endpoint]
    tests: [a_server_without_the_probe_switch_answers_the_idle_line_as_unknown, the_largest_idle_skip_panics_nothing, waiting_reloads_leave_a_slot_for_another_line]
    timeout: 1800
  - id: compiles
    stage: 2
    name: "a change to one program lets another program's compile finish, and at most two compiles started by requests run at once"
    run: [cargo, test, --bin, nvs]
    tests: [a_change_to_one_program_lets_another_programs_compile_finish, at_most_two_request_started_compiles_run_at_once]
    timeout: 1800
  - id: loaded
    stage: 2
    name: "a program a schedule names stays loaded past the idle time, and a server with no schedule runs no ticker"
    run: [cargo, test, --test, cold_memory]
    tests: [a_program_a_schedule_names_is_not_unloaded_for_being_idle, a_server_with_no_schedule_runs_no_ticker]
    timeout: 1800
  - id: output
    stage: 3
    name: "after-response output past 64 KiB is cut in the record, the record carries the whole length, and the output of a callable that throws is logged up to the throw"
    run: [cargo, test, --lib]
    tests: [after_response_output_past_the_cap_is_cut_and_its_length_kept, a_throwing_after_response_callable_logs_what_it_printed]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, serve-endpoint-hardening]
    timeout: 900
---

# the reload endpoint and the compile it drives hold under a hostile or busy caller

## Why

`nvs serve` has a local endpoint that `nvs reload` and the project's own probes write one line to
(`rule:config/a-reload-command-checks-now-and-waits`). The review of 0.0.7 read the endpoint and the
compile and idle code behind it. Its transport was read and found sound: only the server's own user
reaches it. The findings below are about what that user, or a busy script of theirs, can do to a
running server. None was run.

- **The idle line is in every build.** `idle 1 <seconds>` tells the server to act as if it had been
  idle that long (`IDLE`, `crates/nvs-cli/src/reload_endpoint.rs:129`, handled at `:302`). The line
  beside it, `blocks`, is compiled only under the cargo feature `blocks` (`:298`). The idle line has no
  such condition. It calls `skip_idle` (`crates/nvs-host/src/worker.rs:1166`), which adds the seconds
  with a plain `fetch_add` that wraps (`skip_idle_time`, `crates/nvs-runtime/src/budget.rs:1702`), and
  the rest's deadline is a plain `Instant` plus a duration (`crates/nvs-host/src/quiet.rs:264`), which
  panics when it overflows. `tools/nv/cmd/serve-mem.ts:375` sends the line to a release binary.
- **Waiting reloads can hold every slot.** The endpoint serves 16 connections (`CONNECTIONS`,
  `reload_endpoint.rs:135`). A reload that waits for the check has no deadline (`:289`). Sixteen of
  them leave no slot for a `status` line or the next reload.
- **One generation stops every compile.** A newer change stops a compile that is now outdated
  (`outdated_at`, `crates/nvs-cli/src/script.rs:557`). The generation is one number per `Compiler`
  (`wanted`, `script.rs:928`, raised by the watcher at `:3119` and by a reload at `:1054`), and a serve
  process has one `Compiler`. A change to one program stops the compile of every other program.
- **A compile a request starts is counted against the process.** A request for a unit that is not
  loaded compiles it (`unit`, `script.rs:1700`), and `Detached::begin` (`script.rs:1712`,
  `crates/nvs-runtime/src/budget.rs:582`) moves its memory off the request. That is right, because the
  unit outlives the request. Nothing bounds how many such compiles run at once.
- **A scheduled program is unloaded like any other.** A program unused for an hour in production is
  unloaded (`unload_unused`, `script.rs:1452`, `UNLOAD_IN_PRODUCTION` at `:953`). A `[[schedule]]`
  entry that runs once a day then compiles its program at the moment it fires.
- **The ticker.** `rule:programs/memory-comes-back-to-its-baseline` says an idle process "wakes twice"
  (`docs/rules/programs/memory-comes-back-to-its-baseline.md:77`). As read, the revalidate thread
  waits `OPCACHE_REVALIDATE_FREQ` (2 s, `crates/nvs-config/src/defaults.rs:319`, the loop at
  `script.rs:3153`), and the schedule ticker polls every second (`SCHEDULE_POLL`,
  `crates/nvs-cli/src/serve.rs:2355`). The ticker is started at `serve.rs:1647` whenever `ticks` is
  set, and the doc at `serve.rs:169` says a server with no `[[schedule]]` starts none.
- **After-response output has no bound.** What an after-response callable prints is logged whole
  (`run_deferred_logged`, `crates/nvs-runtime/src/deferred.rs:258`, `log_output` at `:290`).

## Standing decisions

Both rules' Declined lists are read before stage 1 starts
(`docs/rules/config/a-reload-command-checks-now-and-waits.md:112`,
`docs/rules/programs/memory-comes-back-to-its-baseline.md:216`). A decision below that one of them
already declines is dropped, and `### Backlog` says so.

**The idle line needs a probe switch.** The line is handled only in a binary built with a cargo
feature `probe`, declared as `blocks` is (`crates/nvs-runtime/Cargo.toml:29`, forwarded at
`crates/nvs-cli/Cargo.toml:36`). `probe` turns `blocks` on, so one feature builds a probe binary. A
binary without it answers the line as it answers any unknown line. `serve-mem.ts` and the tests that
send the line (`crates/nvs-cli/tests/cold_memory.rs:586`, `crates/nvs-cli/tests/capture_window.rs:480`)
build with the feature. The session checks first how the `blocks` tests get their feature. If the
tests run against a binary cargo builds without features, the fallback is a start-time switch: the
line is handled only when the server was started with a hidden flag that `serve-mem.ts` and those
tests pass. Either way, the add in `skip_idle_time` saturates, and the deadline uses
`checked_add` with "never" as the answer on overflow.

Built as the start-time switch, the hidden `nvs serve --probe` flag: the tests run the one binary
cargo builds without features, and one test needs a server with the switch and one without. The
skip saturates at a ceiling of about 100 years, so every deadline on the moved clock fits an
`Instant` on every platform.

**Waiting reloads have slots of their own.** At most 8 of the 16 connections may wait in a reload at
once. A ninth reload gets the reply a full endpoint gives today, and `nvs reload` prints it. The other
8 slots stay free for lines that reply at once. A waiting reload still has no deadline: the rule
declines one, and the caller can close the connection.

Built with a reply of its own: the ninth reload replies `{"busy":true}`, and `nvs reload` prints that
the server is busy and counts it as a failed server, state `busy` under `--json`. A full endpoint
closes unanswered, which `nvs reload` reports as a server that did not answer, and that would hide
the cause. The test fills the slots with a probe line `hold 1`, which holds the reload check thread
until its connection closes, so it waits on replies and never on time.

**A compile is stopped per program.** The generation becomes one number per program root. A change
under one program's roots raises that program's number alone, and a change the watcher cannot place
raises all of them. `nvs reload` raises all of them, because it asks for everything.

Built as a stop flag on each compile's flight (`Flight::stopped`), not a counter per program: the
flight already exists for exactly as long as the compile runs, and a counter per program would be a
table that grows and shrinks with the loaded programs. The timed pass sets the flag of every compile
of the path whose change it found (`Compiler::want_for`), and a reload still raises the one
`wanted` generation. A program that reads a changed library file finds its own change in the same
pass. No watcher event raises anything, so nothing is left that "cannot place" a change.

**The compile tests hold a compile.** `a_change_to_one_program_lets_another_programs_compile_finish`
and `at_most_two_request_started_compiles_run_at_once` are in `script.rs`'s tests, and the check
`compiles` runs them with `cargo test --bin nvs`. Both need a compile held at a stop point
(`stop_point`), which exists only in a test build of the compiler. A server-level test would wait on
a compile being slow, which is time. The two server-level tests are the check `loaded`.

**Two request-started compiles at a time.** A compile that `unit` starts for a request runs through a
gate two wide. A third waits inside its own request's deadline. The compile is counted against the
process, so its memory is under no request's cap, and the gate is what bounds it: at most two
compiles' working memory beyond the loaded units. It is not a setting. The cost is latency for the
third cold program asked for at the same moment, which happens after a start or a long idle and never
in steady state.

**A scheduled program stays loaded.** `unload_unused` skips a program that a `[[schedule]]` entry
names. The cost is that program's code and tables for the life of the process, which is what the
process held before it first went idle. It buys a run that starts on time and compiles nothing on the
ticker's core. The session first finds where a run that fires on an unloaded program compiles it. The
review did not find that path, and the item's test proves the decision from outside.

Built: a fire resolves its script through the shared compiler (`Scheduled`'s `Fires::isolate` in
`serve.rs`), so an unloaded program compiled on the ticker's core. `Compiler::scheduled` is the list
of `[[schedule]]` scripts as written, the key a fire resolves with. `Compiler::new` fills it and
`reconfigure` replaces it at each reload.

**No schedule, no ticker, and the rule states the count.** The first item of the ticker work is a
count: how often an idle server with no `[[schedule]]` wakes in ten seconds, by the thread wake
counter the idle tests already read. If the ticker runs, `serve.rs:1647` starts it only when an entry
exists, and a reload that adds the first entry starts it then. The rule's sentence at `:77` is
rewritten to the count the test measures.

Built as a ticker that parks, not one that is not spawned: no wake counter exists, so the count is
the ticker's own passes (`nvs_server::ticker_passes`, `heap 1`'s `ticks`), and the old code made one
a second. A ticker with an empty roster waits with no deadline on `Events`, which a recorded reload
wakes, and on the drain (`Rearm::drain`). Spawning it later would need a reload to reach a core's
scheduler, and a parked task costs no wake. The test watches 3.5 s of idle, a wait on time
because it shows that nothing happens. The queue's crew and the exporters' watch still poll once a
second, and the rule says so (`### Backlog`).

**After-response output is cut at 64 KiB per record.** `log_output` writes at most 64 KiB of one
callable's output and adds the whole length as a field of the record. The output of a callable that
throws is logged up to the throw, and the rule `rule:concurrency/after-response-outlives-the-connection`
says so. The cost is nothing: the buffer is already in memory, and less of it is written.

**Three small items.**

- `close_idle(now, all)` (`crates/nvs-runtime/src/pool.rs:688`) is called with `all` on a core's
  thread at the long idle (`crates/nvs-host/src/scheduler.rs:1622`). If dropping a connection there
  can block on a socket close, the drop moves to the blocking pool. If it cannot, a comment says why.
- `KINDS` (`crates/nvs-host/src/fs_events.rs:36`) names NFS, CIFS, SMB, 9p and FUSE as file systems
  whose change events are not trusted. vboxsf, Ceph and AFS join it. Each magic number is read from
  the installed kernel headers or the `statfs` manual page, never from memory.
- `revalidate` and `revalidate_now` (`script.rs:1752`, `:1815`) are two copies of one pass. Folding
  them is in `### Backlog`.

**Website.** `website/src/data/changes.json` entries of kind `fixed` for `tools:server/nvs-serve`:
after-response output in the log is cut at 64 KiB, and a program with a schedule is kept loaded. One
of kind `fixed` for `tools:server/nvs-reload`: a reload that cannot wait says so.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `reload_endpoint.rs`. Stage 2 owns `script.rs`' compile and unload code and
runs after `stored-parts-match-callees`, which edits the lowering path of the same file. Stage 3
shares no file with the first two and may run as a side goal once stage 1 has landed.

## Stages

### 1. a release server answers the idle line as an unknown line, and a waiting reload leaves the other lines their slots

- [x] `crates/nvs-cli/tests/reload_endpoint.rs:1`: the three tests of the check `endpoint`. They wait
  on the endpoint's replies, never on time.
- [x] `crates/nvs-cli/src/reload_endpoint.rs:302`: the probe switch of § *The idle line needs a probe
  switch*. `tools/nv/cmd/serve-mem.ts:375` and the two test files build or start with it.
- [x] `crates/nvs-runtime/src/budget.rs:1702` and `crates/nvs-host/src/quiet.rs:264`: the saturating
  add and the checked deadline.
- [x] `crates/nvs-cli/src/reload_endpoint.rs:289`: the 8 waiting slots, and the reply `nvs reload`
  prints for the ninth. `rule:config/a-reload-command-checks-now-and-waits`.
- [x] `docs/rules/config/a-reload-command-checks-now-and-waits.md:1`: the rule names the probe switch
  and the waiting slots.

### 2. one program's change stops only its own compile, a request-started compile is bounded, and a scheduled program stays loaded

- [x] `crates/nvs-cli/tests/cold_memory.rs:903`: the two tests of the check `loaded`, beside
  `a_program_unused_for_the_long_idle_is_unloaded`. Each waits on an event the server reports. The
  two tests of the check `compiles` are in `script.rs`'s tests (§ *The compile tests hold a compile*).
  - [x] `a_change_to_one_program_lets_another_programs_compile_finish`, red under the old `want()`
  - [x] `at_most_two_request_started_compiles_run_at_once`
  - [x] `a_program_a_schedule_names_is_not_unloaded_for_being_idle`, red with the skip off
  - [x] `a_server_with_no_schedule_runs_no_ticker`, red with the old once-a-second wait
- [x] `crates/nvs-cli/src/script.rs:928` and `:557`: the generation per program root.
  - [x] `Flight::stopped`, `Under` and `outdated_at` read it
  - [x] `Compiler::want_for`, called by `revalidate` in place of `want`
  - [x] the rule `an-edit-reaches-the-next-request-without-a-restart` and its Declined entry
- [x] `crates/nvs-cli/src/script.rs:1712`: the gate two wide, with its cost in the doc comment.
  - [x] `Gate`, `InGate` and `Compiler::requested`, entered in `take` after the claim
  - [x] the rule's paragraph *At most two compiles that requests start run at once*
- [x] `crates/nvs-cli/src/script.rs:1452`: `unload_unused` skips a program a schedule names.
  `rule:programs/memory-comes-back-to-its-baseline`.
- [x] `crates/nvs-cli/src/serve.rs:1647`: the count of § *No schedule, no ticker*, then the fix if the
  count shows a ticker, then the rule's sentence at
  `docs/rules/programs/memory-comes-back-to-its-baseline.md:77`.

### 3. after-response output is bounded per record, and the rules and the website say what is true

- [x] `crates/nvs-runtime/src/deferred.rs:290`: the cut and the length field, with the two tests of
  the check `output`. `rule:concurrency/after-response-outlives-the-connection`.
- [x] `crates/nvs-runtime/src/pool.rs:688`: the first of § *Three small items*.
- [x] `crates/nvs-host/src/fs_events.rs:36`: the three file systems, each with the source of its
  number in a comment. A change to this file runs `bun nv linux-test` for its tests.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*. The pages of `nvs serve`,
  `nvs reload` and after-response work are reread and stamped with `bun nv site --stamp`.
  `rule:testing/every-change-reaches-the-website`.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done, and the checks `endpoint`, `compiles`, `loaded` and `output` are green.
Stage 3 landed in three commits, each with `cargo clippy --all-targets -- -D warnings` green.

- `crates/nvs-runtime/src/deferred.rs`: `log_output` cuts at `OUTPUT_CAP` (64 KiB), back to the start
  of a character, and adds `output_bytes`. The two tests of `output` passed by name. The rule's home
  is `rule:tooling/echo-always-has-a-sink`, which owns the record's shape, not
  `after-response-outlives-the-connection`, which never names the record.
- `crates/nvs-runtime/src/pool.rs`, `close_idle`: dropping an idle connection on the core cannot
  block, so the drop stays and a comment says why (a goodbye of a few bytes into an empty send
  buffer, no `SO_LINGER`).
- `crates/nvs-host/src/fs_events.rs`: Ceph and both AFS numbers from the installed
  `linux/magic.h`; `bun nv linux-test --lib a_local_directory_sends_events` green. vboxsf is not
  added: see `### Backlog`.
- `website/src/data/changes.json`: four `fixed` entries (the cut, a scheduled program kept loaded,
  Ceph and AFS, and a busy reload). `runAfterResponse/about.md`, `nvs-serve/details.md` and
  `nvs-reload/about.md` say the same, and four keys were stamped. `site --check stale` and
  `changes` are green; `review` is red on `changes.json`, which the gate stage's newcomer review
  owes.
- `crates/nvs-cli/tests/cold_memory.rs` was rustfmt-ed: stage 2 left one line unformatted.

Not run, and none expected to go red: the `nvs-server` schedule tests, `live_config`'s
reload-adds-the-first-entry case, and the `zero_growth` tests that parse `heap 1`.

### Next

Stage 4, the gate stage. The pack names whether it is a full gate or a close.

- The newcomer review of `website/src/data/changes.json` (`bun nv site --review --brief`), then
  `bun nv site --review --stamp website/src/data/changes.json`.
- `bun nv close --goal serve-endpoint-hardening`, every red it names fixed. Move each decision only
  this file holds into a rule or module doc before the file is deleted.

### Backlog

- `heap 1` joins the other threads with no timeout (`others_ended` in `reload_endpoint.rs`). It is
  a probe line, so it moves behind the probe switch with the idle line, and the join itself is
  left. Not done in stage 1: `zero_growth.rs`, `cold_memory.rs`, `capture_window.rs` and
  `serve-mem.ts` read it, and `zero_growth.rs` starts its server without `--probe`.
- `revalidate` and `revalidate_now` are one pass written twice (`script.rs:1752`, `:1823`).
- vboxsf in `KINDS` (`crates/nvs-host/src/fs_events.rs`): its magic number is in no installed
  header and no installed `statfs` manual page in WSL, only in the kernel's `fs/vboxsf` source. The
  decision forbids a number from memory. A session with the `man-pages` package or the kernel source
  adds it.
- `revalidate_now` retries with no bound. The reload rule declines a bound, and this goal leaves it.
- The queue's crew (`Crew::keep` in `crates/nvs-cli/src/worker.rs`) and the exporters' watch poll
  once a second for a publish on the core that ticks. Each can park on `Events` as the ticker does.
  Not in this goal's decisions.
