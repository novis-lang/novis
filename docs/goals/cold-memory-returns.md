---
looper: 1
title: memory a burst used is given back once it goes cold
summary: "Reached when nvs lsp, nvs serve and nvs test --watch return to their resting memory after any burst: after 30 s with no work a process frees every result no open document needs, stops its workers and gives freed pages back; after 10 minutes the language server and a development server drop their compact results and kept code to the data folder's store and read them back on the next change; a program no request used for 10 minutes is unloaded and compiled from the store at its next request; idle database, HTTP and mail connections close after their idle time; a worker that ran a heavy request returns its cached blocks once its queue is empty; and a burst of any size leaves the resting memory within the bound on Windows and on Linux."
context: [crates/nvs-runtime/src/budget.rs, crates/nvs-runtime/src/alloc.rs, crates/nvs-lsp/src/workers.rs, crates/nvs-cli/src/script.rs, docs/rules/programs.md]
stages:
  - id: 1
    title: "the rules say what a cold process keeps, and when it gives the rest back"
    status: open
  - id: 2
    title: "the probes measure resting memory after a burst, and the counted tests fail on today's code"
    status: open
    context: [tools/nv/cmd/lsp-start.ts, tools/nv/cmd/serve-mem.ts]
  - id: 3
    title: "after 30 s with no work, every process frees its warm state and gives pages back"
    status: open
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-server/src/serve.rs]
  - id: 4
    title: "after 10 minutes, compact results and kept code go to the store, and a cold program is unloaded"
    status: open
    context: [crates/nvs-cli/src/cache/per_file.rs]
  - id: 5
    title: "every connection pool closes an idle connection"
    status: open
    context: [crates/nvs-db/src/conn.rs]
  - id: 6
    title: "a burst of any size leaves the resting memory within the bound, on Windows and on Linux"
    status: open
  - id: 7
    title: "the feature proofs and the website"
    status: open
    context: [docs/examples/tools/editor/nvs-lsp/about.md, docs/examples/tools/server/nvs-reload/about.md, website/src/data/changes.json]
  - id: 8
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: warm-idle
    stage: 3
    name: "after the short idle, the language server and a server hold no full result of a closed file, no worker thread and no cached block a burst left"
    run: [cargo, test, --test, cold_memory]
    tests: [an_idle_language_server_keeps_only_open_documents_full_results, an_idle_language_server_has_no_worker_thread, an_idle_server_worker_returns_its_cached_blocks, a_heavy_request_leaves_no_cached_blocks_once_its_worker_is_idle]
    timeout: 1800
  - id: cold-idle
    stage: 4
    name: "after the long idle, compact results and kept code are in the store and not in memory, the next change reads them back and does the same work, and a cold program is unloaded and compiled from the store at its next request"
    run: [cargo, test, --test, cold_memory]
    tests: [a_long_idle_moves_compact_results_and_kept_code_to_the_store, the_change_after_a_long_idle_does_the_work_a_warm_one_does, a_program_unused_for_the_long_idle_is_unloaded, an_unloaded_program_answers_its_next_request_from_the_store]
    timeout: 1800
  - id: pools
    stage: 5
    name: "every connection pool closes a connection idle past its idle time"
    run: [cargo, test, --test, cold_memory]
    tests: [every_pool_closes_a_connection_idle_past_its_idle_time]
    timeout: 1800
  - id: rest-lsp
    stage: 6
    name: "after a burst of walks and the long idle, the language server rests within the bound of its resting memory before the burst, on Windows"
    run: [bun, nv, lsp-start, --copies, "16", --walk, "300", --rest, --max-rest-rise, "16"]
    timeout: 3600
  - id: rest-serve
    stage: 6
    name: "after a burst of reloads and heavy requests and the long idle, a development server rests within the bound of its resting memory before the burst, on Windows"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --bursts, "100", --rest, --max-rest-rise, "16"]
    timeout: 3600
  - id: rest-serve-linux
    stage: 6
    name: "the same rest after a burst, on Linux"
    run: [bun, nv, serve-mem, --linux, --copies, "16", --mode, development, --bursts, "100", --rest, --max-rest-rise, "16"]
    timeout: 3600
  - id: proofs
    stage: 7
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, cold-memory-returns]
    timeout: 600
  - id: close
    stage: 8
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, cold-memory-returns]
    timeout: 900
