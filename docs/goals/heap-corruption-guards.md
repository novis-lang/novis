---
looper: 1
title: "a freed pooled block that was written or freed twice stops the process with a message, and every crash writes a report"
summary: "Reached when the small-block pool checks every next pointer it follows and every block it is given, a crash on any platform writes the signal, the address, the thread and the stack to stderr before it ends the process as before, and a server on the release allocator serves the corpus under concurrent load while its cores rest, with no failure."
context: [crates/nvs-runtime/src/alloc.rs, docs/rules/programs/memory-priority.md]
stages:
  - id: 1
    title: "the pool's free list stores each next pointer encoded and checks it on every pop, and a block pushed twice in a row stops the process"
    status: done
    context: [crates/nvs-runtime/src/budget.rs, benches/abi-probe/tests/perf_guards.rs]
  - id: 2
    title: "a crash writes the signal, the address, the thread and the stack to stderr, and ends the process as it did before"
    status: done
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/stop.rs, crates/nvs-host/src/stack.rs]
  - id: 3
    title: "a server on the release allocator serves the corpus under concurrent load while its cores rest, in CI on every cost-guard leg"
    status: open
    context: [crates/nvs-cli/tests/cold_memory.rs, crates/nvs-cli/src/reload_endpoint.rs, crates/nvs-host/src/quiet.rs, .github/workflows/ci.yml]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: free-list
    stage: 1
    name: "a write over a freed pooled block's next pointer is caught at the pop, a block pushed twice in a row is caught at the push, the stored pointer is encoded, and release_cache checks every block it hands back"
    run: [cargo, test, --lib]
    tests: [a_written_next_pointer_in_a_freed_block_is_caught, a_small_block_freed_twice_in_a_row_is_refused, a_next_pointer_is_stored_encoded_with_the_threads_key, a_null_next_pointer_before_the_last_block_is_caught, release_cache_checks_every_block_it_hands_back]
    timeout: 1800
  - id: pooled-cost
    stage: 1
    name: "a pooled allocation round trip stays in the pooled cost class with the checks in place"
    run: [cargo, test, --release, -p, nvs-abi-probe, -p, nvs-cli, --test, perf_guards]
    tests: [an_allocation_round_trip_stays_in_the_pooled_cost_class]
    timeout: 3600
  - id: crash-report
    stage: 2
    name: "a fault and an abort each write the report and end the process with the status they had before, the report names the faulting thread, and a handler installed earlier still runs"
    run: [cargo, test, --test, crash_report]
    tests: [a_fault_writes_its_report_and_ends_as_before, an_abort_writes_its_report_and_ends_as_before, a_report_names_the_thread_that_faulted, a_handler_installed_before_still_runs]
    timeout: 1800
  - id: soak
    stage: 3
    name: "a release-allocator server serves the corpus over several keep-alive connections while its cores rest again and again, and every response matches and no heap error is written"
    run: [cargo, test, --release, -p, nvs-abi-probe, -p, nvs-cli, --test, release_soak, --, --ignored]
    tests: [the_release_allocator_serves_the_corpus_while_cores_rest]
    timeout: 3600
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, heap-corruption-guards]
    timeout: 900
---

# a freed pooled block that was written or freed twice stops the process with a message, and every crash writes a report

## Why

`rule:programs/memory-priority` puts security first. This goal closes a blind spot in the allocator's
corruption checks, and makes every crash leave a report.

**The pool has no check.** In an optimized build the small-block pool
(`crates/nvs-runtime/src/alloc.rs`) sits in front of mimalloc in secure mode. Its free list keeps each
block's next pointer raw in the block's first word (`push`, `alloc.rs:429`), and `Cache::pop`
(`alloc.rs:399`) follows that pointer with no check (`:411`). mimalloc's secure checks see only the
blocks that reach it, never a block that sits in the pool. So nothing detects a write to a freed pooled
block or a double free into the pool. The module doc's sentence that secure mode detects a double free
(`alloc.rs:101` to `:108`) is true of mimalloc's blocks alone.

**No test reaches the pool's free list in a served program.** Every server test runs the debug `nvs`
binary (`CARGO_BIN_EXE_nvs`), whose allocator is the platform heap without the pool (`alloc.rs:63`).
The ASAN, valgrind and Miri builds bypass the pool too. Only the pool's own unit tests and the release
cost guards pool, and none of them serves a corpus.

