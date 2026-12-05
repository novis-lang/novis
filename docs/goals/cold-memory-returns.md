---
looper: 1
title: memory comes back to where it started, and no operation leaves a byte behind
summary: "Reached when the process's live heap, counted by Novis's allocator layer, is back to its baseline to the byte after the long idle, whatever ran before, and the tenth run of every operation of nvs serve, nvs lsp and nvs test --watch leaves the live heap where the second left it; after 30 s with no work a process frees every result no open document needs, stops its workers and gives freed pages back; after 10 minutes the language server and a development server drop their whole analysis state and kept code to the data folder's store, and a program nobody used is unloaded; every process-lifetime cache is bounded by a constant or freed at the long idle; every connection pool closes an idle connection; LeakSanitizer runs in CI with every suppression named; the zero-growth suite is on the floor; and ten bursts leave the resting private memory without a trend on Windows and on Linux."
context: [crates/nvs-runtime/src/budget.rs, crates/nvs-runtime/src/alloc.rs, crates/nvs-lsp/src/workers.rs, crates/nvs-cli/src/script.rs, docs/rules/programs.md]
stages:
  - id: 1
    title: "the rules say memory comes back to its baseline, and what a cold process keeps"
    status: done
  - id: 2
    title: "the process's live heap is counted, and the zero-growth suite exists and fails on today's code"
    status: done
    context: [crates/nvs-cli/tests/incremental_reload.rs, crates/nvs-lsp/tests/incremental.rs]
  - id: 3
    title: "the probes measure resting memory and its trend over ten bursts"
    status: done
    context: [tools/nv/cmd/lsp-start.ts, tools/nv/cmd/serve-mem.ts]
  - id: 4
    title: "after 30 s with no work, every process frees its warm state and gives pages back"
    status: done
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-server/src/serve.rs]
  - id: 5
    title: "after 10 minutes, the whole analysis state and kept code go, and a cold program is unloaded"
    status: done
    context: [crates/nvs-cli/src/cache/per_file.rs, crates/nvs-lsp/src/session.rs]
  - id: 6
    title: "every connection pool closes an idle connection"
    status: done
    context: [crates/nvs-db/src/conn.rs]
  - id: 7
    title: "every process-lifetime cache is bounded or freed, and LeakSanitizer runs in CI"
    status: done
    context: [.github/workflows/ci.yml, tools/nv/cmd/deep.ts]
  - id: 8
    title: "every operation grows nothing, and ten bursts leave no trend, on Windows and on Linux"
    status: done
  - id: 9
    title: "the feature proofs and the website"
    status: done
    context: [docs/examples/tools/editor/nvs-lsp/about.md, docs/examples/tools/server/nvs-reload/about.md, website/src/data/changes.json]
  - id: 10
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: warm-idle
    stage: 4
    name: "after the short idle, the language server and a server hold no full result of a closed file, no worker thread and no cached block a burst left"
    run: [cargo, test, --test, cold_memory]
    tests: [an_idle_language_server_keeps_only_open_documents_full_results, an_idle_language_server_has_no_worker_thread, an_idle_server_worker_returns_its_cached_blocks, a_heavy_request_leaves_no_cached_blocks_once_its_worker_is_idle]
    timeout: 1800
  - id: cold-idle
    stage: 5
    name: "after the long idle the live heap is the baseline to the byte, the next change does the work a warm one does, and a cold program is unloaded and answers its next request from the store"
    run: [cargo, test, --test, cold_memory]
    tests: [after_the_long_idle_the_live_heap_is_the_baseline_to_the_byte, the_change_after_a_long_idle_does_the_work_a_warm_one_does, a_program_unused_for_the_long_idle_is_unloaded, an_unloaded_program_answers_its_next_request_from_the_store]
    timeout: 1800
  - id: pools
    stage: 6
    name: "every connection pool closes a connection idle past its idle time"
    run: [cargo, test, --test, cold_memory]
    tests: [every_pool_closes_a_connection_idle_past_its_idle_time]
    timeout: 1800
  - id: zero-growth-serve
    stage: 8
    name: "the tenth run of every server operation leaves the live heap where the second left it, error and cancel paths included"
    run: [cargo, test, --test, zero_growth]
    tests: [every_request_kind_grows_nothing, every_failing_request_kind_grows_nothing, a_cancelled_or_limited_request_grows_nothing, every_reload_kind_grows_nothing, nvs_reload_grows_nothing, a_scheduled_job_grows_nothing, a_watched_test_run_grows_nothing]
    timeout: 3600
    floor: true
  - id: zero-growth-lsp
    stage: 8
    name: "the tenth run of every language server request and edit kind leaves the live heap where the second left it"
    run: [cargo, test, --test, lsp_zero_growth]
    tests: [every_request_kind_grows_nothing, every_edit_kind_grows_nothing, open_and_close_grow_nothing, a_disk_change_grows_nothing]
    timeout: 3600
    floor: true
  - id: rest-lsp
    stage: 8
    name: "ten bursts of walks leave the language server's resting live heap without a trend, and its private bytes within 10 MB, on Windows"
    run: [bun, nv, lsp-start, --copies, "16", --walk, "100", --rest, --bursts, "10", --max-live-trend, "0", --warn-trend, "1", --max-trend, "10"]
    timeout: 9000
  - id: rest-serve
    stage: 8
    name: "ten bursts of reloads and heavy requests leave a development server's resting live heap without a trend, and its private bytes within 10 MB, on Windows"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --bursts, "10", --rest, --max-live-trend, "0", --warn-trend, "1", --max-trend, "10"]
    timeout: 3600
  - id: rest-serve-linux
    stage: 8
    name: "the same, on Linux"
    run: [bun, nv, serve-mem, --linux, --copies, "16", --mode, development, --bursts, "10", --rest, --max-live-trend, "0", --warn-trend, "1", --max-trend, "10"]
    timeout: 3600
  - id: proofs
    stage: 9
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, cold-memory-returns]
    timeout: 600
  - id: close
    stage: 10
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, cold-memory-returns]
    timeout: 900
---

# memory comes back to where it started, and no operation leaves a byte behind

## Why

A long-lived process keeps what a burst made. A developer works fast for an hour, then edits one file an
hour later, and the language server and the development server still hold the burst's results, worker
threads and freed pages. A server that ran one heavy job, or a program a request uses once a month, keeps
its compiled code, its warm results, its connections and its workers' cached blocks until it stops. And a
few kilobytes left behind per request, edit or reload add up to gigabytes over weeks.

The other goals bound growth with figures of the system's memory: 0.75 MB per reload, 0.05 MB per edit.
Those catch a large leak and miss a small one, and no figure the system reports can catch one of a few
kilobytes. What exists to build on:

- `nvs_runtime::budget::live_bytes` and `thread_live_bytes` (`crates/nvs-runtime/src/budget.rs:1229`,
  `budget.rs:1240`) count one thread's balance of allocated and freed bytes. Nothing sums them for the
  process.
