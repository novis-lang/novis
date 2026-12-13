---
looper: 1
title: "every gap record that no feature goal owns is built, or struck as a stated bound"
summary: "Reached when each of the fourteen gap records this goal owns is built and its record deleted, or struck as a stated bound in its module's prose, and bun nv owners --closes open-gaps is green."
context: [tools/nv/cmd/owners.ts, docs/agent/conventions.md]
stages:
  - id: 1
    title: "the secret, the memory ceiling and the mail limits hold"
    status: open
    context: [crates/nvs-ssh/src/kex.rs, crates/nvs-db/src/sqlite.rs, crates/nvs-host/src/worker.rs, crates/nvs-stdlib/src/mail/mod.rs]
  - id: 2
    title: "the compiler, the queue and Retry-After give the right result"
    status: open
    context: [crates/nvs-hir/src/autoload.rs, crates/nvs-types/src/case_options.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-stdlib/src/http.rs]
  - id: 3
    title: "every unproven path has a test that runs it"
    status: open
    context: [crates/nvs-cli/src/dap/mod.rs, crates/nvs-lsp/src/server.rs, crates/nvs-stdlib/src/regex.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-stdlib/src/process.rs]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: owners
    stage: 4
    name: "no gap record names this goal"
    run: [bun, nv, owners, --closes, open-gaps]
    timeout: 600
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, open-gaps]
    timeout: 900
---

# every gap record that no feature goal owns is built, or struck as a stated bound

## Why

Fourteen gap records under `data/gaps/` came from nightly failures and reviews that no feature goal
covered. Each needs an owner on the chain (`bun nv owners --check`), and they were parked on
`db-time-and-schema`, whose close then failed on work outside it. This goal owns them, so a feature
goal closes on its own work.

## Standing decisions