**A corrupted pointer is followed far from its cause.** A core that rests hands every cached block back
(`release_cache`, `alloc.rs:495`, through `nvs_runtime::budget::release_pooled_blocks`, called at the
short idle in `crates/nvs-host/src/quiet.rs:300`). A bad next pointer is followed there, and the process
ends with a bare `SIGSEGV` and no message. Nothing says what faulted, on which thread, or where.

## Standing decisions

**The next pointer is encoded as mimalloc's secure mode encodes its own.** Each stored pointer is
`next XOR key XOR address-of-the-block` (the block's first word is the slot it is stored in). `key` is
per thread. Decode on pop, then check, before the pointer is followed:

- the decoded pointer is null, or 16-aligned and at or above 64 KiB;
- on a 64-bit target, its top eight bits are zero, which no user-space address on a target Novis
  builds for sets;
- it is null exactly when the class's length is one, which catches a first word cleared to zero.

A session that finds another check of the same cost, sound on every target, adds it and names it in the
module doc. A check that reads the next block's memory is not of the same cost and is not added.

**The key lives in the per-thread cache, and is seeded without allocating.** `Cache` gains one
`Cell<usize>` key, inside `budget`'s `const`-initialized `THREAD` (`crates/nvs-runtime/src/budget.rs:479`),
so the module doc's *The one trap* (`alloc.rs:46`) holds: no lazy init, no `Drop`, no allocation in the
allocator. Zero means not seeded yet. The first `push` on a thread seeds it from the OS random source by
a direct platform call: `getrandom(2)` through `libc` on Linux, `arc4random_buf` on macOS, `ProcessPrng`
through `windows-sys` on Windows. No new crate. If that call fails, the key is the cache's address
mixed with a cycle counter, as mimalloc's own weak fallback does. A key is never zero: its low bit is
set. A block is pushed and popped by the same thread's cache, so one key per thread is enough; a block
freed on another thread enters that thread's cache under that thread's key.

**The cheapest double free is caught at the push.** `push` stops when `block` equals the class's
current head (decoded). That is one compare, and it catches a block freed twice in a row. A block freed
twice with other frees between is caught only where the second free's encoding is later followed and
fails a check. Walking the list on every free is not done: it costs O(list) per free.

**A failed check stops the process as `on_heap_error` does** (`alloc.rs:296`). It writes one line to
stderr and calls `std::process::abort()`. The line is exactly
`heap corruption: a freed block was written after it was freed (pool class N)` for a failed pop check,
and `heap corruption: a block was freed twice (pool class N)` for the push check, `N` the class index.
The line is formatted into a stack buffer and written with one raw `write(2)` to fd 2 on Unix and one
`WriteFile` to the standard error handle on Windows. Neither allocates or takes a lock.

- **Under `cfg(test)` it does not abort.** It adds one to a test-only counter, the pop returns null and
  sets the class empty, and the push ignores the second free and answers that it kept the block.
  Handing it to `Backing` would free a block that is still on the list, a real double free in the
  test binary. The unit tests corrupt a block's first word on a `Cache` of their own, then read the
  counter. One `cfg(test)` hook, beside the module's existing `cfg(test)` items.
- **The head compare runs before the capacity check**, so a full class catches a block freed twice
  in a row too. A seeded key is odd, so a plain 16-aligned pointer written over a freed block always
  decodes misaligned and fails the check, whatever the key.

**What it spends** goes in the module doc's *What it spends* (`alloc.rs:17`): one XOR pair and one
compare per pooled allocation, one XOR pair and one compare per pooled free, one word per thread for the
key, and one OS random call per thread that ever frees a small block. No memory per request.
`benches/abi-probe/tests/perf_guards.rs:2777`
(`an_allocation_round_trip_stays_in_the_pooled_cost_class`) stays green. If it goes red, the session
reads its figures first: a check that makes the pooled round trip cost as much as the platform heap's
is not traded away, security outranks latency, and the guard's bound is the one that is wrong only if
the figures show the round trip is still well under the platform heap's.

**The crash report is installed in `nvs` main, beside `stop_on_heap_errors`** (`crates/nvs-cli/src/main.rs:711`).
Its code is a new module `crates/nvs-runtime/src/crash.rs`, public as `nvs_runtime::crash::install()`.
`nvs-runtime` is already on `UNSAFE_CRATES` and already has `libc` and `windows-sys`.

- **On Unix**, handlers for `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` and `SIGABRT`, with `SA_SIGINFO |
  SA_ONSTACK`. The installing thread gets an alternate signal stack if it has none; Rust's standard
  library already gives the main thread and every thread it spawns one, for its own stack-overflow
  handler. The coroutine stacks of `crates/nvs-host/src/stack.rs` run on those threads, so a fault on
  one runs the handler on its thread's alternate stack.
- **It chains.** `install` saves each signal's previous action. Rust's standard library installs a
  `SIGSEGV` and `SIGBUS` handler that prints `thread '...' has overflowed its stack` for a guard-page
  hit. The handler writes the report, then calls the previous `SA_SIGINFO` handler if there was one.
  If the previous action was the default, it restores the default and re-raises, so the exit status and
  the core dump are what they were. `crates/nvs-cli/src/stop.rs:221` handles other signals and is not
  touched.
- **What the report writes**, with async-signal-safe calls alone: one line naming the signal and the
  fault address, one line with the thread's id and name (`prctl(PR_GET_NAME)` on Linux,
  `pthread_getname_np` on macOS), the `nvs` version, the main module's load address, and up to 64 raw
  return addresses.