- `return_freed_memory` (`budget.rs:1425`) gives freed pages back, and a server calls it after each
  compile (`crates/nvs-cli/src/script.rs:1434`). `release_pooled_blocks` (`budget.rs:1437`) returns one
  thread's cached blocks, and only a thread about to end calls it.
- The language server's workers stop when no entry waits (`crates/nvs-lsp/src/workers.rs:53`). A
  program's compiled unit stays in the table for the life of the process.
- CI's ASAN jobs run with `detect_leaks=0` (`.github/workflows/ci.yml:1833`), so LeakSanitizer never runs.

## Standing decisions

**The user's calls** (2026-11-30):

1. Memory that is not used for a while is freed, so it never only grows: the editor, the language server
   and the server give back everything unused or cold once a burst is over, and so does a server that
   ran a heavy job or rare programs.
2. There is no memory leak whatsoever. Memory always comes back to the initial usage. Even a few
   kilobytes per change, request or command add up, so none is allowed.
3. (d31, 2026-12-03) Stage 5 gets one more session, on the index item the handoff named, past its
   two-session stop.
4. (d32, 2026-12-03) Stage 7 gets up to three more sessions past its two-session stop. Each
   LeakSanitizer report is fixed at its owner, and only what lives for the process on purpose is
   suppressed. Then `detect_leaks` is turned on in CI.
5. (d38, 2026-12-04) Stage 8 ends at session 19. The file-set history steps and mimalloc's resting
   swing on Linux move to ### Backlog. Stages 9 and 10 hold to the two-session stop.
6. (2026-12-05) The rest checks fail on the live heap's trend, at 0 bytes. The private bytes warn
   above 1 MB and fail above 10 MB. After stage 10 the sweep went red 4 times in 17 sessions. Each
   time the cause was the private bytes' swing, with no live byte behind it (0.26, 4.09 and
   -0.17 MB on the same code), so the 1 MB bound failed the same code at random.

**The session's calls, unconfirmed by the user, each with its fallback:**

- **"Exact" is measured where it can be exact: the live heap.** Every allocation goes through Novis's
  allocator layer, so the process's live heap is a count of bytes, exact to the byte. The memory the system
  reports is not: the allocator keeps pages and metadata, a page is 4 KiB, and the binary's own pages
  come and go. So the rule has two halves. The live heap returns to its baseline to the byte. The system's
  figure shows no trend over ten bursts.
- **The process's live heap is one sum.** `budget::process_live_bytes` sums every thread's balance,
  including what threads that ended left, through a registry of the per-thread counters that exist now.
  Cost: one pointer per thread, and a sum only when it is read. Nothing changes on the request path.
- **The baseline is taken after the first long idle.** A process starts, does its first work, and reaches
  its first long idle. What it holds then is the baseline: every one-time table, such as the `Core` name
  table, is in it once. After every later long idle the live heap equals the baseline to the byte,
  whatever ran in between. `after_the_long_idle_the_live_heap_is_the_baseline_to_the_byte` runs a burst of
  every operation kind and compares.
- **Every operation grows nothing.** The zero-growth suite runs each operation kind ten times and
  compares the live heap after the second run with the live heap after the tenth, after both reached
  rest. The first run is warm-up. Any difference fails, even one byte. Ten runs are enough because the
  compare is exact to the byte: a leak of one byte per run shows after one more run, and ten runs also
  catch growth that happens only every few runs. Each suite uses small apps of a few files, and the two
  suites together run in at most 60 s in a debug build. The kinds:
  - `nvs serve`: every kind of request in a test app (a plain page, a database query, an HTTP client call,
    a session, an upload, a template, a JSON body), every failing one (a thrown error, a 404, a refused
    access), a cancelled request, a request stopped by its memory limit and one stopped by its time limit;
    every kind of reload (body, method, a failing edit, a stopped compile); `nvs reload`; a scheduled job;
  - `nvs test --watch`: one watched run;
  - `nvs lsp`: every request kind `editor-at-speed` lists, every edit kind, an open and a close, and a disk
    change.

  Error, cancel and limit paths are in the list because a leak hides on the way out that tests rarely
  take (AGENTS.md: "every way out releases what the normal one does").
- **The zero-growth suite is on the floor** (`floor: true`). Every later goal keeps it green, so a leak
  that a later change adds fails that goal's gate.
- **The long idle drops the whole analysis state.** The change graph's compact results, the type table,
  the interner and the kept code all go, and so does every program unit no request used. They are all in
  `warm-start`'s store, and the next change or request reads back only what it needs. This is what makes
  the resting heap independent of history: nothing that grew with the work survives the long idle.
  Fallback: if reading the state back costs the next change more than the work it saves on the large tree,
  the compact results stay and are counted in the baseline as a fixed size per file. The type table and
  interner still go, because they grow with every new name.
- **Every process-lifetime cache is bounded by a constant or freed at the long idle.** A `reader`
  subagent lists every `static`, `OnceLock`, `thread_local!`, `Box::leak` and global map in `crates/`
  that can grow at run time, as `file.rs:NN` and one line each. Each one is either bounded by a constant
  that no input changes, or freed at the long idle. The rule carries the list with each one's bound.
  Something that grows with input and lives for the process is a leak, and is fixed.
- **LeakSanitizer runs in CI.** The ASAN jobs run with `detect_leaks=1`. Every allocation that lives for
  the process on purpose has a named entry in `tools/asan/lsan.supp`, with the reason and its bound. An
  entry with no reason fails `bun nv lints`. `bun nv deep` runs the same job locally. LeakSanitizer finds
  memory nothing can reach. The zero-growth suite finds memory that is reachable but should not be. Both
  are needed.
- **Two idle times, constants, no settings.** The short one is 30 s with no request, edit, compile or
  job. The long one is 10 minutes. Each is one deadline on a wait the process already does, so an idle
  process wakes twice and then not again until work arrives (idle near zero).
- **The short idle frees what is cheap to rebuild:**
  - every full result no open document needs, and every result of a closed document;
  - the language server's worker threads, which the next job starts again;
  - semantic-token and code-lens answers kept for closed documents;
  - each server worker's cached blocks: a worker whose queue stays empty for the short idle calls
    `release_pooled_blocks` before it waits again;
  - then `return_freed_memory` once.
- **A program unloaded at the long idle answers its next request from the store.** Its unit leaves the
  table once no request holds it (`rule:config/a-request-keeps-the-unit-it-resolved`). Its next request
  compiles it as a first request does today, with the front end of every unchanged file skipped by
  `warm-start`. Fallback: if that costs a production request more than a warm hit does now, production
  unloads after one hour.
- **Every connection pool closes an idle connection.** A `reader` subagent lists every pool: the
  database, the HTTP client, mail and file transfer. Each closes a connection idle past its idle time,
  and a pool without one gets one of 60 s. An idle pool holds no connection.
