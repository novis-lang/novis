---
looper: 1
title: "a request gets the same reply whatever runs beside it on its worker"
summary: "Reached when every thread-local and every changeable static of the shipped crates is in a register that says how long it lives and what resets it, a test serves random mixes of requests on one worker with cancels, limits, throws and reloads, each reply equals the reply of the same request served alone, and no reply contains another request's data."
context: [crates/nvs-cli/tests/zero_growth.rs, docs/rules/security/isolate-shares-nothing.md, docs/rules/concurrency/cross-request-state-is-explicit.md, docs/rules/security/a-security-fix-carries-a-cvss-4-0-vector.md]
stages:
  - id: 1
    title: "a register names every value that outlives a request, and what resets it"
    status: done
    context: [tools/nv/cmd/lints.ts, crates/nvs-runtime/src/ctx/limits.rs]
  - id: 2
    title: "random mixes of interleaved requests each get their reply alone"
    status: done
    context: [crates/nvs-cli/tests/serve_isolation.rs]
  - id: 3
    title: "cancels, limits, throws, reloads and broken requests change no other reply"
    status: open
    context: [docs/rules/config/a-request-keeps-the-unit-it-resolved.md, docs/rules/security/db-pool-reset-is-a-boundary.md]
  - id: 4
    title: "a long search is run, and every failure is fixed"
    status: open
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: register
    stage: 1
    name: "every thread-local and every changeable static is in the register, and every row names one that exists"
    run: [bun, nv, shared-state, --check]
    timeout: 300
  - id: mixes
    stage: 2
    name: "over the fixed seeds, each interleaved request gets the reply it gets alone, and no reply has another request's token"
    run: [cargo, test, --test, requests_apart]
    tests: [interleaved_requests_get_the_reply_they_get_alone, no_reply_has_another_requests_token]
    timeout: 1800
  - id: disturbed
    stage: 3
    name: "over the fixed seeds, a cancelled, limited, thrown, reloaded or broken request changes no reply beside it"
    run: [cargo, test, --test, requests_apart]
    tests: [a_cancelled_request_changes_no_other_reply, a_limited_request_changes_no_other_reply, a_thrown_error_changes_no_other_reply, a_reload_changes_no_running_request, a_broken_request_changes_no_other_reply, a_request_pipelined_behind_a_fatal_one_gets_its_own_reply]
    timeout: 1800
  - id: thread-clean
    stage: 3
    name: "after every way a request can end, and after contexts dropped out of order, the thread has no pointer into a request and no armed ceiling"
    run: [cargo, test, --test, thread_clean]
    tests: [every_end_of_a_request_leaves_the_thread_clean, contexts_dropped_out_of_order_leave_the_thread_clean]
    timeout: 600
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, requests-stay-apart]
    timeout: 900
---

# a request gets the same reply whatever runs beside it on its worker

## Why

[SECURITY.md](../../SECURITY.md) says that one request affecting another is a security bug, whatever the
effect. Many requests share one thread, so every value that stays on the thread or in the process can break
that claim.

There are 161 `thread_local!` blocks in the eight shipped crates: 56 in `nvs-runtime`, 68 in
`nvs-stdlib`, 17 in `nvs-host`, 10 in `nvs-cli`, 5 in `nvs-server`, 3 in `nvs-codegen` and one each in
`nvs-ext` and `nvs-config`. The same crates have about 440 statics. No list says which of them may have a
request's data, and nothing fails when a new one is added.

The tests beside this claim each check one thing:

- `nvs test --shared-worker` runs each case to its end before the next. It has no interleaving, no
  cancel, no limit and no reload. A case with a request is left out (`crates/nvs-test/src/run.rs:405`).
- `a_static_set_by_one_request_is_not_seen_by_the_next` checks one static
  (`crates/nvs-cli/tests/serve_isolation.rs:393`).
- `zero_growth` mixes cancels, limits and reloads, and it compares the heap and never a reply
  (`crates/nvs-cli/tests/zero_growth.rs:554`).

## Standing decisions

**A security hole is fixed in the open.** Any reply changed by another request is one. Novis is Pre-Alpha,
and the user decided that a public fix is no problem, also where a client can reach the hole. So every hole
this goal finds is fixed like a bug, and the private handling in
[user-report.md](../agent/user-report.md) § *A security item* does not apply to it.

- The session that confirms a hole fixes its cause before it takes another item. The fix and its test are
  one commit.
