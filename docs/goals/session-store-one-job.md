---
looper: 1
title: "every SQLite transaction the runtime writes runs as one blocking job, and a write lock holder is never kept from the pool"
summary: "Reached when the db session store, the SQLite queue and the queue worker run each of their transactions as one job on the blocking pool, Core\\Db's runTransaction on SQLite cannot starve its own transaction, and many concurrent session write-backs on one core with a small pool all commit with no lock error."
context: [crates/nvs-db/src/sqlite.rs, crates/nvs-host/src/blocking.rs, docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md, docs/rules/core-classes/db-transactions.md]
stages:
  - id: 1
    title: "nvs-db runs a whole SQLite transaction in one job, and the session store, the queue and the worker use it"
    status: open
    context: [crates/nvs-stdlib/src/session/sqlite.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-cli/src/worker.rs, docs/rules/http-server/a-session-is-loaded-once-and-written-back-per-key.md]
  - id: 2
    title: "Core\\Db's runTransaction on SQLite holds one pool thread for its life, and the website says what was fixed"
    status: open
    context: [crates/nvs-stdlib/src/db/transaction.rs, crates/nvs-stdlib/src/db/execute.rs]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: one-job
    stage: 1
    name: "many concurrent session write-backs on one core with a pool bound of two all commit, none fails with a lock error, and each transaction runs as one pool job"
    run: [cargo, test, --lib]
    tests: [many_write_backs_on_one_core_with_a_small_pool_all_commit, a_session_write_back_is_one_pool_job, a_queue_push_on_sqlite_is_one_pool_job]
    timeout: 1800
  - id: claims
    stage: 1
    name: "the SQLite queue's claim and dead-letter move still give each job to one worker, with each transaction one job"
    run: [cargo, test, --test, queue_sqlite]
    tests: [two_connections_claiming_one_sqlite_file_never_come_back_with_the_same_job, a_sqlite_claim_is_one_pool_job]
    timeout: 1800
  - id: run-transaction
    stage: 2
    name: "many concurrent runTransaction calls on one SQLite file, on one core with a pool bound of two, all commit and none fails with a lock error"
    run: [cargo, test, --lib]
    tests: [many_run_transactions_on_one_core_with_a_small_pool_all_commit, a_run_transaction_on_sqlite_keeps_one_pool_thread]
    timeout: 1800
  - id: proofs
    stage: 2
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, session-store-one-job]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, session-store-one-job]
    timeout: 900
---

# every SQLite transaction the runtime writes runs as one blocking job, and a write lock holder is never kept from the pool

## Why

A SQLite statement runs off the core, as one job on the core's bounded blocking pool
(`nvs_db::SqliteConn::query`, `crates/nvs-db/src/sqlite.rs:1198`, through `nvs_host::blocking::run`,
`crates/nvs-host/src/blocking.rs:578`). The pool has `bound()` threads, twice the core count
(`blocking.rs:100`, `rule:http-server/a-core-is-never-blocked-on-a-syscall`).

The SQLite session store runs every write as `BEGIN IMMEDIATE`, several statements and a commit
(`atomically`, `crates/nvs-stdlib/src/session/sqlite.rs:336`). Each of those is its own job. This is
the store a tree with no `[session] backend` gets
(`rule:http-server/no-session-block-means-the-data-folder-store`), so it is the default.

That shape can starve itself. Many requests on one core each start a session at once. One transaction
takes the write lock. The others' `BEGIN IMMEDIATE` jobs wait in SQLite's busy handler for that lock,
for up to `busy_timeout` (5000 ms, `sqlite.rs:916`, and `session/sqlite.rs:174`), each on a pool
thread. Once they fill the pool, the lock holder's next statement queues behind them and gets no
thread. The waiters time out with `SQLITE_BUSY`, which `rule:core-classes/db-error` maps to
`DbErrorKind::Deadlock` (`crates/nvs-db/src/sqlite.rs:725`, the message at
`crates/nvs-db/src/conn.rs:650`): "the transaction was stopped to end a deadlock". Requests wait
seconds, and some write-backs fail.

The same shape is in three more places: the SQLite queue's push and claim (`sqlite_opened`,
`crates/nvs-stdlib/src/queue.rs:4987`, committed at `:5630`), the worker's claim (`sqlite_claim`,
`crates/nvs-cli/src/worker.rs:1444`) and its dead-letter move (`worker.rs:2071`). `Core\Db`'s
`runTransaction` on SQLite (`crates/nvs-stdlib/src/db/transaction.rs:439`, `begin` at
`crates/nvs-stdlib/src/db/execute.rs:245`) has it too, with program code between its statements.