- **The rests show no trend of the live heap.** `bun nv lsp-start --rest --bursts 10` and `bun nv serve-mem
  --rest --bursts 10` run ten bursts, each followed by the long idle through the test hook, and sample
  the resting live heap and private memory after each. `--max-live-trend 0` fails when the median live
  heap of the last three rests is above the median of bursts 2 to 4. The private bytes warn above 1 MB
  (`--warn-trend 1`) and fail above 10 MB (`--max-trend 10`), as the user's call 6 says. A burst runs
  hundreds of operations, so a kilobyte per operation shows as megabytes.
  The other goals' per-reload and per-edit figures stay as they are: the live-heap suite is the exact
  check.
- **Tests wait on events.** A test-only hook moves the process's idle clock, so no test sleeps.
- **Test cost is budgeted.** This goal's other new Rust tests add at most 30 s to a debug `cargo test`
  in total, beside the zero-growth suites' 60 s. Every tree a test generates has at most 200 files, and
  lives in memory where the test allows. "The same work at every size" is proven by exact counts at two
  small sizes, such as 20 and 160 files, because a count is exact at any size. Every run on the large
  `--copies 16` tree, `rest-lsp`, `rest-serve` and `rest-serve-linux` among them, is a one-time
  acceptance check of its stage. It is never a CI step and never `floor: true`. The two `zero-growth`
  checks are the only `floor: true` checks.

- **A test reads a running server's live heap on its reload endpoint.** The endpoint's `heap 1` line
  answers `{"live":N}` from `process_live_bytes`. Only the serving account reaches the endpoint, so
  it needs no test-only switch, and an operator can read the same figure. The reading includes the
  endpoint's own connection, which is the same size at every reading. Fallback: a test-only
  environment variable that logs the figure.
- **The language server's suite runs the server in the test process**, as `walk.rs` does, on a
  connection in memory. The sum is the process's, so the suite's cases run one at a time under one
  lock, and the client clears what it kept of each run before a reading.
- **A thread links into the sum from the publish path, not the allocation path.** A new thread's
  marks start far from its balance, so its first allocation reaches `gauge::report`, and an ended
  thread's later frees reach it the same way. The allocation path is unchanged.

- **A watched test run prints its live heap only for a test.** `nvs test --watch` has no reload
  endpoint. Under the test-only environment variable `NVS_TEST_HEAP`, it prints `heap <N>` with
  `process_live_bytes` on standard error after each run's `Waiting for a file to change.` line, and
  `a_watched_test_run_grows_nothing` reads that line. Nothing changes for a user. Fallback: the watch
  opens a reload endpoint that answers `heap 1` alone.
- **A server case is at rest once its heap stays the same for 700 ms**, which is longer than the
  suite's `wall_time` of 500 ms. A cancelled request runs until its wall time stops it, so a shorter
  window could read the heap while that request still runs.
- **The `cold_memory` tests are named in stage 2 and written by the stage that builds their hook.**
  Each one reads a mechanism that does not exist yet: the short and long idle, a way to move a
  running server's idle clock, a pool's idle time. A body written now would guess that stage's
  design. So each is ignored and fails with the check it owes, and stages 4, 5 and 6 write its body
  with the mechanism. Fallback: none needed; an ignored test costs no CI time.
- **The refused access is a cross-origin write.** A `POST` whose `Origin` names another site is
  refused with `403` with nothing configured (`rule:security/csrf-is-on-by-default`), so the suite's
  one program needs no route table. The session case sends its first cookie back on every run, as
  a browser does, so it measures one visitor's requests and not a new store row per run.
- **A running process's idle clock is moved over the wire that process already speaks, and stage 4
  builds it.** A server takes an `idle 1 <seconds>` line on its reload endpoint, which calls
  `budget::skip_idle_time` and wakes the waits on the idle deadline. A language server takes an
  `nvs/idle` notification with `{"seconds":N}`, which does the same on its main loop. Both reach only
  the serving account or the editor that started the process, so neither needs a test-only switch.
  Stage 3 builds neither: nothing waits on `budget::idle_clock` yet, so a skip would wake nothing, and
  the wait it wakes is stage 4's design. So `--rest` in both probes reads each process's own rest (the
  language server's rest line, the server's live heap steady for 700 ms), and stage 4 adds the skip to
  the probes' rest step (`restSample` in `lsp-start.ts`, `sample` in `serve-mem.ts`). Fallback: a
  test-only environment variable that shortens both idle times.
- **The language server's "full results" are the change graph's parses and checked outputs.** The
  short idle keeps them only for the files an open document's last analysis read
  (`Documents::graphs`) and the open buffers themselves, through the graph's own `settled`, which
  every settle already uses for files that left the tree. The kept analyses and semantic tokens are
  per open document and already freed on close. The index's compact entries stay until the long
  idle. Cost: the next analysis of a freed file parses and checks it again.
- **Only a request or a notification restarts the language server's idle; a response does not.** A
  response is the client's answer to the server's own request, such as a lens refresh, so it is no
  work and does not move the short idle back by 30 s.
- **A server core's quiet clock restarts at each turn of a request or job task, and `idle 1` wakes
  every core by ringing its inbox bell.** The reactor already bounds its wait by the idle trim
  (`Scheduler::idle_wait`, `crates/nvs-host/src/stack.rs:421`); the short idle is a second bound on
  that same wait, read on the idle clock. A core whose quiet clock passed it calls
  `release_pooled_blocks` once, and not again until a turn of work. The turn is counted with one
  add on a field of the `Scheduler`, so the request path gains no clock read. The bell
  (`crates/nvs-host/src/worker.rs:250`) makes the receptionist drain an empty queue, which is not a
  request or job turn, so it wakes the core without restarting its quiet clock. Fallback: count
  every turn, and have `idle 1` set a process-wide generation each core's `idle_wait` reads.
- **A turn of work is a turn of a task whose root is `TaskRoot::Request`.** That covers a request, a
  connection, a scheduled fire and a placed child. A `TaskRoot::Worker` task is no work: the
  receptionist and a queue worker polling its table, which would otherwise keep a core from ever
  resting. Cost: one `bool` per task and one add per turn of work.
- **`idle 1 <seconds>` answers once every serving core read the moved clock.** Each registered core
  publishes, each time it is about to wait, the idle time skipped before it read the clock and
  whether it rested, in one atomic word. `worker::skip_idle` waits on a condition variable that a
  core notifies only while a skip waits, bounded by the endpoint's 5 s peer deadline, and replies
  `{"cores":N,"answered":A,"resting":R}`. A core that ended a turn of work as the clock moved starts
  its quiet clock at the moved time, so the tests and `serve-mem` send the line a second time when
  a core did not rest. Fallback: none needed; the reply says how many answered.
- **The watch thread's short idle releases its own blocks and keeps the change graph.** The graph
  is what the next reload reads, and parsing every file again would cost a reload's latency, which
  outranks memory. The graph goes at the long idle (stage 5). The thread's quiet clock moves with
  the compiler's `compiles` count, read after each pass it already makes, so it adds no wake.
- **The trend is read on the private bytes, and the live heap's trend is printed beside it.**
  `--max-trend` bounds the private bytes of the last rest against the first rest's, after burst 1, so
  the first burst's fill is not a trend. The live heap's trend is a note: the zero-growth suite is its
  exact check.
