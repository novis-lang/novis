---
looper: 1
title: "a cold compile runs off the core, and the other requests of that core keep running"
summary: "Reached when a request or a queue job whose program has no compiled unit compiles it as one job on its core's blocking pool while the core runs its other tasks, a caller behind the same compile or the request-compile gate parks without holding the core, and the rule says so."
context: [crates/nvs-cli/src/script.rs, docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md, docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md]
stages:
  - id: 1
    title: "the caller that claims a cold compile runs it as one job on its core's blocking pool, charged to the process"
    status: done
    context: [crates/nvs-host/src/blocking.rs, crates/nvs-runtime/src/budget.rs, crates/nvs-stdlib/src/session/sqlite.rs]
  - id: 2
    title: "a caller behind a compile's flight or the request-compile gate parks on its core and holds no pool thread"
    status: done
    context: [crates/nvs-host/src/reactor.rs, crates/nvs-host/src/blocking.rs]
  - id: 3
    title: "the rule, the module doc, the feature proofs and the website say where a cold compile runs"
    status: open
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: off-core
    stage: 1
    name: "a cold compile on a core runs as one blocking job while another task on that core runs to its end, its unit is charged to the process, and off a core it runs on the calling thread"
    run: [cargo, test, --bin, nvs]
    tests: [a_cold_compile_leaves_its_core_free_for_other_tasks, a_cold_compile_is_charged_to_the_process_not_the_request, off_a_core_a_cold_compile_runs_on_the_calling_thread]
    timeout: 1800
  - id: parked
    stage: 2
    name: "a caller behind a compile's flight and a caller waiting for the request-compile gate each park on their core and hold no pool thread"
    run: [cargo, test, --bin, nvs]
    tests: [a_caller_behind_a_compile_parks_without_a_pool_thread, a_caller_waiting_for_the_request_gate_parks_without_its_core]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, compile-off-the-core]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, compile-off-the-core]
    timeout: 900
---

# a cold compile runs off the core, and the other requests of that core keep running

## Why

Under `nvs serve`, a request whose program has no compiled unit yet compiles it on its core's own
thread. That is a queue job's program at its first run, a program the long idle unloaded, and a mount
the start did not compile. Every other task on that core waits for the whole compile. A program of
several hundred files takes 8 to 10 s, the watchdog logs "has not answered a deadline" for the core,
and a short request that happened to land on that core waits as long. Once `accept-fair-share` lands,
work spreads over every core, so such a stall reaches a fair share of all traffic instead of one core's.

The cause, read from the code:

- `Compiler::unit` (`crates/nvs-cli/src/script.rs:1990`) runs `look` and `take` on the caller's thread
  when the path has no pointer. `take` (`script.rs:2226`) runs the front end and the back end there.
- A caller behind another caller's compile of the same content waits on a condition variable
  (`Flight::wait`, `script.rs:869`). The module doc accepts that the core stops for one compile
  (`script.rs:131`).
- The request-compile gate lets 2 request compiles run at once and makes a third wait on a condition
  variable too (`Gate::enter`, `script.rs:650`). A third cold program stops a third core.
- `rule:config/an-edit-reaches-the-next-request-without-a-restart` calls this "an ordinary cold
  compile" and says no more about where it runs.

`nvs reload` is not the trigger. It recompiles the loaded programs on the background check, off every
core (`rule:config/a-reload-command-checks-now-and-waits`), and drops the units only when `[[extension]]`
or `[regex] backtracking` moves (`script.rs:1900`).

## Standing decisions

**The cold path is one job on the calling core's blocking pool.** In `Compiler::unit`, the path with
no pointer hands the compile to `nvs_host::blocking::run` and parks the task. The core runs its other
tasks meanwhile. The request that named the program still waits for that compile, and for nothing else.
Off a core (`nvs run`, `nvs test`, the background check, the tests that call `compiled` directly)
`blocking::run` already calls the function on the calling thread, so those paths do not change.

- **`self` reaches the job as an `Arc`.** `blocking::run` needs a `'static` closure. `Compiler` keeps a
  `Weak` of itself in a `OnceLock`, set by `Compiler::into_shared`, and the job upgrades it. Every
  production site that shares a compiler builds its `Arc` there: `nvs serve`, `nvs run`, `nvs test`
  and the rerun check. `into_shared` replaces `Arc::new_cyclic`, because `counting` and `debugging`
  build a compiler by value before it is shared. Tests that build `Arc::new(Compiler::…)` keep the
  cold path on their own thread, as before.