---

# memory a burst used is given back once it goes cold

## Why

A long-lived process keeps what a burst made. A developer works fast for an hour, then edits one file an
hour later, and the language server and the development server still hold the burst's results, worker
threads and freed pages. A server that ran one heavy job, or a program a request uses once a month, keeps
its compiled code, its warm results, its connections and its workers' cached blocks until it stops. The
other goals bound growth over many edits. None of them makes a process come back down once the work is
over.

What exists: `nvs_runtime::budget::return_freed_memory` (`crates/nvs-runtime/src/budget.rs:1425`) gives
freed pages back, and a server calls it after each compile (`crates/nvs-cli/src/script.rs:1434`).
`release_pooled_blocks` (`budget.rs:1437`) returns one thread's cached blocks, and only a thread about to
end calls it. The language server's workers stop when no entry waits (`crates/nvs-lsp/src/workers.rs:53`).
A program's compiled unit stays in the table for the life of the process.

## Standing decisions

**The user's calls.** Memory that is not used for a while is freed, so it never only grows: the editor,
the language server and the server give back everything unused or cold once a burst is over. The same
for a server that ran a heavy job or rare programs (the user, 2026-11-30).

**The session's calls, unconfirmed by the user, each with its fallback:**

- **Resting memory does not depend on the burst.** A process at rest holds its baseline plus what an
  open document or a request in flight needs. The checks measure resting memory before and after a
  burst, and the rise is bounded: `--max-rest-rise 16` MB.
- **Two idle times, constants, no settings.** The short one is 30 s with no request, edit, compile or
  job: everything cheap to rebuild goes. The long one is 10 minutes: what costs one read of the store to
  rebuild goes too. Each is one deadline on a wait the process already does, so an idle process wakes
  twice and then not again until work arrives (idle near zero).
- **The short idle frees:**
  - every full result no open document needs, and every result of a closed document;
  - the language server's worker threads, which the next job starts again;
  - semantic-token and code-lens answers kept for closed documents;
  - the old type table after a rebuild, if one is still held;
  - each server worker's cached blocks. A worker whose queue stays empty for the short idle calls
    `release_pooled_blocks` before it waits again;
  - then `return_freed_memory` once.
- **The long idle frees what `warm-start`'s store holds.** The compact results of every file, and under
  `[opcache] incremental` the kept code. Both are in the store already. The next change reads the records
  of the files it needs, and an unchanged file is never read. Cost of the next change after a long idle:
  one read of the records it needs. Fallback: if that read costs more than the work it saves on the large
  tree, the compact results stay and only the kept code goes.
- **A program no request used for the long idle is unloaded.** Its unit leaves the table once no request
  holds it (`rule:config/a-request-keeps-the-unit-it-resolved`), and its next request compiles it from the
  store as a first request does. This is not "made on first use" on the request path: a cold program's
  first request already compiles today. In production, with the store warm, that compile skips the front
  end of every unchanged file. Fallback: if the first request after an unload costs a production request
  more than a warm hit does now, production unloads after one hour.
- **Every connection pool closes an idle connection.** Stage 5's `reader` subagent lists every pool: the
  database, the HTTP client, mail and file transfer. Each closes a connection idle past its idle time,
  and a pool without one gets one of 60 s. An idle pool holds no connection.
- **A heavy request gives back what it used.** Its memory is freed when it ends, as now. Its worker's
  cached blocks go back at the short idle. A large allocation is already returned when it is freed.
- **The probes measure rest.** `bun nv lsp-start --rest` and `bun nv serve-mem --rest` take a sample
  before the burst after the long idle, run the burst, wait the long idle again, and print both resting
  figures and the rise. `--max-rest-rise <MB>` exits 1 above it. The probes run the idle times with the
  test hook below, so a run takes minutes, not tens of minutes.
- **Tests wait on events.** A test-only hook moves the process's idle clock, so a test of the short and
  the long idle never sleeps.