- **The language server's long idle drops each open document's kept analysis too.** A kept
  analysis holds its own copy of the interner, which grows with history, so keeping it would make
  the resting heap depend on what ran. The buffers, the files each one's program read, the lenders
  and the hashes last sent stay: they are a function of the tree and the open buffers. Cost: the
  next request about an open document checks that one document again. The short idle's
  "Declined: dropping the open documents' results" stays true for the short idle.
- **The language server reads its records through a store `nvs lsp` hands it.** The record format,
  its key, `seed` and `prepare` moved to `nvs_lsp::records`, their one home, and `nvs check` and
  `nvs serve` call them there. `nvs_lsp::Store` is a byte store (`load`, `store`), which `Cache`
  implements under its environment, so a test passes a store of its own to `serve_with`. The
  server notes each file its own thread checked (one path and 64 bytes per file between two
  idles), writes their records when the short or the long idle frees the outputs, and seeds each
  file an analysis owns with no output. Writing at the idle keeps the encode and the disk write off
  the keystroke. Records of outputs that name another file are not written, and those files are
  checked again. Workers have no store. Fallback: the compact results stay.
- **The index's entries are not reloaded from the index file at the long idle.** Tried: the
  readings became noisy by up to 6 KB, because the loader treats files written just before as
  changed and analyses them again. The history-dependent bytes are to be fixed at their owner.
- **The bytes the baseline test found were the index's `changed` map, and the long idle compacts
  the index.** `SymbolIndex::changed` kept one path per refreshed file whenever a pool existed,
  and only a worker run's end cleared it, so each open of a new file left 73 bytes. It now records
  only while a job is in flight (`Pool::has_jobs`), and is freed, not cleared. `Pool::stop` puts a
  new pool in place, so its tables and result channel keep no capacity. `SymbolIndex::compact`, at
  the long idle, rebuilds every map and set from its contents and shares one `Arc<Path>` per file,
  so the index's layout depends on its contents alone. Cost: one pass over the index per long idle.
  The baseline test's disk change writes the file back, so both readings are of the same tree.
- **The server's long idle (stage 5's server lane):**
  - `nvs_host::quiet::LONG_IDLE` (600 s). The watch thread's `CompileQuiet::pass` frees the kept
    graph and every path's kept code (`drop_analysis`, shared with `reconfigure`) once no compile
    ran for it, then calls `return_freed_memory`.
  - Use is a `used: AtomicBool` on `Compiled`, set by `program_over` only when clear, and read and
    cleared by the watch thread each pass. No clock read or lock on the request path. Cost: one
    byte per unit and one relaxed load per request.
  - Development unloads a path unused for the long idle. Production and `nvs run` unload after
    one hour (`UNLOAD_IN_PRODUCTION`), the fallback of the unload decision: a compile from the
    store always costs more than a warm hit, and request latency outranks memory.
  - An unload moves the pointer first, only if it is unchanged, then frees the path's units (not
    a compile in flight), traces, kept code and read set, and rings the swap bell. A request that
    runs keeps its own `Arc`. A race costs at most one extra compile.
  - `idle 1 <seconds>` also wakes the watch thread (`Compiler::wake_watch`), and a skip counts as
    after the work its pass finds. Log records `program unloaded` and `program loaded` say what
    went and what the next compile read from the store.
- **Every pool already had an idle time, so stage 6 closes on it with no request.** The shared
  pool (database, LDAP, mail, file transfer) retires at `lifetime` after a release, and the HTTP
  client at `pool_idle_timeout`. Both closed only on the core's next take or release. Before a
  core waits with nothing ready, `Scheduler::idle_wait` calls `nvs_runtime::pool::close_idle` on
  the idle clock: it closes each expired connection and bounds the wait by the next deadline. The
  HTTP store registers itself (`register_idle_store`, two slots), since `nvs-host` cannot reach
  `nvs-stdlib`. The configured times stay while a core works: closing every connection at the
  short idle would cost the next request a handshake. Mail's pool `lifetime` is capped at its
  30 s reuse limit. Redis has no pool. Cost: one scan of a handful of entries per wait, and one
  wake per deadline. Fallback: close every pooled connection at the short idle.
- **A core closes every pooled connection at its long idle** (session 15). A database connection
  kept its 30 minutes through every 10-minute long idle, so the first job's connection was in
  every later rest, and the baseline depended on which cores pooled one (part of `rest-serve`'s
  1312-byte step). `Scheduler::idle_wait` passes `all` to `close_idle` once the core's quiet
  clock passed `LONG_IDLE`, and each empty pool list frees its room. Cost: one handshake per pool
  after ten minutes with no work. Fallback: none needed; the configured times still bound a
  working core.
- **A cache that grows with configured names is emptied whole at the long idle, through one
  registry.** `nvs_runtime::long_idle` keeps one function slot per cache kind (8, a constant). Each
  cache registers through a `Once` of its own when it first stores an entry, since the caches live
  in crates the runtime cannot reach, as the HTTP pool's idle store does. `nvs serve`'s compile
  check and `nvs lsp` call `long_idle::free_caches` at their long idle. Emptying the whole map,
  and not only the names the configuration dropped, keeps the resting heap independent of
  history and needs no view of the configuration from the idle thread. A user that holds an entry
  keeps its own `Arc`. Cost: one CA parse, one key parse or one token fetch per name after a
  quiet spell; a quiet process also holds no bearer token. Fallback: prune each map to the names
  the configuration in force gives, at each reload.
- **`RESOURCES` is bounded by `RESOURCES_MAX` (1024 names), and is not freed.** An instance points
  at its class table with no count, and `clone` makes an instance without passing
  `ext_record::resource`, so a count kept there undercounts and a freed table is a use-after-free.
  Counting at every object's allocation costs the allocation path a branch. Security and latency
  outrank memory. Past the bound, a guest that returns a resource of a new class fails that call.
  The decision's home is `RESOURCES_MAX`'s doc comment. Fallback: a count on every allocation of a
  class that holds a host handle, and a free at the long idle of each table with none.
- **An erased or keyed property read returns an owned reference, whether a slot or a `get` hook
  answered it.** The slot route borrowed and the hook route was fresh, so every hooked read through
  `mixed`, a shape or a key leaked one reference. The lowering then stages each such read as
  fresh. Cost: one retain and one release per erased read, beside the helper call it already is.
  Fallback: the helpers retain only the slot route's value when the lowering asks for an owned one.
- **The server zero-growth suite serves on one core** (`[server] workers = 1`, d33). A core makes
  about 9.8 KB of its own state at its first request: its read scratch, stacks, timers, mount slots
  and watchdog entries. On many cores a run lands on a core no run used before, and that reads as
  growth. That state is bounded by the core count, so the warm-up run makes it on the one core.
  The per-operation growth the suite exists to find shows the same on one core. Fallback: every
  core makes its first-request state at its start, and the suite goes back to the default count.