- **What runs in the jobs.** On a core, `Compiler::cold_on_core` makes two jobs. The first is `look`,
  a `stat` and a read of the entry file, which the rule keeps off a core. The claim then runs on the
  core (`claim_or_answer`), so a waiter parks there before any job. The caller that claims the key
  takes a gate place on the core and hands `compile_claimed` to the pool with its `Landing` and its
  place, both owned, so a job dropped unrun still lands the flight and frees the place. Both jobs
  open the `Detached` bracket. On the core the bracket covers only the table work and never a park,
  because it is the thread's and another task runs while this one parks. The `program loaded`
  record is written on the core. A path whose pointer is current never reaches a job.
- **The compile is the process's, not the request's.** `script.rs:2003` already opens a
  `budget::Detached` bracket so the unit's memory is not charged to the request that named it. The job
  opens that bracket on the pool thread, and `nvs_host::blocking::run_for_process` adds neither the
  job's leftover allocation nor its CPU time to the calling request. One `Charge` value per job.
  `watchdog`'s `cpu_a_process_job_spends_on_the_pool_is_charged_to_no_request` proves the CPU half,
  because the charge is readable only inside `nvs-host`. Without it, an 8 s compile would count against the first
  request's `[limits] cpu_time`, and its unit against that request's `[limits] memory`.
- **No deadline on the wait.** The request waits for the compile as it does today. Every compile is
  bounded by its own limits (`rule:config/a-reload-command-checks-now-and-waits`'s Declined list says
  the same of a reload). Safe default if a request deadline must apply: `blocking::run_until` with that
  deadline, and the compile goes on to its end and publishes.
- **A caller behind a flight or the gate parks on its core.** It holds no pool thread. `Flight` and
  `Gate` each gain a list of `RemoteWake`s (`crates/nvs-host/src/reactor.rs:343`), woken where they
  now `notify_all` or `notify_one`. On a core, a waiter registers its wake and parks. Off a core it
  waits on the condition variable as now. A storm of requests to one cold program on one core then
  holds one pool thread, not one per request, and file reads of other requests on that core are not
  queued behind it. A parked waiter uses `PastWallTime::BlockingJob`, as the claimer's own wait in
  `blocking::run` does, so `crates/nvs-host/tests/park_sites.rs` lists `script.rs` for that reason.
  A flight's wake is taken only by the landing, so a waiter woken early registers no second wake.
  A gate waiter carries a ticket, joins the queue again when a freed place it was woken for is taken,
  and leaves the queue when it takes a place.
- **Memory.** One pool thread stack per compile in flight, and the gate holds that at 2 per process.
  One `RemoteWake` per parked caller, freed when it wakes. Nothing per request served.
- **Latency.** Two handoffs and their wakes per cold compile, against 8 to 10 s of a stopped core.
- **Declined: compile every entry and job program at the start and on `nvs reload`.** It covers only
  those two moments. The idle unload and a program first named later still stop a core, and it holds
  units for programs that may never run. The user chose the off-core compile alone.
- **Declined: one process-wide compile thread.** The per-core blocking pool already exists, is bounded,
  ends its threads at rest, and carries the panic back to the task. A second pool would duplicate all
  four.

**The rules.** Stage 3 rewrites the sentence at
`docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:16` to say that a cold compile
runs as one job on the core's blocking pool, charged to the process, and that a caller behind it parks.
It adds the two Declined items above. One sentence goes into
`docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md` naming a cold compile as work the
pool takes. `bun nv rules --render` after each.

**Website.** `bun nv proofs --owed --goal compile-off-the-core` names the features reached. Each gets a
`website/src/data/changes.json` entry of kind `fixed`, for example: "The first request to a program
that is not compiled yet no longer stops the other requests of its worker."

**Lanes.** Stages 1 and 2 both edit `script.rs` and `blocking.rs`, so they run in order, and one
session may take both. This goal sits behind `accept-fair-share` on the chain by the user's call. It
shares no file with it.

## Stages

### 1. the caller that claims a cold compile runs it as one job on its core's blocking pool, charged to the process

- [x] `crates/nvs-cli/src/script.rs:4537`: the three tests of the `off-core` check, written first in
  the module's tests. Each runs tasks on one core as `on_one_core` does
  (`crates/nvs-stdlib/src/session/sqlite.rs:904`), holds the compile at a `stop_point`, and reads
  `nvs_host::counts::Counts::blocking_jobs` and the task that finished, never a clock. Run once by
  name, and the result before the fix goes in `### State`.
  - [x] `stop_point::passed_on` records the thread each stop point was passed on.
  - [x] the three tests, and `marked_entry`, which keeps its scratch folder alive.
  - [x] run with the hand-off off: red as expected; run with it on: green.
