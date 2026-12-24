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
    status: done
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

**The long search is an ignored test.** `NOVIS_APART_SEEDS=<from>..<to>` names its seeds. `cargo test` runs
the fixed ones, for at most 60 seconds in all.

**A pinned thread is outside the bound of the blocking pool.** While a transaction or a walk keeps a thread, the
pool may start one more, and a thread above the bound ends when the pin does. It spends one thread stack for each
open transaction or walk, and `[db.<name>.pool] max` caps those. It buys request isolation and latency. A larger
fixed bound only moves the point where the pool is full.

**A cancelled request ends at the member that waited.** The scheduler records the notice on the request's context,
and `run_helper` reads it before and after each member's body. It costs two loads per member call. A check at
`handed_off` and at `Pinned::ask` was weighed. It would leave the socket reads, whose I/O error a `catch` could see.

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
- [x] The same file: on one keep-alive connection, a request that ends at its memory limit and one that ends in a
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
- [x] The same file: a parent's `Ctx` and a child isolate's `Ctx` on one thread are dropped in both orders, also
  across a park. Each order leaves the thread as it was before the parent, because each `Ctx` re-arms what it
  displaced (`crates/nvs-runtime/src/ctx/mod.rs:1851`). Each order of a thread-local's reset that the register
  of stage 1 names is added to this test.

### 4. a long search is run, and every failure is fixed

- [ ] `crates/nvs-cli/tests/requests_apart.rs:1`: the ignored test that reads `NOVIS_APART_SEEDS`, run in the
  background with 5,000 seeds on Windows and, with `bun nv linux-test`, on Linux.
- [ ] Each failure is cut down to its shortest list of requests, grouped by cause, and fixed.
- [ ] Each fixed cause gets one search for the same mistake, over the register's rows first.
- [x] `docs/rules/security/isolate-shares-nothing.md:1` names the test and the register.
- [x] A fix that changes what a server does has its `website/src/data/changes.json` entry. The goal moves no other
  feature.

### 5. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done. In stage 4 the 5,000 seeds ran on Linux and on Windows, on the build of `23d1e4a33e`.
No failure was a changed reply or a leaked token.

- **Linux:** 5,000 seeds, all green.
- **Windows:** 4,995 green and 5 red. Seeds 670, 1828, 1853 and 2885 ended with the os error 10055: the host had no
  socket buffers left, with five parts side by side and a Linux run beside them. Each is green alone.
- **Seed 2382 on Windows has no known cause.** The client of a `json` request got no reply within 60 seconds, and the
  server logged that the body did not arrive whole. It is green in 20 more runs. It may be the same lack of buffers.
  Nothing shows that.

Cause A (`1f29e023cc`, and `23d1e4a33e` for every member that waits) and cause B (`a6f11c859f`) are fixed. The seeds 1,
17 and 129 are green with 2 CPUs. The red nightly ran on `origin/main`, and its fix `7925f9ec9c` is not pushed.
Clippy is green, and on Linux `thread_clean` and `pinned_worker` are.

Not run since their code changed: the tests of `nvs-runtime`, `nvs-host`, `nvs-server` and `nvs-db`, and in
`nvs-stdlib` those of `db`, `cache`, `session`, `ratelimit`, `mail`, `log`, `net` and `process`. Expected red: a test
that counts the log records of a failed request, because there is one more, and a test that calls a second member on a
cancelled context, because that member now stops at once. `bun nv site --check stale` names 16 stamps for stage 5.

### Next

- [ ] Stage 4: `crates/nvs-stdlib/src/process.rs:1064`: the same mistake as cause B, read in the code and not run.
  `wait_off_core` keeps one thread of the pool's bound for the life of a child, so a few slow `Core\Process::run` calls
  stop every other request of the worker that needs the pool. The other `blocking::run` calls of that file (`:1634`,
  `:1639`, `:1817`) need the same look.
  - The fix: a variant of `run` in `crates/nvs-host/src/blocking.rs` whose `Job` has `pins: true`, so a child's wait is
    outside the bound. `Release::release` frees the thread early there, so `run_jobs` must take `pinned` off also when
    `owed` is false.
  - A test with `bound_this_core(1)`: a waiting child, and a `run` beside it that ends.
  - The texts: the module doc of `blocking.rs`, `wait_off_core`'s doc and
    `docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md:1`. It owes a `changes.json` entry with
    `security: true` and a CVSS vector, as the entry of cause B has.
- [ ] Stage 4: `crates/nvs-db/src/sqlite.rs:1719`: decide the same for a statement outside a transaction. It waits for
  another request's write lock on a thread of the bound, for at most the busy timeout.
- [ ] Stage 4: `crates/nvs-cli/tests/requests_apart.rs:1980`: search the seeds 2000..3000 once more on Windows, with
  nothing beside it, for seed 2382. `.agent-tmp/apart.sh <exe> <log prefix> <from> <to> <parts> <first cpu> <cpus per
  part>` runs parts side by side from `crates/nvs-cli`. Run at most three parts, so the host keeps socket buffers. No
  build may run beside it, because the search starts `target/debug/nvs.exe`. Delete `apart.sh` afterwards.


### Backlog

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