- **A table a request can grow is reserved at the core's start** (d33). The reactor's
  registrations map is the first, with `REGISTRATION_CAPACITY` (64, about 3.2 KB per core), as
  `PENDING_CAPACITY` is for the wake list. A table that starts empty and grows at a new peak makes
  the request that crosses the peak pay for the growth, and keeps the larger table.
- **`--max-trend` reads the median late rest against the median early one** (d37, changed in
  session 14). `restTrend` in `tools/nv/lib/memory.ts` compares the median private bytes of the
  last three rests with the median of the first three, after burst 1. At one live heap the rests
  swung by up to 64 MB: 67.8 to 132.4 MB on Linux, 90.0 to 161.4 MB on Windows. That is pages
  the allocator keeps or returns, and a leak lifts every rest. The last rest against the first
  read the swing: `rest-serve-linux` read +48.5 MB at a burst-10 spike, with nothing live behind
  it. The lowest against the lowest (d37's first form) read one low rest, 97.1 MB, as the
  baseline. A median of three drops one outlier at either end. The live heap's trend is printed
  in bytes beside it. Fallback: a least-squares slope over the ten rests.
- **A serving core makes its first-request state at its start** (d37, d33's fallback taken for
  the probes). On the 16-copy tree, a core that served its first request after the first long
  idle raised the resting live heap by 9266 bytes on Linux and about 10133 on Windows, and its
  mimalloc heap's pages raised the private bytes. A long-running server meets this too. Its
  baseline then depends on which cores happened to serve. The read scratch (8 KiB) is made in
  `serve_on_worker` (`1e5f262c43`). The rest is made there too (`28545d66c2`): every table a
  core keeps between tasks has room for `TASK_CAPACITY` (64) tasks
  (`Scheduler::reserve_for_serving`, the timers, the watchdog's lists, the drains' wake lists),
  the accept loops' child lists are made, a copied header value makes its shared count when it
  is copied, and a thread's capture list starts empty with no allocation. Cost: about 55 KB per
  serving core with the scratch, also on one that never serves. The zero-growth suite stays on
  one core, because a kind such as a pooled database connection makes state of its own on each
  core at its first run there; `a_cores_first_request_grows_nothing` covers a core's own state
  on two cores.

**Declined.**

- A setting for each idle time: no user needs another number, and an idle process costs nothing either
  way.
- A bound of a few kilobytes per operation: any bound lets a leak pass, and the live heap can be exact.
- The system's memory figure as the exact check: it moves by pages and by the allocator's choices, so it
  can show a trend and never a byte.
- Freeing only on memory pressure: the system's signal differs per platform, and a quiet process should
  be small anyway.
- Dropping the open documents' results: the developer is looking at them.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`,
and the session ends `BLOCKED <the stage> not landed in two sessions`. A test that finds growth is a leak:
the session finds its owner with the per-thread balances and the counting layer's allocation sites, and
fixes it. It never raises a bound or drops an operation kind.

**Lanes.** Stage 6 touches only the pool crates and stage 7's suppressions file and CI job touch nothing
else, so both can run as side goals at any time. Stages 4 and 5 need `one-change-graph`, and stage 5 needs
`warm-start`'s store. Stage 8 runs last.

**Website.** `changed` entries: `nvs lsp` gives memory back when you stop working; `nvs serve` gives
memory back after a heavy request and unloads programs nobody uses; no request, reload or edit leaves
memory behind.

## Stages

### 1. the rules say memory comes back to its baseline, and what a cold process keeps

- [x] `docs/rules/programs.md:1`: a new rule, `programs/memory-comes-back-to-its-baseline`, with the
  live heap and the system's figure, the baseline, the zero-growth suite and its operation kinds, the two
  idle times and what each frees, the cache list, and § *Declined*. `bun nv rules --check` passes.

### 2. the process's live heap is counted, and the zero-growth suite exists and fails on today's code

- [x] `crates/nvs-runtime/src/budget.rs:1229`: `process_live_bytes`, the registry of thread counters,
  and the test-only idle clock hook.
  - [x] `crates/nvs-runtime/src/budget/registry.rs`: the list of thread counters and `DEPARTED`
  - [x] `budget::idle_clock` and `budget::skip_idle_time`
  - [x] `crates/nvs-runtime/tests/process_heap.rs`: the sum is exact across an ended thread
  - [x] the reload endpoint's `heap 1` line reads a running server's live heap
- [x] `crates/nvs-cli/tests/zero_growth.rs:1` and `crates/nvs-lsp/tests/lsp_zero_growth.rs:1`: every test the
  two `zero-growth` checks name, on generated apps under neutral names. They run now, and each one that
  fails is named in the commit body with the bytes it grew.
  - [x] `lsp_zero_growth.rs`: every request kind, every edit kind, an open and a close, a disk change
  - [x] `zero_growth.rs`: the request, failing, limited, reload, `nvs reload` and scheduled-job cases
  - [x] `zero_growth.rs`: the request kinds still missing, a session, an HTTP client call and a refused
    access
  - [x] `zero_growth.rs`: `a_watched_test_run_grows_nothing`, with the heap line of `nvs test --watch`
- [x] `crates/nvs-cli/tests/cold_memory.rs:1`: every test of the `warm-idle`, `cold-idle` and `pools`
  checks, each with `#[ignore = "fails until cold-memory-returns stage <n>"]`, each run once by name.

### 3. the probes measure resting memory and its trend over ten bursts

- [x] `tools/nv/cmd/lsp-start.ts:89` and `tools/nv/cmd/serve-mem.ts:446`: `--rest`, `--bursts` with the
  long idle after each, and `--max-trend`. Each sample also prints `process_live_bytes`, which the server
  logs at each idle.
  - [x] `lsp-start`: `--bursts`, `--rest` and `--max-trend`, with the rest line's live heap
  - [x] `serve-mem`: `--rest` and `--max-trend`, with the endpoint's `heap 1` reading
  - [x] the wire that moves a running process's idle clock is decided, and stage 4 builds it
- [x] Run `rest-lsp` and `rest-serve` once on today's code, and put the trends in the commit body.

### 4. after 30 s with no work, every process frees its warm state and gives pages back

- [x] `crates/nvs-cli/src/reload_endpoint.rs:242` and `crates/nvs-lsp/src/server.rs:478`: the wire
  that moves a running process's idle clock (standing decision): the endpoint's `idle 1 <seconds>`
  line and the `nvs/idle` notification, each waking the waits on the idle deadline. Then
  `tools/nv/cmd/lsp-start.ts:649` (`restSample`) and `tools/nv/cmd/serve-mem.ts:860` send it
  before each rest sample.
  - [x] the `nvs/idle` notification (`nvs_lsp::IDLE`), which is no work
  - [x] `lsp-start --rest` sends it and samples at the short idle's line
  - [x] the endpoint's `idle 1 <seconds>` line, which wakes every registered core
  - [x] `serve-mem --rest` sends it before each sample
- [x] `crates/nvs-lsp/src/server.rs:310`: the short idle deadline on the main loop's wait, and what it
  frees. `crates/nvs-lsp/src/workers.rs:562`: `stop` at the short idle.
  - [x] `Rest` and `SHORT_IDLE` on the at-rest wait, measured on the idle clock
  - [x] `Documents::idle` frees every parse and output no open document's program reads
  - [x] `SymbolIndex::rest_workers` stops the pool's threads and keeps the pool
  - [x] the `short idle: warm state freed` line for a client that counts work
- [x] `crates/nvs-server/src/serve.rs:1`: a worker whose queue stays empty for the short idle returns its
  cached blocks.
  - [x] `crates/nvs-host/src/quiet.rs`: each scheduler's quiet clock, a second bound on the
    reactor's wait beside the idle trim
  - [x] each registered core publishes what its last wait read, and `worker::skip_idle` waits for it
- [x] `crates/nvs-cli/src/script.rs:2177`: the watch thread's short idle frees the compile's warm state.
- [x] The `warm-idle` tests lose their `#[ignore]` and pass, run once by name.
  - [x] the two language server tests, on an in-memory connection
  - [x] `an_idle_server_worker_returns_its_cached_blocks` and
    `a_heavy_request_leaves_no_cached_blocks_once_its_worker_is_idle`

### 5. after 10 minutes, the whole analysis state and kept code go, and a cold program is unloaded

- [x] `crates/nvs-lsp/src/graph.rs:1` and `crates/nvs-lsp/src/session.rs:118`: the long idle drops the
  compact results, the type table and the interner, and a request reads back the records it needs.
  - [x] `Documents::long_idle` frees the graph, the interner, the trees and the kept analyses
  - [x] `nvs_lsp::records` and the `Store` that `nvs lsp` passes, seeded and written by the server
- [x] `crates/nvs-cli/src/cache/per_file.rs:87`: kept code is dropped at the long idle.
- [x] `crates/nvs-cli/src/script.rs:298`: a path entry unused for the long idle is unloaded once no
  request holds its unit.
- [x] The `cold-idle` tests lose their `#[ignore]` and pass, run once by name.
  - [x] `the_change_after_a_long_idle_does_the_work_a_warm_one_does`
  - [x] `a_program_unused_for_the_long_idle_is_unloaded` and
    `an_unloaded_program_answers_its_next_request_from_the_store`
  - [x] `after_the_long_idle_the_live_heap_is_the_baseline_to_the_byte`

### 6. every connection pool closes an idle connection

**Split:** a `reader` subagent lists every connection pool in `crates/` with its idle time, as
`file.rs:NN` and one line each.

- [x] `crates/nvs-db/src/conn.rs:1`, and each pool the list names: an idle time on each.
  - [x] The list: the shared pool (`crates/nvs-runtime/src/pool.rs`), the HTTP client's
    (`crates/nvs-stdlib/src/http/pool.rs`); mail rides the shared one; Redis keeps none.
  - [x] A quiet core closes each expired connection (`nvs_runtime::pool::close_idle`).
  - [x] Mail's pool idle time is at most 30 s.
- [x] The `pools` test loses its `#[ignore]` and passes, run once by name.

### 7. every process-lifetime cache is bounded or freed, and LeakSanitizer runs in CI

**Split:** the list is taken: `rule:programs/memory-comes-back-to-its-baseline` § *The caches* names
each one with its bound. Its first five, the ones that grow with configured names and live for the
process, are this stage's work.

- [x] Each cache the list names is bounded by a constant or freed at the long idle, and the rule's table
  names it with its bound.
  - [x] `nvs_runtime::long_idle`: a registry of free functions, one slot per cache kind, run at the
    long idle of `nvs serve` (`Compiler::rest`) and `nvs lsp` (`server.rs`'s long idle).
  - [x] `BUNDLES`, `KEYS`, `CACHE` and `WATCHES` register and are emptied there.
  - [x] `RESOURCES` (`crates/nvs-stdlib/src/ext_record.rs:98`) is bounded or freed.
  - [x] The rule's table names `RESOURCES` with its bound.
- [x] `.github/workflows/ci.yml:1833` and `ci.yml:1851`: `detect_leaks=1` with
  `suppressions=tools/asan/lsan.supp`. `tools/asan/lsan.supp:1`: one named entry per allocation that lives
  for the process on purpose.
- [x] `tools/nv/cmd/lints.ts:1`: a suppression with no reason line fails. `tools/nv/cmd/deep.ts:1` runs
  the leak job locally.
  - [x] `lintSuppressions` fails an entry with no reason or no `Bound:`, and a missing file.
  - [x] `tools/asan/lsan.supp` exists, with its format and no entries.
  - [x] A sanitized child keeps `LSAN_OPTIONS` (`capability.rs`'s `exec`).
  - [x] Every report of the discovery run is fixed at its owner or has an entry.
    - [x] A dropped fault frees its slot values (`nvs_runtime::Slots`).
    - [x] A thread's empty-array singleton is freed when the thread ends.
    - [x] Every test releases what it makes, and a test helper's class table is made once per
      thread (seven writing subagents, disjoint files).
    - [x] The discovery run again: 5 test binaries report, down from 35, and no memory error.
    - [x] A keyed read whose key is built is released by its consumer (`0364303f88`).
    - [x] `RESOURCES` and the corrupting dismantling test have entries in `lsan.supp`.
    - [x] A keyed or erased read that runs a `get` hook does not leak the hook's result.
    - [x] The checked build's `TypeCheckFailed` stop releases the value it read.
    - [x] The discovery run once more names no report.
  - [x] `deep.ts`'s two `asan` steps and `ci.yml`'s two set `detect_leaks=1` and the
    suppressions, and the comment above the `asan` job says leaks are on.

### 8. every operation grows nothing, and ten bursts leave no trend, on Windows and on Linux

- [x] Every `zero-growth` test passes, run once by name. Each runs its operation kind ten times and
  compares the live heap after the second run with after the tenth. The two suites together take at
  most 60 s in a debug build. Each growth they found was fixed at its owner.
  - [x] Both suites run once, and each growth is listed with its bytes (server suite, d33).
  - [x] The server suite's 9792-byte steps (a core's first request) and the scheduled job's lost
    reload are fixed (`e33ba61104`, `f043b1d4d7`).
  - [x] The server suite's last 32 bytes, one run in two, on one kind at a time (`dbecff9640`).
  - [x] The language server suite runs once, and each growth it finds is fixed (`4ce781fff3`).
  - [x] Both suites pass twice in a row.
- [x] Run `rest-lsp`, `rest-serve` and `rest-serve-linux`. Put the baselines and the trends in the rule
  and the commit body. Ended by d38: `rest-lsp` and the rest went to ### Backlog.
  - [x] A burst after the long idle answers: the first request's compile is not charged to the
    request (`63b6ee9aa6`), and the copies tree's jobs compile (`9ced6f6b36`).
  - [x] The resting private bytes of `serve-mem --copies 16` show no trend over four bursts on
    Windows (d36: -16.7 MB from burst 1 to 4, live 3.2 MB at each rest).
  - [x] The same on Linux, with the `resident: mimalloc` line back at each rest (d37: rests
    65.3, 73.8, 83.7, 68.2 MB, live 3.0 MB at each).
  - [x] `rest-lsp` prints its rest line on a small run.
  - [x] `--max-trend` reads the median late rest against the median early one (`ebb9986031`,
    then medians in session 14).
  - [x] `rest-serve-linux` passes (d37, trend -6.43 MB).
  - [x] A serving core makes its read scratch at its start (`1e5f262c43`).
  - [x] A serving core makes the rest of its first-request state at its start, and its tables
    have room for 64 tasks (`28545d66c2`, `a_cores_first_request_grows_nothing`).
  - [x] A core's rest ends its idle blocking pool and the pool's threads (`9b75a508ce`).
  - [x] The watch thread sets a newly loaded program's file watches, not the core whose
    request compiled it (`2569724979`, `a_first_request_after_an_unload_grows_nothing_on_any_core`).
  - [x] `serve-mem --blocks <sizes>` dumps every live block at each rest and prints what each
    rest added, with backtraces for the sizes named (`dc1eb17608`).
  - [x] The 544-byte step (notify's watch table) and the 2840-byte part of the ~2.8 KB step
    (the paths table) are freed at the long idle (`6ca71ccd1a`).
  - [x] `rest-serve`'s live heap steps by no byte from burst 2 on (a `--blocks 0` run on
    `5c40771620`: 0 live bytes from burst 1 to 10, the same blocks at every rest).
  - [x] The long idle keeps no path, table room or watch of the programs it unloaded
    (`f897035a2e`, `a_long_idle_after_many_programs_leaves_the_rest_of_a_few`).
  - [x] The 1312-byte step (the first job's pooled connection and four first-use statics) is
    gone (`68fffa2647`, `the_first_connection_and_job_leave_nothing_at_the_long_idle`).
  - [x] A rest is read after the long idle's last collect, and `rest-serve` passes
    (`eae717119d`: trend -8.18 MB, 0 live bytes from burst 1 to 10).
  - [x] Walks of two file sets in turn leave every rest at the first, to the byte
    (`f10a9c9b74`, `walks_of_other_files_leave_the_rest_where_it_was`).
  - [x] Walks of `src/Helper.nvs` and then `src/Base.nvs` leave every rest at the first
    (`ec6249f5df`, `walks_of_one_library_file_and_then_another_leave_the_rest_where_it_was`).
  - [x] The recorded results of `rest-serve` and `rest-serve-linux` are in the rule. `rest-lsp`
    is in ### Backlog (d38).

### 9. the feature proofs and the website

- [x] `docs/examples/tools/editor/nvs-lsp/about.md:1` and `docs/examples/tools/server/nvs-reload/about.md:1`:
  a quiet process gives memory back, and nothing grows with use.
  - [x] one sentence in each `about.md`, `nvs-serve`'s included, and the detail in a new `details.md`
  - [x] the help of `nvs lsp` and `nvs serve` says it too, and every page and help key is stamped
  - [x] the newcomer review of the six texts and `changes.json`, every finding fixed and stamped
- [x] `website/src/data/changes.json:1`: the three entries of § *Standing decisions*.
- [x] `bun nv proofs --owed --goal cold-memory-returns` names nothing.
  - [x] the 22 stale benches of `Core\Router`, `Core\Router\Match`, `Core\Task` and `Core\Mail` re-measured
  - [x] `bun nv proofs --gate --goal cold-memory-returns` is green

### 10. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [x] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Every stage is done. The nightly reds of run 47261883542 are on the pushed head `9967a08c26`,
and each has its fix waiting for the next full gate's push: `supply chain` (yanked
`pin-project-lite`, `c5293170b9`), the `nvs-lsp` `walk` and `incremental` cases (`b366c0bc31`,
`ac287f70b1`), and macOS's `incremental_reload` counts (`eec832b5d9`, the reload-count cases
run a production server with no watcher).

Session 26 fixed the two reds of the DONE sweep on `b1204c74c1`:

- `rest-lsp` (`909deff2c5`). The sweep's run started warm, from an index file. Its resting
  live heap stepped by 719 KB at burst 2 and then stayed flat, and the private bytes trended
  15.4 MB. Owner: an index record an analysis built keeps the room its pushes and `format!`
  calls grew (`index::record`, `occurrences`, `member_symbol`), and a record the index file
  decodes keeps none. So every file the walk opened since the start rested about 7 KB higher.
  The cold runs before were green because every record there was analysed. The long idle's
  `SymbolIndex::compact` now shrinks each record, row list and key path to its length
  (`Indexed::shrink_to_fit`). A warm `lsp-start --copies 3 --walk 20 --rest --bursts 3
  --blocks 0` stepped 154 KB and 191 KB before the fix, and 2878 bytes once, at burst 2, after
  it. RESULT_LSP
- `rest-serve-linux` is a swing, not a leak. Three runs of the same server code read trends of
  0.26 MB (session 25), 4.09 MB (the sweep) and -0.17 MB (session 26, green), with 0 live
  bytes of trend in each. The rests of the red run stepped from 68 to 72 MB at burst 4 and
  stayed there. mimalloc held 62 to 66 MB resident at rest for a live heap of 3.7 MB, so the
  rests move with where the few long-lived blocks pin pages. The operator's `efaa43baab` and
  the user's call 6 now bound the live heap's trend at 0 and the private bytes at 10 MB.

`rest-serve-linux`'s last fix (session 25, `8192c660ba`): the owner of its drift was `notify`'s
thread: it allocates for each event and each new watch, and never collects its mimalloc heap,
so that heap kept its waiting purges. Every long idle now renews the watcher
(`Events::renew`, `crates/nvs-cli/src/watcher.rs`). The old thread ends, and the forced
collects after it purge its abandoned heap. The run read a trend of 0.26 MB (from 2.44 MB),
rests flat from 70.6 to 72.4 MB, and 0 live bytes of trend. Cost: one thread start and one
watch per directory, once per long idle.

The diagnostics before it ruled out arena purges (`MIMALLOC_ARENA_PURGE_MULT=0`, trend
1.25 MB) and the watchdog, slice, configuration check and reload accept threads (trend
2.44 MB). In mimalloc v2 a forced collect purges only the segments of the collecting heap and
abandoned ones, so a thread that never collects keeps its waiting purges.

### Next

1. The goal is reached once the driver's acceptance sweep is green. The rest checks now fail on
   the live heap's trend and bound the private bytes at 10 MB (the user's call 6, `efaa43baab`),
   so a private-bytes swing with 0 live bytes of trend is not chased. The next full gate (after
   one more goal) pushes the nightly fixes.

