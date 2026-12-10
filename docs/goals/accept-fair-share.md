---
looper: 1
title: "every core takes a fair share of new connections, and queue workers run on every core"
summary: "Reached when a core of nvs serve stops accepting while it holds more than its share of the process's in-flight connections and jobs, a burst of concurrent connections spreads over every live core, a wedged core's queue is still drained by the others, and the [queue] workers are armed round-robin over every core."
context: [docs/rules/http-server/the-accept-fan-out-is-one-worker-per-core.md, docs/rules/http-server/a-wedged-core-is-shed-never-killed.md]
stages:
  - id: 1
    title: "a core accepts only while it holds at most its share of the process's load, and a burst spreads over every live core"
    status: done
    context: [crates/nvs-server/src/admit.rs, crates/nvs-host/src/watchdog.rs, docs/rules/concurrency/try-the-syscall-then-park.md]
  - id: 2
    title: "the queue workers are armed round-robin over every core, and a running job counts in its core's share"
    status: done
    context: [crates/nvs-cli/src/worker.rs, docs/rules/concurrency/one-process-serves-requests-schedules-and-jobs.md, docs/rules/concurrency/who-runs-a-job-is-configuration.md]
  - id: 3
    title: "the feature proofs, the configuration comments and the website say what changed"
    status: done
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: share
    stage: 1
    name: "a burst of concurrent connections spreads over every live core, a core over its share accepts nothing, a wedged core's queue is drained by the others, and no connection waits while a core is under its share"
    run: [cargo, test, --test, accept_share]
    tests: [a_burst_of_concurrent_connections_spreads_over_every_core, a_core_over_its_share_accepts_nothing_until_one_of_its_connections_ends, a_wedged_core_leaves_its_connections_to_the_others, a_connection_waits_for_no_core_while_another_is_under_its_share, one_connection_at_a_time_stays_on_one_core]
    timeout: 1800
  - id: jobs
    stage: 2
    name: "the queue workers run on every core, a running job counts in its core's share, and a reload re-arms each core's part of the count"
    run: [cargo, test, --test, accept_share]
    tests: [queue_workers_are_armed_round_robin_over_every_core, a_running_job_counts_in_its_cores_share, a_reload_rearms_each_cores_part_of_the_queue_workers]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, accept-fair-share]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, accept-fair-share]
    timeout: 900
---

# every core takes a fair share of new connections, and queue workers run on every core

## Why

Under `nvs serve` with several workers and a proxy that opens one connection per request, new
connections land very unevenly: one core takes about half, the next a large part of the rest, and the
last takes none. Every queue job runs on core 0. Each core has its own database pool per key
(`crates/nvs-runtime/src/pool.rs:4`), so a burst of concurrent requests meets one core's `max`, waits
the pool's `acquire`, and fails with "already holds its `max` of N connections on this core"
(`crates/nvs-stdlib/src/db/open.rs:367`) while the other cores hold none. The pool's own sizing,
`cores × max` (`pool.rs:58`), assumes the load spreads.

The cause, read from the code:

- Every core holds a `dup` of each listening socket (`crates/nvs-cli/src/serve.rs:3774`) and registers
  it in its own mio reactor, with no `EPOLLEXCLUSIVE` and no `SO_REUSEPORT`. Every core is woken by a new
  connection, and the first one to run wins. That is usually the core that is already awake.
- The winner accepts again at once (`crates/nvs-server/src/serve.rs:3859`, `crates/nvs-host/src/net.rs:831`),
  so it drains a whole burst and holds every concurrent request of it.
- Only the ticking core arms the queue workers (`crates/nvs-cli/src/serve.rs:1033`, `:2223`), so every
  job runs on core 0, beside the requests that core already wins most of.

## Standing decisions

**A core accepts only while its own load is at most its share.** The load of a core is its open
connections, over every listener, plus the queue jobs running on it. The share is the process's load
divided by the live cores, rounded up. Live cores are `[server] workers` less the ones the watchdog
reports wedged (`crates/nvs-host/src/watchdog.rs:563`). The check runs before every `accept`, so a core
at its share takes one more and then stops, and one request at a time stays on the one warm core.

- **The counts.** One counter per core, padded to a cache line, written only by its own core and read by
  every core. A core sums the counters before it accepts, so no core writes a line another core writes.
  That is O(cores) relaxed loads per accepted connection and no shared read-modify-write. Safe default if
  the sum shows in a count-based bench: one process-wide `AtomicUsize` beside them, as admission's
  `in_flight` is (`crates/nvs-server/src/admit.rs:175`).