- The fix has a `website/src/data/changes.json` entry with `security: true` and its CVSS 4.0 vector
  (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). The user publishes the advisory from it.
- A hole whose fix does not fit the session is the first item of `### Next`. The goal is not reached while
  one is open.
- No hole waits for the user, and nobody asks a decision about its disclosure.

**Test code owes no row.** The register covers what ships, so an item under `#[cfg(test)]` is left out. The life
`test` is for shipped code that only `nvs test` or a test sets. A `static` whose type no list of the check names
is an error, so a new wrapper of a cell cannot pass unseen.

**Two changed replies are the proof.** A finding is the shortest list of requests that changes a reply, its
cause, and the fix.

**The register is one file with a check.** `data/shared-state.json` has one row per site: the file, the
name, what it has, how long it lives and what resets it. A life is `process`, `core`, `request` or
`test`. `bun nv shared-state --check` reads the sources and fails on a site with no row, on a row with no
site, and on a `request` row with no reset. A static that cannot change needs no row. A comment at each
site was weighed. No check could read it as data.

**A static can change** when its type has an `Atomic*`, `Mutex`, `RwLock`, `OnceLock`, `LazyLock`, `Cell` or
`RefCell`, or a type of this tree that wraps one. The check has the list of those wrapper types.

**The server is the shipped one.** The test starts the built `nvs serve` with one worker, as `Served` does
(`crates/nvs-cli/tests/zero_growth.rs:143`). An in-process server would leave out the reload and the
configuration.

**An event interleaves the requests, never time.** A request waits on a fetch to a peer of the test, and
the test decides which waiting request gets its answer next. So one seed gives one order on every machine
(`rule:testing/a-test-holds-at-any-speed`).

**Each request has a token.** Every request sends a random token in its query, its header, its body and its
session. A reply, a log record or an error page with another request's token fails the test. This finds a
leak that the comparison alone calls noise.

**What a comparison leaves out is a list.** `Date`, the trace id, the session id and the request's own
duration are replaced before the comparison. Each has a line that says why, and nothing else is left out.

**The long search is an ignored test.** `NOVIS_APART_SEEDS` gives the number of seeds. `cargo test` runs
the fixed ones, for at most 60 seconds in all.

**Lanes.** Stage 1 shares no file with stages 2 and 3, which share one test file and run in order.

## Stages

### 1. a register names every value that outlives a request, and what resets it

**Split:** `reader` subagents each take one crate, or a part of `nvs-runtime` and `nvs-stdlib`. Each gives a
row per site with its `path:line`. The session checks every `request` row itself.

- [x] `tools/nv/cmd/shared-state.ts:1`: the check, with its test `tools/nv/test/shared-state.test.ts:1` over
  fixed sources.
- [x] `data/shared-state.json:1`: a row for each site of `nvs-runtime`, `nvs-stdlib`, `nvs-host`, `nvs-server`,
  `nvs-cli`, `nvs-ext`, `nvs-codegen` and `nvs-config`.
- [x] Each row with request data names its reset, and the reset is read. It must run on a normal end, a throw, a
  limit, a cancel and a panic.
- [x] Each value that the thread has while a request runs is saved and put back when a task waits, as
  `Ctx::leave_this_stack` does (`crates/nvs-runtime/src/ctx/limits.rs:375`).
- [x] `tools/nv/cmd/verify.ts:1133`, `tools/nv/cmd/ci.ts:337` and the `lint` job of
  `.github/workflows/ci.yml:1258` run the check.
- [x] `docs/rules/concurrency/cross-request-state-is-explicit.md:1` and `docs/agent/coding.md:1` say that a new
  site owes a row.

### 2. random mixes of interleaved requests each get their reply alone

- [x] `crates/nvs-cli/tests/requests_apart.rs:1`: the server, the peer that releases one waiting request at a time
  (`crates/nvs-cli/tests/zero_growth.rs:517`), and the reader that replaces the values left out.
- [x] The same file: the program, with a route for each shared part. The routes are statics, sessions of two
  users, `Core\Cache`, a database transaction, an HTTP client with a pool, templates, JSON, a regex, an
  upload, a streamed reply, `spawn script`, a task group, work after the reply, log records, dates with a
  zone and locale, and `Core\Config::set`.
- [x] The same file: a seed draws two to eight requests and the order of their releases. Each reply is compared
  with the reply of a new server to that request alone.