**Declined.** A setting for each idle time: no user needs another number, and a process with no work
costs nothing either way. Freeing on memory pressure alone: the system's pressure signal differs per
platform, and a quiet process should be small anyway. Dropping the open documents' results: the developer
is looking at them.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`,
and the session ends `BLOCKED <the stage> not landed in two sessions`. A rise above the bound is a leak:
the stage finds its owner through the probes' per-thread and per-heap lines.

**Lanes.** Stage 3's language-server half and its server half touch disjoint files and can run beside
each other. Stage 5 touches only the pool crates and can run as a side goal at any time. Stage 4 needs
`warm-start`'s records.

**Website.** `changed` entries: `nvs lsp` gives memory back when you stop working; `nvs serve` gives
memory back after a heavy request and unloads programs nobody uses.

## Stages

### 1. the rules say what a cold process keeps, and when it gives the rest back

- [ ] `docs/rules/programs.md:1`: a new rule, `programs/a-cold-process-gives-memory-back`, with the two
  idle times, what each frees, the rest bound and § *Declined*. `bun nv rules --check` passes.

### 2. the probes measure resting memory after a burst, and the counted tests fail on today's code

- [ ] `tools/nv/cmd/lsp-start.ts:89` and `tools/nv/cmd/serve-mem.ts:446`: `--rest` and
  `--max-rest-rise`, with the idle hook.
- [ ] `crates/nvs-runtime/src/budget.rs:1425`: the test-only idle clock hook.
- [ ] `crates/nvs-cli/tests/cold_memory.rs:1`: every test the checks name, each with
  `#[ignore = "fails until cold-memory-returns stage <n>"]`, each run once by name.
- [ ] Run `rest-lsp` and `rest-serve` once on today's code, and put the rises in the commit body.

### 3. after 30 s with no work, every process frees its warm state and gives pages back

- [ ] `crates/nvs-lsp/src/server.rs:310`: the short idle deadline on the main loop's wait, and what it
  frees. `crates/nvs-lsp/src/workers.rs:562`: `stop` at the short idle.
- [ ] `crates/nvs-server/src/serve.rs:1`: a worker whose queue stays empty for the short idle returns its
  cached blocks.
- [ ] `crates/nvs-cli/src/script.rs:2177`: the watch thread's short idle frees the compile's warm state.
- [ ] The `warm-idle` tests lose their `#[ignore]` and pass, run once by name.

### 4. after 10 minutes, compact results and kept code go to the store, and a cold program is unloaded

- [ ] `crates/nvs-lsp/src/graph.rs:1`: the long idle drops compact results, and a request reads back the
  records it needs.
- [ ] `crates/nvs-cli/src/cache/per_file.rs:87`: kept code is dropped at the long idle.
- [ ] `crates/nvs-cli/src/script.rs:298`: a path entry unused for the long idle is unloaded once no
  request holds its unit.
- [ ] The `cold-idle` tests lose their `#[ignore]` and pass, run once by name.

### 5. every connection pool closes an idle connection

**Split:** a `reader` subagent lists every connection pool in `crates/` with its idle time, as
`file.rs:NN` and one line each.

- [ ] `crates/nvs-db/src/conn.rs:1`, and each pool the list names: an idle time on each.
- [ ] The `pools` test loses its `#[ignore]` and passes, run once by name.

### 6. a burst of any size leaves the resting memory within the bound, on Windows and on Linux

- [ ] Run `rest-lsp`, `rest-serve` and `rest-serve-linux`. Put the resting figures in the rule and the
  commit body.
- [ ] Where a rise is above the bound, the owner is found and fixed, and the run is repeated once.

### 7. the feature proofs and the website

- [ ] `docs/examples/tools/editor/nvs-lsp/about.md:1` and `docs/examples/tools/server/nvs-reload/about.md:1`:
  a quiet process gives memory back.
- [ ] `website/src/data/changes.json:1`: the two entries of § *Standing decisions*.
- [ ] `bun nv proofs --owed --goal cold-memory-returns` names nothing.

### 8. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Nothing is built. Stages 3 and 5 can start once `one-change-graph` has landed. Stage 4 needs `warm-start`.

### Next

Stage 5 runs as a side goal now. `rule:programs/memory-priority`

- [ ] `crates/nvs-db/src/conn.rs:1`: the list of pools and their idle times, from a `reader` subagent.
- [ ] `crates/nvs-cli/tests/cold_memory.rs:1`: `every_pool_closes_a_connection_idle_past_its_idle_time`.
- [ ] `crates/nvs-db/src/conn.rs:1`: each pool without an idle time gets one of 60 s.

### Backlog