- **A core over its share parks on its own connections, not on the listener.** A connection that ends
  already wakes the accept loop (`crates/nvs-server/src/serve.rs:3860`), and the loop reads the share
  again before it calls `accept`. The drain still wakes it.
- **No connection waits while a live core is under its share.** A core over its share that the listener
  woke wakes the accept task of the core with the lowest load, through the remote wake the reactor
  already has (`crates/nvs-host/src/reactor.rs:1026`). Each core publishes that wake once, at start.
  Safe default if a test shows a missed wake: the woken core over its share accepts that one
  connection, so the bound is broken by one and no connection waits.
- **One accept per turn.** After it spawns a connection, the accept loop hands its turn back once before
  the next `accept`, so the cores that woke split a burst. If `nvs_host` has no such call, it gains one:
  the task goes to the back of its core's run queue. That is one run-queue push per accepted connection.
- **The queue stays shared.** A wedged core runs nothing and so accepts nothing, and the other cores
  drain the one queue, as `rule:http-server/a-wedged-core-is-shed-never-killed` says. A wedged core
  leaves the live count, so the others' share grows to carry its part.
- **The same on every platform.** Linux, macOS and Windows take the same check. Windows keeps its
  process-wide accept lock (`crates/nvs-host/src/net.rs:635`).
- **Memory.** One padded counter per core and one remote wake per core, paid at start. O(cores).
- **Latency.** One sum and one compare per accept, and one run-queue push per connection. Light
  sequential traffic stays on a warm core. Concurrent traffic spreads.

**The queue workers are armed round-robin over every core.** Worker `i` of `[queue] workers` runs on core
`i % [server] workers`. The ticker, the scrape listener and the pushes stay on core 0. The storage check
(`queue_storage_is_current`, `crates/nvs-cli/src/serve.rs:2058`) is asked once, before any core arms a
worker or accepts. A reload that changes `workers` or `connection` re-arms each core's part through that
core's own `Crew` (`crates/nvs-cli/src/worker.rs:496`). A running job counts in its core's load. `nvs run`
arms every worker on its one core, as now.

- **Memory.** The worker connections are the same count as now, spread over the cores. Each core's
  part is `ceil(workers / cores)` at most.
- **Latency.** A CPU-heavy job no longer always lands on the core that runs the ticker.

**How stage 1 built it.** These settle what the bullets above left open.

- **The share lives in `nvs-server`, `crates/nvs-server/src/share.rs`.** `Serving::sharing(cores)` sizes
  it, and `nvs serve` calls it with `[server] workers`. A `Serving` with no share checks nothing, so
  every embedder, `nvs run` and every older test keeps its behaviour. A core takes its `Seat` once per
  thread, and its accept loops, one per listener, share it.
- **A parked loop leaves a fresh `RemoteWake` in its core's slot each time it parks.** A
  `RemoteWake` is one-shot, so a wake published once at start cannot be reused. The slot's list is
  taken only on the over-share path. The live count reads the watchdog's `Shed` through
  `Admission::wedged_cores`.
- **A change in the wedged count wakes every parked loop.** A wedge raises every other core's share,
  and with the other cores wedged or parked nothing else would wake a loop now under it.
  `Shed::on_change` (`crates/nvs-host/src/watchdog.rs`) takes one callback, called under the
  watchdog's lock when the wedged count moves, and `Share::follow` sets it at the first seat.
- **The tests wedge cores to pick where connections land.** A request for `/wedge` arms a due
  deadline on its task and blocks its core's thread until the test drops a sender. A watched fleet
  (`Watchdog::with`, 200 ms margin, 20 ms sweep) sheds the wedged cores, an unwatched one keeps them
  in the live count.
- **The turn is handed back with `suspend_current(Waiting::Yielded)`,** which already exists. It runs
  only where the server has a share, so a server of one core keeps its run order.
- **The tests drive four real cores through `nvs_server::serve_on_this_core`, not `nvs serve`.** The
  handler answers with its core's index, so no response header and no debug record is added. A client
  holds its connection open after the answer, so the connection stays in its core's load.

**Declined:**

- **`SO_REUSEPORT` with one socket per core.** The kernel's hash ignores load. Connections hashed to a
  wedged core wait in its queue until they time out, which breaks
  `rule:http-server/a-wedged-core-is-shed-never-killed`. A reload that closes a core's socket resets
  the connections queued on it. It balances only on Linux, a socket systemd passed cannot be split, and
  a Unix socket cannot take it.