- [x] The tests `interleaved_requests_get_the_reply_they_get_alone` and `no_reply_has_another_requests_token`.
  The second one also reads the log file.

### 3. cancels, limits, throws, reloads and broken requests change no other reply

- [x] `crates/nvs-cli/tests/requests_apart.rs:1`: the client closes its connection while its request waits, and while
  its reply is sent.
- [x] The same file: one request reaches its memory limit, its time limit and its recursion limit, with `[limits]`
  as `crates/nvs-cli/tests/zero_growth.rs:69` has it.
- [x] The same file: an error is thrown inside a transaction, a template, a callback of a `Core` member and a
  `finally` block. Novis has no destructors (`rule:classes/no-destructors`).
- [x] The same file: a body, a signature and a class below a base change on disk while requests wait. A running
  request ends on the code it started with.
- [x] The same file: the broken requests of `crates/nvs-cli/tests/malformed/mod.rs:1` run between the others, on
  connections that are used again.
- [ ] The same file: on one keep-alive connection, a request that ends at its memory limit and one that ends in a
  contained panic each have a second request pipelined behind them, with the first body read whole. The second
  gets its own reply, and the first reply is whole. This is
  `a_request_pipelined_behind_a_fatal_one_gets_its_own_reply`.
- [x] One test for each of the five, as the check `disturbed` names them.
- [x] `crates/nvs-host/tests/thread_clean.rs:1`: one worker thread ends a request each way: a normal end, a throw,
  the memory limit, the time limit, a cancel by forced unwind (`crates/nvs-host/src/scheduler.rs:1387`), a cancel
  resumed on a helper frame, and a panic a helper contains (`crates/nvs-runtime/src/abi.rs:1055`). After each, the
  test reads the thread on the same thread. `CURRENT` and `CURRENT_LIVE` are null
  (`crates/nvs-runtime/src/ctx/current.rs:21`), the polled word is null and no ceiling is armed
  (`crates/nvs-runtime/src/budget.rs:522`), and no refusal is left. Then a new request allocates past its own
  ceiling and is refused against that ceiling alone. This is the class of PHP's CVE-2026-109619, a pointer left
  on the worker into a request that is gone.
- [ ] The same file: a parent's `Ctx` and a child isolate's `Ctx` on one thread are dropped in both orders, also
  across a park. Each order leaves the thread as it was before the parent, because each `Ctx` re-arms what it
  displaced (`crates/nvs-runtime/src/ctx/mod.rs:1851`). Each order of a thread-local's reset that the register
  of stage 1 names is added to this test.

### 4. a long search is run, and every failure is fixed

- [ ] `crates/nvs-cli/tests/requests_apart.rs:1`: the ignored test that reads `NOVIS_APART_SEEDS`, run in the
  background with 5,000 seeds on Windows and, with `bun nv linux-test`, on Linux.
- [ ] Each failure is cut down to its shortest list of requests, grouped by cause, and fixed.
- [ ] Each fixed cause gets one search for the same mistake, over the register's rows first.
- [ ] `docs/rules/security/isolate-shares-nothing.md:1` names the test and the register.
- [ ] A fix that changes what a server does has its `website/src/data/changes.json` entry. The goal moves no other
  feature.

### 5. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. Stage 3 has all of its tests, and parts of two of its items are not proven. The two items
are the first of `### Next`. The last session changed no code. It read the code for `### Next` and settled how each item is
written.

What landed:

- The log has the uncaught error of a served request, one record for each (`54bad62bc3`). A `spawn script` child
  and a request that a test makes write none, because the parent gets the error as a value.
- The blocking pool of a worker has twice the core count of the process. On Linux it had two threads, because the
  count came from the pinned worker. Two open SQLite transactions then stopped each request on that worker that
  needed the pool. `a_limited_request_changes_no_other_reply` found it.
- `requests_apart.rs` has six more tests. All eight were green on Windows, 14 seconds together. On Linux all eight
  were green with the pool fix in a trial. After the fix landed, only the limited one ran there again.
- `thread_clean.rs` has its two tests, green on Windows. They read the thread with `budget::thread_state`.

No reply changed and no token leaked in any mix.

The red nightly job `proofs / macos-aarch64` ran on `7d05d59a4c`, which is still `origin/main`. Its one failure is the
attack `Arr/sort/03`. The fix `7925f9ec9c` is not pushed. The next nightly on a pushed tree shows it.