- **The stack is raw addresses, not symbols.** Symbolizing in the handler reads files and allocates, so
  it is not async-signal-safe. The release profile keeps line tables (`Cargo.toml:1405`), so
  `addr2line -e nvs <address - base>` gives file and line later. The module doc says that, with the
  command. **The walk is the unwinder `std` already links, not frame pointers**: `_Unwind_Backtrace`
  on Unix, called once at install so the handler's walk finds its caches filled, and
  `RtlCaptureStackBackTrace` on Windows. A release build on x86_64 Linux and on Windows keeps no frame
  pointers, so a frame-pointer walk there prints whatever the frame register held, and forcing frame
  pointers costs every function on the request path a register. The handler's own frames are skipped
  up to the faulting instruction, read from the signal context. It stops at 64 frames. A fault inside
  the handler, or on a second thread while a report is being written, caught by a per-process flag,
  goes straight to the default action.
- **On Windows**, `SetUnhandledExceptionFilter`, not a vectored handler. A vectored handler runs on
  every first-chance exception, also one a handler further up the stack would handle, and ending the
  process there stops a program that was going to go on. The filter writes the same report for
  `EXCEPTION_ACCESS_VIOLATION`, `EXCEPTION_ILLEGAL_INSTRUCTION`, `EXCEPTION_INT_DIVIDE_BY_ZERO` and
  `EXCEPTION_STACK_OVERFLOW`, then calls the filter it replaced, or returns
  `EXCEPTION_CONTINUE_SEARCH`, so the exit code is what it was. Rust's `abort` on Windows is a fast
  fail, which runs no handler, so an abort there writes only the heap line above it.
- **The module's load address is read once, at install**, through `dladdr` on the address of a
  function in the binary on Unix and `GetModuleHandleW(null)` on Windows, and kept in a static.

**The tests run each crash in a child.** `crates/nvs-runtime/tests/crash_report.rs` runs its own test
binary again as a child, with an environment variable that names the crash to cause, and reads the
child's stderr and exit status. No `nvs` subcommand and no hidden flag is added for it. Every test name
exists on every platform. Where a platform cannot show a case (the abort on Windows), the test asserts
what that platform does and its doc says why.

**The soak serves what the corpus already serves.** `crates/nvs-cli/tests/release_soak.rs` starts the
release `nvs` (`CARGO_BIN_EXE_nvs` in a `--release` build is the release binary, so it has the pool and
mimalloc) on every program the corpus runs under `serve`: the examples `crates/nvs-cli/tests/examples.rs`
serves, and the `.nvst` cases the conformance harness runs in its serve mode. A case that needs a
service the test does not start (a database server, mail, the network) is skipped by the rule its own
runner skips it by. It runs:

- four cores, eight keep-alive connections, twenty rounds. Each round sends every request once, and
  the connections share it: in round `r` connection `k` sends the requests at places `k + r` modulo
  eight, so every connection sends every request within eight rounds. (Each connection sending the
  whole corpus every round took about 95 s a round over 3,790 programs; shared, a round takes about
  4 s.)