- **`EPOLLEXCLUSIVE`.** It wakes one waiter, last in first out, which concentrates the load further.
- **One database pool shared by every core.** It reverses `rule:security/db-pool-reset-is-a-boundary`'s
  per-core pool and puts a lock on the acquire path.
- **A `[server]` key for the share.** The rule has no number an operator could need to tune.

**The rules.** Stage 1 adds the share to `rule:http-server/the-accept-fan-out-is-one-worker-per-core`,
with the Declined list above, and one sentence to `rule:http-server/a-wedged-core-is-shed-never-killed`.
Stage 2 changes `rule:concurrency/one-process-serves-requests-schedules-and-jobs`'s *Memory* and
*Latency* lines. `bun nv rules --render` after each.

**How stage 2 built it.**

- **`crate::worker::part_of(workers, Place)`** is the split: worker `i` on core `i % cores`, so the
  first `workers % cores` cores run one more. Every core has a `Crew`, its keep task included, which
  is one polling task per core. `Crew::len` counts this core's part only.
- **The storage check is `queue_at_boot`, asked in `run_serve` after the listeners are handed out
  and before any core starts.** A refusal returns the boot's exit code with nothing serving, so the
  core-level drain on refusal is gone.
- **Core 0 says each change once for the process.** `arming N queue workers` and a reload's
  `N queue workers started` and `... stop after the current job` lines name the process's totals,
  printed by the crew of core 0 alone. So `live_config.rs`'s log assertions hold on any core count.
- **A claimed job holds a `Running` guard on its core's seat from its claim to its write-back,** in
  `worker::round`. The seat is `Serving::seat()`, taken by `serve_on_worker` before the accept loops,
  which find the same slot through the thread-local.
- **The `jobs` tests compare the spool's `writer`, not a new field.** Each core's thread writes its
  own spool, so two lines with one `writer` were written on one core. The writer's last number is
  the order in which threads first wrote (`writer_id`, `crates/nvs-runtime/src/spool.rs`), not the
  core's index, so a test compares writers and never reads an index out of one. The tests read the
  sealed `.spool` files under the data folder directly, so no `nvs debug` ingest runs.
- **Each test job holds its worker until the test releases it.** A job writes `started-<n>.txt`
  and waits for `release.txt`, so four started jobs are four workers, and no wait is on time.

**Website.** `website/src/data/changes.json` gets a `changed` entry for `[server] workers` and one for
`[queue] workers`, with the feature ids `bun nv proofs --owed --goal accept-fair-share` prints. For
example: "New connections now spread over every worker. A worker that is busy takes no more than its
share." The comments above `[server] workers` (`crates/nvs-config/src/default.toml:729`) and `[queue]
workers` (`default.toml:1237`) say where the work runs.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** `session-store-one-job` edits `crates/nvs-cli/src/worker.rs`, so this goal runs after it on
the chain. Stage 1 touches the accept path alone. Stage 2 touches the queue's arming alone. The two
share only the per-core counter, which stage 1 lands, so they run in order.

## Stages

### 1. a core accepts only while it holds at most its share of the process's load, and a burst spreads over every live core

- [x] `crates/nvs-cli/tests/accept_share.rs:1`: the five tests of the `share` check, written first with
  `[server] workers = 4` and a handler that holds its connection until the test releases it. Each reads
  which core served a request from the debug index's `writer` or a response header, never a clock. Run
  once by name, and the result before the fix goes in `### State`.
  - [x] the four-core harness (`Fleet`), whose handler answers with its core's index
  - [x] `a_burst_of_concurrent_connections_spreads_over_every_core` and
    `one_connection_at_a_time_stays_on_one_core`, green
  - [x] `a_core_over_its_share_accepts_nothing_until_one_of_its_connections_ends`
  - [x] `a_wedged_core_leaves_its_connections_to_the_others`
  - [x] `a_connection_waits_for_no_core_while_another_is_under_its_share`
- [x] `crates/nvs-server/src/serve.rs:3850`: the per-core load counter beside `outstanding`, counted
  over every listener of the core, and the share check before `arrived_or_woken` at `:3870`.
- [x] `crates/nvs-server/src/serve.rs:3929`: the turn handed back after each spawned connection, and
  the `nvs_host` call for it if there is none.
- [x] `crates/nvs-host/src/reactor.rs:1026`: each core's published accept wake, and the wake of the core
  with the lowest load from a core over its share.
- [x] `crates/nvs-host/src/watchdog.rs:563`: the live-core count the share divides by.
- [x] `docs/rules/http-server/the-accept-fan-out-is-one-worker-per-core.md:9` and
  `docs/rules/http-server/a-wedged-core-is-shed-never-killed.md:1`, then `bun nv rules --render`.