Not run: `thread_clean` on Linux, and both files on macOS and aarch64. Expected red: a test that counts the log
records of a failed request, because there is one more now. The existing shared-store tests of `cache.rs`,
`session.rs`, `ratelimit.rs` and `mail/shared.rs`, and the tests of `log.rs`, `floor.rs`, `spool.rs`, `net.rs`
and `process.rs`, did not run after stage 1's changes. `bun nv site --check stale` names 14 stamps for stage 5.

### Next

- [ ] Stage 3: `crates/nvs-server/src/serve.rs:13569`: the panic half of the pipelined item, as a server test in this
  file after `a_request_that_fails_is_a_response_and_not_a_dropped_connection`. This crate forbids `unsafe`, so it can
  define no `Helper`. Use a `NativeBody` whose `run` panics, called through `nvs_runtime::call_callable` on
  `native_callable::<B>()` (`crates/nvs-runtime/src/callable.rs:1160`). Its containment ends in the same
  `contained_panic` as `run_helper`'s. Make the callable inside `Ctx::enter`, because the program has no safe way to
  release it. Whether the context's end then frees it is not checked. The handler takes the body with `carrying`
  (`:10109`) and records what it read. The client writes a `POST` of about 40,000 bytes and a `GET` in one write. The
  first reply is a `500` with `content-length: 0`, and the rest is the whole second reply. `served_by` (`:10774`) runs it.
- [ ] Stage 3: `crates/nvs-host/tests/thread_clean.rs:35`: the resets that depend on an order. Add a `#[doc(hidden)]`
  `nvs_host::thread_state()` and compare it in `assert_at_rest`. It has the address of `TREE`
  (`crates/nvs-host/src/scheduler.rs:557`), of `SEAT` with its turn (`crates/nvs-host/src/slice.rs:321`) and of `METER`
  with its running tree and its count of publications (`crates/nvs-host/src/watchdog.rs:511`). It also says whether
  `RUNNING` (`crates/nvs-host/src/ladder.rs:91`) and `JOB_STARTED` (`crates/nvs-host/src/blocking.rs:425`) are set.
  - Register the thread first with `Watchdog::slice_with` and `register_requests`, and take the state at rest after it.
  - Each request publishes its tree with a guard, as `Published` does (`crates/nvs-host/src/isolate.rs:1009`).
  - New orders: a scheduler run inside a task of another one, two registrations dropped in reverse, a blocking job
    inside a job that panics, and a `[log] handler` that panics (`crates/nvs-host/tests/limits.rs:927` has the setup).
  - Tests that exist: `REGIONS` has `a_live_region_of_one_request_leaves_another_requests_region_open`
    (`crates/nvs-stdlib/src/cli.rs:3927`) and the two after it. `DEADLINE` has
    `a_backtracking_search_stops_at_an_expired_deadline` (`crates/nvs-stdlib/src/regex.rs:3993`).
  - `STOP` (`crates/nvs-codegen/src/pool.rs:54`) has no test of its reset. Add one in that file, with a nested
    `stopping` and a panic.
- [ ] Stage 3: `crates/nvs-host/src/blocking.rs:1036`: `pin` submits its walk with no reset, so `JOB_STARTED` stays set on
  the pool thread after the walk. Run `serve` inside `inline` (`:517`), at one more clock read for each walk. Both
  callers in `crates/nvs-db/src/sqlite.rs` ask for a question before they use SQLite, so no request reads the old value.
  Test it with `bound_this_core(1)`, a walk, and then a job sent with `submit` that reads `job_cpu()`. Then change the
  row in `data/shared-state.json:450`.
- [ ] Stage 4: `crates/nvs-host/src/worker.rs:179`: `bound` and `start_one` (`:752`) call `cpus()`, which on Linux lists one
  CPU on a pinned thread. Change both to `process_cpus()`, and the test at `:1614` too. Add a test on a pinned thread
  like `a_pinned_worker_has_the_bound_of_the_whole_process` (`crates/nvs-host/src/blocking.rs:1071`). Read in the code:
  a serving process starts no such core, and `nvs run` pins no thread, so no program shows it today. The one other
  caller of `cpus()` found outside tests is `crates/nvs-cli/src/serve.rs:929`, which runs before the workers start.