Could go red at the next full gate: a watcher test that expects a long idle to keep a watcher
that is at its peak, or counts `notify`'s thread starts across one (`8192c660ba`), a test that expects a reload to wait for the watch thread's
timed pass before the mounts move (`4103386ae2`), a test that reads a core's live heap
around its first request (the scratch and the task tables' room are now made at the core's
start), a test that reads a fresh reactor's or watchdog registration's live bytes (the timers
and a core's lists now have room for 64), a test that counts a `Drain`'s or a copied header
value's allocations, a `per_file`
or `cache` test that counts a cold compile's emits or the store's files after an edit (a
process with nothing kept now reads the code records, and each list writes one more file), a
test that reads a lowered program part under the old `program_key`, a test that counts
`nvs serve`'s threads (`nvs-join` is new), a `nvs-server`
schedule test that expects a reload before the ticker's first pass to be skipped, a lowering
snapshot or IR test that prints an erased or keyed read's retain (`185233c88d`), a test that counts
a quiet core's wakes, a test that reads a live heap across a `release_pooled_blocks` (112 bytes)
or a `return_freed_memory` (which now empties the thread's cache), a test that reads
`pooled_blocks` on a thread after `run_then_release_pooled_blocks` (now always 0), a test that
reads a `heap 1` reply's exact text, on Windows a test that counts a fresh reactor's sockets
or its first poll's events (`reserve_update_queue`), a watcher test that counts notify's
threads across a long idle (`Events::renew`), and a `nvs-host` test that calls
`publish_quiet` with two arguments or times `collect_everywhere` (it now waits for the cores,
and then for every other collector, up to 5 s each), a `nvs-host` blocking test that expects a
pool to keep its threads after a core rests, and a watcher test that expects a program's watches
to be set before its first request answers (the watch thread now sets them in its next pass),
and a test that counts `program loaded` records after a job's first run or a mount that failed
at the start (each request compile of a path with no pointer now writes one), a `pool` test
that calls `close_idle` or an `IdleStore` with one argument or expects a pooled connection to
survive a 600 s idle skip, a test that times a serving core's start (1 ms more), and a test
that expects a core to keep its pooled stacks across a 600 s idle skip (`2d2d82206d`), and an
`nvs-lsp` test that reads which entry owns a library file, or an entry's reads, after a long idle
(`f10a9c9b74`), and an `nvs-lsp` test that reads the lenders' capacity after a long idle
(`ec6249f5df`), a `nvs-host` test that expects a ticker-like request task's turn to restart the
quiet clock, a `nvs-server` test that counts a core's rests with a schedule, a `script` test
that expects the watch thread's first pass one interval after `watch` starts, and a `mounts`
test that reads the publish's kept folders after a refresh (`a7a1941b33`, `13cb3da2a7`), a
`nvs-host` test that calls `skip_idle` in a process that set `expect_serving_cores` above the
cores it registers (it waits its whole bound), and a test that expects the exporters' watcher
to restart core 0's quiet clock (`b26d42a3b2`), and a test that times a thread's
`return_freed_memory` while other threads collect (the forced collects now run one at a time), and an `nvs-lsp`
test that expects the pins a job shared to stay shared across two indexing runs
(`267b2707f6`), and an `nvs-lsp` test that loads through a kept analysis's map and expects
it to take a kept text, or that expects a worker's text read before a change to be filed
(`831c95218b`), and one that expects a worker's text of a marked file to be filed
(`903422aec5`), and an `nvs-lsp` test that counts a worker's parses when the server parsed
a changed file first (`6fae79551b`), and an `nvs-lsp` or `nvs-hir` test that counts a
lender walk's allocations or reads the lenders' capacity after a change (`a9787bd47b`), and
an `nvs-types` test that reads the bytes of a partial check's cache entry or of a walked
file's output in the program's table (`d75660e5f2`), an `nvs-lsp` test that reads
`Graph::rechecked` or `recomputed` after a settle (`1e46e846c1`), and a test that parses the
`live` figure of a rest, short idle or long idle line and expects the published gauges'
figure (`850561885e`), and an `nvs-lsp` test that reads an index record's capacity, or
the live heap across `SymbolIndex::compact` (`909deff2c5`).

### Backlog

- Pin `909deff2c5` with a test: a record `index::record` built and the same record encoded
  and decoded by `disk_index` hold the same live bytes after `SymbolIndex::compact`. Place
  it beside the `disk_index` round-trip tests in `crates/nvs-lsp`.
- Not a check since the user's call 6: mimalloc keeps 62 to 66 MB resident at a development
  server's rest for a live heap of 3.7 MB on Linux. To make that smaller, find which
  long-lived blocks pin those pages, for example with `MIMALLOC_SHOW_STATS=1` at exit.
- Name the language server's first-rest step (808 bytes on 3 copies, 152 on 16, 2878 on a
  warm start of 3 copies after `909deff2c5`), under
  `rest-lsp`'s bound. Method: `bun nv lsp-start --copies 3 --walk 100 --rest --bursts 3
  --blocks 376,280,552`, then net `blocks-0.txt` against `blocks-1.txt` under
  `.agent-tmp/lsp-start/blocks/` by size and stack. Suspect the first file opened, an index
  entry filed before the first idle, or a key the first walk resolved. Pin it with a two-round
  walk in `crates/nvs-cli/tests/cold_memory.rs` (`walk_rests`). The 23-byte step at rest 10 of
  `rest-lsp` comes after that.
- The `lsp-server` stdio threads (reader, writer, dropper in `lsp-server` 0.10 `stdio.rs`)
  never collect their heaps, as `notify`'s thread did not. If `rest-lsp` drifts on Linux, give
  `nvs lsp` stdio threads of its own that collect.

- The schedule ticker wakes core 0 every second (`SCHEDULE_POLL`), also with no schedule and no
  reload. It is no longer work, but an idle server still wakes once a second, where the design
  says an idle process wakes twice. Weigh a ticker with no entries waiting on the reload event
  alone.

- Next item 1 of session 19 (d38), the file-set history steps of the walk test: the first is fixed
  (`ec6249f5df`). If a step shows again with other sets, trace it as `ec6249f5df`'s commit body
  says: a WSL run under `--features blocks`, with a dump before the server starts so tracing is
  armed.
- A scheduled run stopped by `[limits] wall_time` writes no log record: under a 500 ms wall time
  the job in `a_scheduled_job_grows_nothing` never ran, and the server's log said nothing about
  it. Find where a fire's stop is reported (`crates/nvs-server/src/schedule.rs`, `answer` and
  `start`) and log it, as a request's stop is logged.
- A request stopped by its memory limit before its program ran answers `500` with no body and
  writes only its access record, with no reason. Seen when the first request after the long idle
  crossed the limit in the compile (`63b6ee9aa6`). Log the stop's reason as a running program's
  stop is logged.
- A request that compiles an unloaded program holds its core for the compile: about 1.9 s on the
  16-copy tree, and the watchdog reported the core not turning for 5 s at one burst. In
  session 6 the two scheduled jobs compiled on the same core, and `/c1/burst` took 34.9 s, past
  `serve-mem`'s 30 s limit. Every other
  request on that core waits. Weigh compiling on the watch thread with the request waiting on the
  flight, as `take`'s single flight already allows.