- [x] `crates/nvs-cli/src/script.rs:1188` and `:3942`: the `Weak` self-handle, set with
  `Arc::new_cyclic` at every site that builds a `Compiler` in an `Arc`. Built as
  `Compiler::into_shared` instead; § *Standing decisions* says why.
- [x] `crates/nvs-host/src/blocking.rs:600`: the `run` form that charges neither the job's CPU time
  nor its leftover allocation to the calling request.
- [x] `crates/nvs-cli/src/script.rs:1990`: `unit`'s cold path, `take` and `report_loaded`, in that job
  with the `Detached` bracket opened on the pool thread.

### 2. a caller behind a compile's flight or the request-compile gate parks on its core and holds no pool thread

- [x] `crates/nvs-cli/src/script.rs:4537`: the two tests of the `parked` check, on one core with a
  pool bound of 2 set by `nvs_host::blocking::bound_this_core` (`blocking.rs:556`).
  - [x] `stop_point::passed_within`, which waits on a condition variable for a count of passes.
  - [x] the flight test with a bound of 2, and the gate test with a bound of 3.
  - [x] run against the one-job form: both red at the 60 s bound; run with the fix: green.
- [x] `crates/nvs-cli/src/script.rs:760` and `:869`: `Flight`'s wake list, a waiter on a core parks,
  and the landing wakes every one.
- [x] `crates/nvs-cli/src/script.rs:650`: `Gate`'s wake list, and the place freed wakes one waiter.
- [x] `crates/nvs-cli/src/script.rs:2269`: `take`'s claim loop waits through the parked form on a
  core, so the waiter never enters the pool.
  - [x] `take` split into `claim_or_answer` and `compile_claimed`.
  - [x] `cold_on_core`: `look` as one job, the claim and the gate on the core, the compile as a job.

### 3. the rule, the module doc, the feature proofs and the website say where a cold compile runs

- [x] `crates/nvs-cli/src/script.rs:131`: the module doc's paragraph on a waiter rewritten as a whole
  for what is now true.
- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:16` and
  `docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md:7`, as § *The rules* says, then
  `bun nv rules --render`.
- [ ] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`
- [ ] `bun nv proofs --owed --goal compile-off-the-core`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done, in commits `0661b43ce0` and `53e8929c9d`. On a core,
`Compiler::cold_on_core` (`crates/nvs-cli/src/script.rs:2193`) runs `look` as one job, the claim
and the gate on the core (`claim_or_answer`, `:2496`), and `compile_claimed` (`:2570`) as a second
job, charged to the process. `Flight` and `Gate` keep `RemoteWake` lists, and a waiter on a core
parks through `own_wake` and `park_on_core` (`:762`). Off a core nothing changed.

Both `parked` tests (`:6113`, `:6181`) and the three `off-core` tests are green, run once by name,
with `park_sites` and `at_most_two_request_started_compiles_run_at_once`. Against stage 1's
one-job form, both `parked` tests failed at their 60 s bound. The `off-core` test
`a_cold_compile_leaves_its_core_free_for_other_tasks` (`:5964`) passed only at its 60 s bound,
because its other task blocked the core on a std `recv` and the claim now runs on the core. That
task now parks on a `RemoteWake`, and the test runs in 0.25 s. Stage 3's module-doc item is done
(`script.rs:131`).

All six failures of the nightly CI run 48341303290 were already fixed at HEAD by commits after the
run's commit, `8e91f6267e`: serde 1.0.230 (`ca329969a1`), `Expand-Archive` for the Windows
`wit-bindgen` zip, the U+FFFD queue example (`7431720c80`) and the 500-round Miri cut
(`6758b29e63`). Each is an ancestor of HEAD, checked with `git merge-base --is-ancestor`.

No existing test is expected to go red. A test that blocks a core thread on a std channel while a
cold compile on that core is in flight now holds back the claim, as the `off-core` test did.

### Next

- Stage 3: `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:16` and
  `docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md:7`, as § *The rules* says, then
  `bun nv rules --render`. Name the two jobs and the parked waiters, and add the two Declined items.
- Then `bun nv proofs --owed --goal compile-off-the-core`, every proof it names, and the
  `website/src/data/changes.json` entries of § *Website*. Mark the new tests with `// covers:`
  first if `site --check changes` says a feature has not moved (playbook).

### Backlog