- [ ] Stage 4: `crates/nvs-cli/tests/requests_apart.rs:1506`: the ignored test that reads `NOVIS_APART_SEEDS`, with
  the disturbing kinds in its mixes too.

### Backlog

- A worker with `blocking::bound` open SQLite transactions still stops each request that needs its pool, because each
  open transaction keeps a thread (`crates/nvs-host/src/blocking.rs:107`). Read in the code, not run.
- A connection that ends with an uncaught error under `nvs serve` writes no record. The floor in
  `crates/nvs-host/src/isolate.rs:1524` is for requests alone. `nvs run` prints the error itself
  (`crates/nvs-cli/src/peer.rs:184`), so a fix must not report it twice there.
- `Stream::write` in a task of `Core\Task::all` returns normally and the client gets no bytes
  (`crates/nvs-stdlib/src/response.rs:2528`). Its documentation says that it throws. Found by a test's author, and not
  checked again.
- Two contexts on one stack must be dropped in reverse order. The other order re-arms a word of a freed tree
  (`crates/nvs-runtime/src/ctx/mod.rs:1878`). Shipped code hands each context to a spawn or keeps it as a local, so
  nothing reaches it. That was a search and no proof.
- Two registrations on one thread must be dropped in reverse order too. The other order puts the dropped one back into
  `METER` and `SEAT` (`crates/nvs-host/src/watchdog.rs:1405`). Read in the code, not run.
- Weaker suspects of the register's readers, none reproduced:
  - `SHARES` (`crates/nvs-runtime/src/budget/gauge.rs:220`): a large request can give back the share of another.
  - `drain` (`crates/nvs-stdlib/src/mail/shared.rs:420`) sends the core's closed mail leases to the store of the
    next send. During a reload that can be the other configuration's store. The lease then ends by its own expiry.
  - `Core\Test::double` (`crates/nvs-stdlib/src/test.rs:6089`) has no check that it runs outside a server.
  - `settings_key` (`crates/nvs-stdlib/src/db/open.rs:675`) is a 64-bit hash with fixed keys, and it is the pool's
    key. Only a collision shares a connection.
  - `is_poolable` (`crates/nvs-db/src/conn.rs:487`) does not check for an open transaction. After a `BEGIN` in a
    program's SQL, the idle connection has its locks until its next use resets it.
  - `REFUSED` (`crates/nvs-host/src/scheduler.rs:1137`) stays set when the dropped body panics.

- No safe method makes an object, takes a second reference to one or clones one. `NvsObj::new`
  (`crates/nvs-runtime/src/object.rs:5133`), `OwnedValue::retained`, `OwnedValue::from_raw` and `nvs_object_clone`
  are unsafe or raw. The fuzz target `runtime_objects` makes objects with `InputValues::object`, keeps each in a
  one-entry array, and copies with `copy_graph_to`. It never calls `NvsObj`'s own methods.
- The memberships of a revocable object in a collection (`crates/nvs-runtime/src/revoke.rs:200`) are not in
  `runtime_objects`. They need a class with collection hooks.
- The joins that read a `StrPart` have no safe method. `nvs_str_concat_parts` and `nvs_str_append_parts`
  (`crates/nvs-runtime/src/string.rs:2674`) are raw entries, and so are `nvs_str_concat` and `nvs_str_concat_n`.
  The fuzz target `runtime_strings` checks only the packing of a part and `IntPlaceholder::write`.
- `StrWriter::push` (`crates/nvs-runtime/src/string.rs:1923`) says a refused writer writes no more. A later piece that
  fits is still written, so the string is no prefix. The request is already over then. Read in the code, not run.
- A spread has no safe method. `nvs_array_spread` and `nvs_array_spread_owned`
  (`crates/nvs-runtime/src/array.rs:4220`) are raw entries, so the fuzz target `runtime_arrays` makes the writes a
  spread is defined as and never calls them.
- `crates/nvs-types/src/expr/calls.rs:1881`: a `string` passed by name to a method-reference parameter skips the
  refusal a positional one gets. It is a missing diagnostic and no memory error. Read in the code, not run.
- `in_place` never passed 3 bytes in its old searches. It has the same fix as `programs`, and no search has run
  since. `bun nv fuzz in_place` runs one.
- `$this->rows = Core\Arr::append($this->rows, $row)` copies `rows` when `$row` is an array or an object, because
  the release of the argument list may run a `finally`. `$this->rows[] = $row` does not copy.