## Standing decisions

**One transaction the runtime writes is one blocking job.** `nvs-db` gains
`SqliteConn::in_one_job(immediate, steps)`: one `blocking::run` whose closure takes the connection's
lock, runs `BEGIN IMMEDIATE` (or `BEGIN` when `immediate` is false), runs `steps` against the locked
connection, and commits when `steps` returns `Ok((true, _))` or rolls back otherwise, all on one pool
thread. `steps` is `FnOnce(&Statements<'_>) -> io::Result<(bool, T)> + Send + 'static`, where
`Statements` offers the `query`, `execute` and `execute_many` forms the callers use now, without a
handoff of their own.

- **The connection state stays one.** The method moves the connection's `State` and depth
  (`sqlite.rs:1476` to `:1616`) as `begin_immediate`, `commit` and `roll_back` do, so a caller after it
  sees what it saw after the three calls.
- **The spans stay.** It returns one span per statement, `BEGIN` and `COMMIT` included, as the separate
  calls did, so the queue's `spans.named` records and the debug records are unchanged.
- **The deadline stays.** The statement deadline (`set_busy_timeout`, `sqlite.rs:2164`) is applied once,
  at the job's start, from the remaining wall time, as the first statement applies it now.
- **The memory and CPU carry stay.** The job is one `blocking::run`, so the charge and CPU time move
  back to the request as they do for any job.
- **A nested level is not a job.** The queue's push inside the request's own transaction
  (`queue.rs:4989`, depth above zero) opens a savepoint on the outer transaction and stays as it is: it
  is part of a transaction the program holds, which stage 2 covers.

**Every SQLite transaction the runtime writes takes it.** The four sites of § *Why*: the session store's
`atomically` and its five callers (`session/sqlite.rs:180`, `:436`, `:481`, `:554`, `:600`), the
queue's outermost push (`queue.rs:4987` to `:5637`), the worker's claim (`worker.rs:1444`) and its
dead-letter move (`worker.rs:2071`). Stage 1's first item has an `Explore` subagent list every other
`begin_immediate` and outermost `begin` on a `SqliteConn` in the tree; each one it finds whose
statements are all Rust is changed the same way, in the same stage.

**`Core\Db::runTransaction` on SQLite holds one pool thread for its life.** It runs program code between
its statements, so it cannot be one closure. It uses `nvs_host::blocking::pin` (`blocking.rs:955`)
instead: the `BEGIN` pins a thread, every statement and the end of the transaction are asked through the
pinned handle, and the handle is dropped at commit or rollback. The holder's statements then never queue
behind other jobs. A pin waits for a free thread when the pool is full, and the `BEGIN` takes no lock
before it has its thread, so a wait there never holds a lock.

- **Memory.** One pool thread per SQLite transaction open on a core, inside `bound()`, O(in-flight).
  A transaction opened by a request ends with it, so the pin ends with it too, as `pin`'s doc says.
- **The other drivers are untouched.** Their statements are network round trips on the core, not pool
  jobs.

**The first test confirms the cause before the fix.** The test of the `one-job` check runs many session
write-backs as tasks of one `nvs_host::Scheduler` on one core, with that core's pool bound set to two.
It is written first, and on the current tree it fails with a lock error. If it does not, the session
raises the writers up to 64. If it never fails, the cause is elsewhere: the session writes what it
saw in `### State` and still lands the one-job form, because one handoff per transaction is less work
than one per statement (`rule:programs/less-work-is-taken`).

- **The bound is set by a test hook.** `nvs_host::blocking` gains `#[doc(hidden)] pub fn
  bound_this_core(n)`, which sets the calling thread's pool bound before its first job, as
  `nvs_runtime::budget::skip_idle_time` is a test hook. No configuration key is added.
- **The assertions are counts, never a clock.** Every write-back commits. None returns an error of the
  kind `Deadlock`. The pool ran one job per transaction, read through a job counter beside `pool_size`
  (`blocking.rs:540`), which is one relaxed add per job.
- **Where the tests live.** The session tests go in `session/sqlite.rs`'s test module (`:701`, the one
  `cfg(test)` block that file has). The queue's claim test goes in
  `crates/nvs-stdlib/tests/queue_sqlite.rs`. The `runTransaction` tests go in the test module of
  `crates/nvs-stdlib/src/db/transaction.rs`.