### 2. the queue workers are armed round-robin over every core, and a running job counts in its core's share

- [x] `crates/nvs-cli/tests/accept_share.rs:1`: the three tests of the `jobs` check, on a SQLite queue.
  - [x] `queue_workers_are_armed_round_robin_over_every_core`
  - [x] `a_running_job_counts_in_its_cores_share`
  - [x] `a_reload_rearms_each_cores_part_of_the_queue_workers`
- [x] `crates/nvs-cli/src/serve.rs:2058`: the storage check asked once before any core starts, and
  `queue_on_this_core` at `:2061` armed on every core with that core's part.
  - [x] `queue_at_boot` in `run_serve`, before the fan-out
  - [x] `part_of` and `Place`, with the unit test of the split
- [x] `crates/nvs-cli/src/serve.rs:1770` and `crates/nvs-cli/src/worker.rs:496`: each core's `Crew` arms
  and re-arms its part on a reload, and the status counts at `serve.rs:5261` and `:5361` sum every core.
  - [x] `Crew::arm` and `Crew::follow` take the part
  - [x] core 0 prints the process's totals
- [x] `crates/nvs-cli/src/worker.rs:418`: a claimed job counts in its core's load until it ends.
- [x] `docs/rules/concurrency/one-process-serves-requests-schedules-and-jobs.md:45`, then
  `bun nv rules --render`.

### 3. the feature proofs, the configuration comments and the website say what changed

**Split:** an `Explore` subagent lists every website page, `about.md` and help text that says where
connections or queue jobs run, as `file:line` and one line each.

- [x] `crates/nvs-config/src/default.toml:729` and `:1237`: the two comments of § *Website*.
  - [x] Both comments say where the work runs, in the words a newcomer review accepted.
  - [x] The help cards `nvs agent show '[server] workers'` and `'[queue] workers'` print them.
- [x] Every page the subagent listed, reread and stamped with `bun nv site --stamp`.
  - [x] `server-workers`, `queue-workers` and `nvs-serve` `about.md` say where the work runs.
  - [x] `nvs-reload`'s `about.md` and help card reread, unchanged, stamped.
  - [x] The questions of `/reference/config/queue/`, `/config/server/` and `/cli/nvs-serve/` reread and stamped.
- [x] `website/src/data/changes.json:1`: the two entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`
  - [x] The `accept_share` tests carry `// covers:` markers, so the features they prove moved.
  - [x] `nvs-reload`'s old `unseen` record is gone, since an entry names it now.
- [x] `bun nv proofs --owed --goal accept-fair-share`, and every proof it names is written.
  - [x] `proofs --gate --goal accept-fair-share` is green, the reviews included.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done. Stage 3 rewrote the comments above `[server] workers` and `[queue]
workers` in `crates/nvs-config/src/default.toml`, added a paragraph to the `about.md` of
`config/server-workers`, `config/queue-workers` and `tools/server/nvs-serve`, and added two
`changed` entries at the top of `website/src/data/changes.json`. The eight `accept_share` tests
carry `// covers:` markers (`tools:server/nvs-serve`, `directive:server.workers`,
`directive:queue.workers`, `tools:server/nvs-reload`). A `reader` newcomer review found "share" and
"awake" undefined, so the texts now say "above the average" and "one at a time". `site --check
stale changes questions review` and `proofs --gate --goal accept-fair-share` are green.

`a_running_job_counts_in_its_cores_share` checks a bound: the core that ran the job took at most
one of two held connections. Without the job in the load it fails only when the kernel wakes the
job's core for both connections, so a green run does not prove the counting alone.

The nightly CI reds of run 48341303290 (head `8e91f6267e`) are all fixed by commits in HEAD after
that head, not yet pushed: serde 1.0.230 (`7616981df1`), the Miri round cut (`6758b29e63`), the
example's cut at U+FFFD (`7431720c80`), and `Expand-Archive` for wit-bindgen on Windows
(`805a2260a5`). The acceptance sweep reports them again until a push.

### Next

- Stage 4, the gate stage: the check the pack names (a full gate's `looper verify`, or a close's
  build, the `accept_share` tests by name and `bun nv close --goal accept-fair-share`).
- Tests that may go red: a help snapshot of `nvs serve` (its first help line changed to "the
  `[queue]` workers spread over every core"), and a snapshot of `nvs config dump` or of the default
  configuration (`crates/nvs-config/tests/snapshot.rs`), since the two comments in `default.toml`
  changed.

### Backlog