- between rounds, and once in the middle of each round, `idle 1 30` on the reload endpoint
  (`crates/nvs-cli/src/reload_endpoint.rs:622`, driven as `rest_every_core` does at
  `crates/nvs-cli/tests/cold_memory.rs:600`), so cores with no work rest and release their pools while
  cores with work go on;
- its assertions are counts: every response equals the first round's response for the same request,
  the cores that rest add up to at least one per round, the server's stderr has no `heap corruption`
  line, and the server ends with status zero at stop.

It is `#[ignore]`d, as `crates/nvs-cli/src/serve.rs:5522`'s serve soak is, so the debug `test` legs
never run it.

**The corpus is the `.nvst` cases a server reproduces, all on one server.** Stage 3's `Explore` found
that neither harness runs a program under `serve`: `examples.rs` runs each example with `nvs run`, and
the conformance harness runs each case with `nvs run --request`. So the soak writes each
`tests/conformance` case's `--FILE--` (and its `--FILE <path>--` files) as `c<n>/index.nvs` under one
`[[server.mount]]` with `scan = "*/index.nvs"` and `prefix = "/{1}"`, and sends the case's own query,
body, cookies and headers. A case is left out when a server cannot reproduce it: `--SKIPIF--`, a `--RUN--`
other than `run`, `--ARGS--`, `--ENV--`, `--EXTENSION--`, `--COPY--`, `--CLEAN--`, a `.toml` aux file,
`--CLIENT_IP--` or `--SCHEME--`, and a program naming `Core\RateLimit` or `Core\Cache`, which keep
state for the next request on purpose (a rate-limit case changed its answer from round one). A case
that does not compile stays: the server boots and answers it 500
every round. The examples stay out: each is a CLI program or starts its own server. Before round one
every request is sent twice, and one whose two answers differ (a time, a random value, an id) is
dropped and counted. The compared answer is the status and the body; the headers carry a date and a
trace id. Stderr is not kept whole: the soak keeps its first 16 KiB and every `heap corruption` line,
because every failing program writes a record per request. The server is stopped as
`reload_command.rs` stops one (`SIGTERM`, or Ctrl-Break to its own process group). Chosen over a
hand-picked list because the whole corpus is the widest mix of allocation shapes the tree has, at no
upkeep.

**It runs in the `cost-guards` job** (`.github/workflows/ci.yml:424`) as a step named `Release-allocator
soak`, after `Serve soak` (`ci.yml:526`), on every leg of that job: Linux, Windows and macOS, one rule
on every platform. The step has `timeout-minutes: 15`, and the rounds above are sized so it ends in
under five minutes on the Windows runner. Every release command in this goal uses the pair the job
uses, `--release -p nvs-abi-probe -p nvs-cli`, so the goal's checks and the job share one release
build, and the job's `ABI_TESTS` name check still holds (no abi-probe test is named `release_soak`).