**The rule.** Stage 1 writes the rule `core-classes/a-sqlite-transaction-holds-one-pool-thread`: a SQLite
transaction runs on one pool thread from its `BEGIN` to its end, as one job when the runtime writes it
and as a pinned thread when a program does. The pair is `data/rules/core-classes/<slug>.json` and
`docs/rules/core-classes/<slug>.md`, `status: shipped`, `guardedBy` the tests above, with its
`**Memory:**` bullet and a `**Declined:**` list: a larger pool bound (it moves the point of starvation,
it does not remove it); a busy handler that gives up at once (a writer would fail instead of waiting its
turn); and a lock wait parked on the core instead of a pool thread (SQLite's busy wait is inside the C
call, so it cannot be parked). `bun nv rules --render` after it.

**Website.** `website/src/data/changes.json` gets `fixed` entries, `breaking: false`: one for the SQLite
session store, one for the SQLite queue, and one for `Core\Db\Queryable::runTransaction` on SQLite.
Each uses the feature id `bun nv proofs --owed --goal session-store-one-job` prints for it. Each text
says what a user saw and what happens now, as AGENTS.md § *Text an end user reads* says, for example
"Many requests that start a session at the same time no longer wait for seconds, and their sessions are
saved." No page changes, because no setting and no member changes.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 and stage 2 share `crates/nvs-db/src/sqlite.rs` and `blocking.rs`, so they run in
order. `case-options-and-retry-hints` stage 2 later edits `worker.rs` and `conn.rs`. This goal runs
first on the chain, so neither waits on the other.

## Stages

### 1. nvs-db runs a whole SQLite transaction in one job, and the session store, the queue and the worker use it

**Split:** an `Explore` subagent lists every `begin_immediate` and every outermost `begin` on a
`SqliteConn` outside `crates/nvs-db/src/sqlite.rs`, as `file:line` and one line each, saying whether
program code runs between the statements.

- [ ] `crates/nvs-host/src/blocking.rs:540`: `bound_this_core` and the job counter.
  `rule:http-server/a-core-is-never-blocked-on-a-syscall`.
- [ ] `crates/nvs-stdlib/src/session/sqlite.rs:701`: `many_write_backs_on_one_core_with_a_small_pool_all_commit`,
  written first and run once by name with `cargo test --lib -- session::sqlite`. Its result before the
  fix goes in `### State`.
- [ ] `crates/nvs-db/src/sqlite.rs:1543`: `SqliteConn::in_one_job` and `Statements`, beside
  `begin_immediate`, with their docs. `rule:core-classes/db-transactions`.
- [ ] `crates/nvs-stdlib/src/session/sqlite.rs:336`: `atomically` runs on `in_one_job`, and
  `a_session_write_back_is_one_pool_job`. `rule:http-server/a-session-is-loaded-once-and-written-back-per-key`.
- [ ] `crates/nvs-stdlib/src/queue.rs:4987` and `:5630`: the outermost push on `in_one_job`, and
  `a_queue_push_on_sqlite_is_one_pool_job`. `rule:concurrency/claiming-is-one-statement`.
- [ ] `crates/nvs-cli/src/worker.rs:1444` and `:2071`: the claim and the dead-letter move on
  `in_one_job`, and `a_sqlite_claim_is_one_pool_job` in `crates/nvs-stdlib/tests/queue_sqlite.rs:239`.
- [ ] Every other site the subagent listed whose statements are all Rust, the same way.
- [ ] `data/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.json:1` and
  `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md:1`, then
  `bun nv rules --render`.

### 2. Core\Db's runTransaction on SQLite holds one pool thread for its life, and the website says what was fixed

- [ ] `crates/nvs-stdlib/src/db/transaction.rs:439`: `many_run_transactions_on_one_core_with_a_small_pool_all_commit`,
  written first, run once by name, its result before the fix in `### State`.
- [ ] `crates/nvs-db/src/sqlite.rs:1476` and `crates/nvs-stdlib/src/db/execute.rs:245`: a SQLite
  transaction a program opens pins one pool thread through `nvs_host::blocking::pin`
  (`crates/nvs-host/src/blocking.rs:955`), and its statements, commit and rollback run on it. The test
  `a_run_transaction_on_sqlite_keeps_one_pool_thread`.
- [ ] `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md:1`: the pinned half.
- [ ] `website/src/data/changes.json:1`: the three entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal session-store-one-job`, and every proof it names is written.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Written by an interactive session on 2026-12-09. Nothing of this goal is built, and the cause in § *Why*
is read from the code, not yet run. Every anchor was read on that day.

### Next

Stage 1 from its first item: the test hook and the job counter in `crates/nvs-host/src/blocking.rs:540`,
then the failing test in `crates/nvs-stdlib/src/session/sqlite.rs:701`.

### Backlog