**One goal owns the gaps no feature goal fits** (decided at `db-time-and-schema`'s close). A gap a
later feature goal reaches moves to that goal instead. Each gap here leaves one of two ways, as
`tools/nv/cmd/owners.ts` says: built and its record deleted, or struck as a stated bound in its
module's prose with the reason.

**A design call inside a gap is the session's.** `Core\Queue\Id` equality and whether `jobs` skips an
unreadable row are design calls: decide by the priority ordering, record the choice here, and build it.

**A gap that needs a server this host cannot run** (`the-sql-server-requeue-is-unproven`) is proved
in CI's `db-matrix` leg, never struck for that reason alone.

**SQLite's memory is struck as a stated bound, not routed through the Rust allocator** (stage 1).
`crates/nvs-db/tests/sqlite_sort_memory.rs` measured it: an `ORDER BY`, a `GROUP BY` and a
`DISTINCT` over 25 MB of rows each finish under an 8 MB `hard_heap_limit`, because the sorter
and every temporary b-tree spill to a temporary file past the connection's caches. So one
statement's working set is the caches plus the values `cap_length` bounds, whatever the row
count. `SQLITE_CONFIG_MALLOC` into the Rust allocator would add unsafe FFI to a safe crate. It
would also charge only a pool job's net bytes, because the pool thread has no ceiling while a
job runs. And a pooled connection's cache would be charged to whichever request first filled it.
The one path the bound leaves open is a private `:memory:` main database: its own tables grow
with every insert, and the next session closes it. `cap_length` also sets that database's
`max_page_count` from the request's headroom, at a cost of one pragma per statement on a
`:memory:` target only.

## Stages

### 1. the secret, the memory ceiling and the mail limits hold

- [x] `data/gaps/nvs-ssh/the-ssh-shared-secret-is-not-cleared-on-drop.json`: `Secret` clears its
  buffer on drop as `ClearedKey` does, with a test.
  - [x] `Cleared` wipes the whole capacity on drop; `K`, the raw agreed secret and the exchange
    hash's input are each one, written at their final size.
  - [x] `kex::tests` pins the wipe and the no-growth writes; the record is deleted.
- [ ] `data/gaps/nvs-db/sqlite-memory-is-outside-a-request-ceiling.json`: SQLite's allocations are
  charged to the request, or the module states the bound `cap_length` gives.
  - [x] Count first: `tests/sqlite_sort_memory.rs` shows a sort, a `GROUP BY` and a `DISTINCT`
    over three times an 8 MB `hard_heap_limit` complete under it; the decision is recorded.
  - [ ] `cap_length` (`crates/nvs-db/src/sqlite.rs:2476`) sets a private `:memory:` main
    database's `max_page_count` to its page count plus the headroom's pages, with a test that an
    insert past the headroom fails as an overrun.
  - [ ] A `# What SQLite allocates` section in `sqlite.rs`'s module doc states the bound and
    names the test; the record is deleted.
- [ ] `data/gaps/nvs-host/queue-workers-that-send-mail-are-not-counted.json`: the mail connection
  limit counts queue worker cores that send mail.
- [ ] `data/gaps/nvs-stdlib/a-send-with-no-host-does-not-wait.json`: a send with no runtime host
  waits, or every path that sends has a host, with a test for each.

### 2. the compiler, the queue and Retry-After give the right result

- [ ] `data/gaps/nvs-hir/a-glob-folder-named-core-gets-the-core-prefix.json`: a folder named `Core`
  under a glob with no `prefix` gives `E0327`.
- [ ] `data/gaps/nvs-types/w1040-does-not-warn-for-a-constant.json`: `W1040` reads a constant's
  folded value.
- [ ] `data/gaps/nvs-stdlib/two-queue-ids-for-one-job-are-not-equal.json` and
  `data/gaps/nvs-stdlib/one-unreadable-row-fails-the-whole-job-list.json`: decide each, then build it.
- [ ] `data/gaps/nvs-stdlib/retry-after-reads-two-date-forms-and-the-real-clock.json`: all three date
  forms, against the test's clock. Then `Core\Http`'s perf is recorded.

### 3. every unproven path has a test that runs it

- [ ] `data/gaps/nvs-cli/a-dap-launch-of-a-broken-program-can-hang-on-windows.json`: the test's
  waits are bounded, so a hang reports, and the lost event is found.
- [ ] `data/gaps/nvs-lsp/opening-a-settled-file-can-resolve-more-than-counted.json`: reproduced with
  `bun nv copies`, then fixed in the server.
- [ ] `data/gaps/nvs-stdlib/the-vendored-regex-tests-run-nowhere.json`: the vendored tests run in CI.
- [ ] `data/gaps/nvs-stdlib/the-sql-server-requeue-is-unproven.json`: the SQL Server leg runs it.
- [ ] `data/gaps/nvs-stdlib/a-test-cannot-read-the-commands-a-program-ran.json`: built as
  `Core\Test::sentCli` with its feature proofs, or moved to a goal of its own.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1's SSH secret is built and its record deleted (`kex::Cleared`, two `kex::tests`). SQLite's
memory is measured and decided: see the standing decision. Thirteen records name this goal. The
nightly CI reds of run 49004866603 were on `a786f45`. They were fixed before this goal began, and the
push run on `16f76a36ba` is green on every one of those jobs.

### Next

1. SQLite's two open checkpoints, in `crates/nvs-db/src/sqlite.rs`: `cap_length` (line 2476) and
   its callers at 2007, 2251 and 2339. `SqliteConn::is_private` (line 1772) tells a
   `:memory:` main database apart. Then the module doc section, and delete
   `data/gaps/nvs-db/sqlite-memory-is-outside-a-request-ceiling.json`.
2. The mail limit for queue workers (`crates/nvs-host/src/worker.rs`, the mail connection limit).
3. A send with no runtime host (`crates/nvs-stdlib/src/mail/mod.rs`).

No test is expected to go red. `sqlite_sort_memory` sets a process-wide SQLite limit, so it stays
a test binary of its own.

### Backlog