**The rules.** Stage 3 writes the rule `security/the-allocators-pool-checks-its-free-list` (its title says
the allocator's pool checks each freed block before reuse and stops the process on a corrupted one), so
`bun nv brief --where allocator` finds it. Stage 2 writes
the rule `observability/a-crash-writes-a-report-to-stderr`. Each is the pair of
`data/rules/<topic>/<slug>.json` and `docs/rules/<topic>/<slug>.md`, `status: shipped`, `guardedBy` the
tests above, with a `**Memory:**` bullet and a `**Declined:**` list (walking the free list on every
free; symbolizing in the handler; a vectored handler on Windows). `bun nv rules --render` after each.

**This goal takes two items of `review-0-0-7-fixes` stage 3.** That goal's decision *The allocator's doc
says what is true, and one check is added* asks for the doc sentence at `alloc.rs:101` and the head
compare on push, with the test `a_small_block_freed_twice_in_a_row_is_refused`. Stage 1 here writes
both under that test name, so that goal's `collections` check finds the test. The purge-delay sentence
stays that goal's.

**Website.** The goal moves no feature a program calls. `bun nv close` names any entry it owes, and the
session writes what it names.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `alloc.rs` and `budget.rs`. Stage 2 owns the new `crash.rs`, `main.rs` and its
test, which are disjoint from stage 1, so it may run as a side goal. Stage 3 needs stage 1's checks in
place (the `free-list` check green) and runs after it.

## Stages

### 1. the pool's free list stores each next pointer encoded and checks it on every pop, and a block pushed twice in a row stops the process

- [x] `crates/nvs-runtime/src/alloc.rs:324` and `:348`: the key field of `Cache`, zero in `Cache::new`,
  and the seeding on the first push, as § *The key lives in the per-thread cache* says.
  `crates/nvs-runtime/Cargo.toml:117`: the `windows-sys` feature `ProcessPrng` needs, if it is missing.
  `rule:programs/memory-priority`.
- [x] `crates/nvs-runtime/src/alloc.rs:429` and `:399`: encode on push, decode and check on pop, the
  head compare on push, and the stop path beside `on_heap_error` (`:296`) with its `cfg(test)` counter.
- [x] `crates/nvs-runtime/src/alloc.rs:17` and `:101`: *What it spends* gains the cost line, and *The
  backing* says which blocks mimalloc's checks cover and that the pool checks its own.
- [x] `crates/nvs-runtime/src/alloc.rs:695`: the five tests of the `free-list` check, in the module's
  existing test block. Run once by name with `cargo test --lib -- alloc::`.
- [x] `benches/abi-probe/tests/perf_guards.rs:2777`: run the `pooled-cost` check's command once, and
  read its figures as § *What it spends* says.

### 2. a crash writes the signal, the address, the thread and the stack to stderr, and ends the process as it did before

- [x] `crates/nvs-runtime/src/crash.rs:1`: the module of § *The crash report*, with its module doc
  (what it writes, how to symbolize, what it spends: one alternate stack per thread that lacks one and
  a few statics), and `crates/nvs-runtime/src/lib.rs:1` exporting it.
- [x] `crates/nvs-cli/src/main.rs:711`: `nvs_runtime::crash::install()` right after
  `stop_on_heap_errors`.
- [x] `crates/nvs-runtime/tests/crash_report.rs:1`: the four tests of the `crash-report` check. Run once
  with `cargo test --test crash_report`, and once on Linux with
  `bun nv linux-test --test crash_report`.
- [x] `data/rules/observability/a-crash-writes-a-report-to-stderr.json:1` and
  `docs/rules/observability/a-crash-writes-a-report-to-stderr.md:1`, then `bun nv rules --render`.

### 3. a server on the release allocator serves the corpus under concurrent load while its cores rest, in CI on every cost-guard leg

**Split:** an `Explore` subagent lists how `crates/nvs-cli/tests/examples.rs` and the `.nvst` harness
start their programs under `serve`, and which cases each skips and why, as `file:line` and one line
each. The session writes the soak from that list.

- [ ] `crates/nvs-cli/tests/release_soak.rs:1`: the soak of § *The soak serves what the corpus already
  serves*. Run once with the `soak` check's command, and once on Linux with
  `bun nv linux-test --release -p nvs-abi-probe -p nvs-cli --test release_soak -- --ignored`.
- [x] `.github/workflows/ci.yml:526`: the `Release-allocator soak` step after `Serve soak`, with its
  comment and `timeout-minutes: 15`, and the build step at `ci.yml:508` builds `--test release_soak` too.
- [x] `data/rules/security/the-allocators-pool-checks-its-free-list.json:1` and
  `docs/rules/security/the-allocators-pool-checks-its-free-list.md:1`: the rule, its reasons, its cost
  and its Declined list, `guardedBy` the `free-list` tests and the soak. Then `bun nv rules --render`,
  and `bun nv brief --where allocator` prints it.
- [x] `crates/nvs-runtime/src/alloc.rs:1`: the module doc cites the new rule where it says the pool
  checks its list.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. Stage 3 has three of its four items done, and the soak is written:

- `crates/nvs-cli/tests/release_soak.rs` serves 3,791 `tests/conformance` programs from one release
  `nvs serve` (one `[[server.mount]]` scan, `c<n>/index.nvs`) and leaves 642 out, by § *The corpus is
  the `.nvst` cases a server reproduces*. It is green on Windows with the `soak` check's command:
  76,000 responses all equal the first answer, 120 rests, no `heap corruption` line, status zero at
  the stop. It took 442 s, and 300 s of that were the stall below.
- `.github/workflows/ci.yml`: the `Release-allocator soak` step after `Serve soak`, with
  `timeout-minutes: 15`. The build step builds `--test release_soak` too.
- The rule `security/the-allocators-pool-checks-its-free-list` is written and rendered, and `bun nv
  brief --where allocator` prints it. `alloc.rs`'s *The pool checks its own free lists* cites it.

**The soak's client now fails on a stall.** `BOUND` is 30 s (under the 75 s keep-alive wait) and is
the read timeout. A request that a new connection answers after the old one gave nothing is an
error that names the request sent before it on that connection (`Client::send`). `SOAK_ONLY=<a,b>`
narrows the corpus to paths containing a part, and the corpus-size check is skipped then.

**The stall is found, not fixed. It is a server bug on keep-alive after a streamed response, and
it has nothing to do with the allocator, rests or compile failures.** On a keep-alive connection,
the request sent right after a streamed (chunked) response, such as `Workbook::download`, is read
only when the connection's 75 s keep-alive deadline fires; then it is answered at once. Seen on
Windows in debug and release, on one connection with no rests, about once per 10 to 300 requests.
The soak hit it on `reject/a-bare-return-...` because `novis/spreadsheet-from-rows-styles-its-header`
(which calls `download` in a request) is the request before it on the same connection.

Repro (deleted; rebuild it from this): a tree with `nvs.toml` = `[server] workers = 4, root = "."`
and one `[[server.mount]] scan = "*/index.nvs", prefix = "/{1}"`; `c2/index.nvs` = the spreadsheet
case's `--FILE--`; `c1/index.nvs` = `echo "hi";`. Start `target/debug/nvs.exe --data <dir> serve
--listen 127.0.0.1:<port> --probe`, and from a Bun script send `GET /c2` then `GET /c1`, alternately,
on one raw keep-alive socket (read chunked bodies to `0\r\n\r\n`), timing each. A `c1` takes 75 s
within a few hundred requests.

What a trace of `ConnectionIo::poll_read`/`poll_write` (`crates/nvs-server/src/io.rs:478`) and the
drive's poll (`crates/nvs-server/src/serve.rs:2989`) showed on a stalled exchange: the download's
last poll is `read KeepAlive pending`, then `write 3354 Ok` (the last chunk and its end), then
`poll ends pending`. The next poll begins only at the deadline, and its read gets the 37-byte
request at once. So the read's `Pending` armed READABLE under the connection task, and the next
request's bytes woke nothing.

Ruled out, each by a rerun of the repro:
- the readiness bit (`NvsStream::quiet`, `crates/nvs-host/src/net.rs:220`): disabled, still stalls;
- a single-interest registration losing READABLE when a write parks: arming the union of every
  interest still `Pending` (`NvsStream::arm`, `net.rs:1570`), still stalls. Reverted, but the hole
  is real (the `timed` doc at `net.rs:196` names both interests in flight) and is worth a test.
- `joined_when_ended` (`serve.rs:1660`) parking the task: it joins only an ended isolate.

The next suspect: another task polls the same `NvsStream` after the connection task's read, so
`arm`'s "changed hands" branch (`net.rs:1581`) moves the registration to it, and that task then
ends. The download's isolate, or a disconnect watch, is the likely one. Then the readiness wakes
a task that is gone, and only the connection task's timer is left. To check: trace `arm`'s `me`
and the old registration, and the reactor's delivered events (`reactor.rs:761`).

The soak's Linux run has not run yet.

Nightly run 48341303290's six reds are fixed on `main` (`7616981df1`, `6758b29e63`, `7431720c80`,
`805a2260a5`), all after that run's commit; no push run proves it yet.

### Next

`the_release_allocator_serves_the_corpus_while_cores_rest` is expected to go red until the stall is
fixed: the client fails on the request after the spreadsheet download.

1. Find the lost readable wake after a streamed response, with the repro and the trace above, and fix
   it in `crates/nvs-host/src/net.rs` or `crates/nvs-server/src/serve.rs`. Write a test in
   `crates/nvs-server/src/serve.rs`'s tests that sends a streamed response and then a request on one
   keep-alive connection many times, each answered well under the keep-alive wait. A playbook bullet
   goes with it.
2. Run the soak once with the `soak` check's command, and once on Linux with `bun nv linux-test
   --release -p nvs-abi-probe -p nvs-cli --test release_soak -- --ignored`. Tick the first stage 3
   item, and set stage 3 to done.
3. Stage 4.

### Backlog
