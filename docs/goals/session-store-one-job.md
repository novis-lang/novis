---
looper: 1
title: "every SQLite transaction the runtime writes runs as one blocking job, and a write lock holder is never kept from the pool"
summary: "Reached when the db session store, the SQLite queue and the queue worker run each of their transactions as one job on the blocking pool, Core\\Db's runTransaction on SQLite cannot starve its own transaction, many concurrent session write-backs on one core with a small pool all commit with no lock error, and a session write-back that fails answers 500 while nothing of the answer was sent."
context: [crates/nvs-db/src/sqlite.rs, crates/nvs-host/src/blocking.rs, docs/rules/http-server/a-core-is-never-blocked-on-a-syscall.md, docs/rules/core-classes/db-transactions.md]
stages:
  - id: 1
    title: "nvs-db runs a whole SQLite transaction in one job, and the session store, the queue and the worker use it"
    status: done
    context: [crates/nvs-stdlib/src/session/sqlite.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-cli/src/worker.rs, docs/rules/http-server/a-session-is-loaded-once-and-written-back-per-key.md]
  - id: 2
    title: "Core\\Db's runTransaction on SQLite holds one pool thread for its life, a failed session write-back answers 500, and the website says what was fixed"
    status: open
    context: [crates/nvs-stdlib/src/db/transaction.rs, crates/nvs-stdlib/src/db/execute.rs, crates/nvs-stdlib/src/session.rs, crates/nvs-host/src/isolate.rs, docs/rules/http-server/a-session-is-loaded-once-and-written-back-per-key.md]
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
  - id: write-back-answers
    stage: 2
    name: "a session write-back that fails turns a whole answer into the 500 error answer and only logs under a streamed one, and many write-backs to different sessions with a load beside them all finish on one core"
    run: [cargo, test, --lib]
    tests: [a_failed_write_back_answers_the_error_page, a_failed_write_back_under_a_streamed_answer_is_only_logged, write_backs_to_many_sessions_and_a_load_all_finish_on_one_core]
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

**A session write-back that fails answers the error, while nothing of the answer was sent.** Today
`send_at_end` (`crates/nvs-stdlib/src/session.rs:2834`) logs "this request's changes to its session
were not sent, so they are lost", and the request still answers its own status, `200` included. The
write-back runs at `crates/nvs-host/src/isolate.rs:1554`, before the status and the body are taken
(`:1595`), so a whole answer can still change.

- **A whole answer becomes the error answer.** A failed write-back replaces it with what an uncaught
  error gets: status `500` and the application's error page, through the same ladder path
  (`crate::ladder::escalate`). The log line stays.
- **A streamed answer only logs.** Its head is sent already, so it keeps today's log line alone.
- **What fails.** Every `Err` of `sent_to` (`session.rs:2869`): the store's failure and the size
  refusal. A save that writes nothing because another request destroyed or moved the session is not a
  failure, and the answer keeps its status.
- **Trade-offs.** Nothing on the success path: one branch on an `Err` that already exists. The page the
  program rendered is discarded, which is the point: the client sees that the change was not saved.
  Request isolation and latency are unchanged.
- **The rule.** `rule:http-server/a-session-is-loaded-once-and-written-back-per-key` gets the paragraph,
  and its **Declined** list gets "answering the program's own status after a lost write-back: the
  client and its tests see success for a change that was not saved". `send_at_end`'s doc comment, whose
  "It reports rather than throws" and "Losing them is the answer" say the opposite, is rewritten whole.
- **Website.** One more `fixed` entry, for the session feature: "When a session change cannot be saved,
  the request now answers with status `500` and your error page."

**Many sessions at once is a test too.** `write_backs_to_many_sessions_and_a_load_all_finish_on_one_core`
runs many write-backs to *different* sessions as tasks on one core, through `on_one_core`
(`crates/nvs-stdlib/src/session/sqlite.rs:904`), and one load of another session among them. Every
write-back commits, none fails with `Deadlock`, the load returns, and a load of each session afterwards
finds its key. Counts, never a clock.

**The built shape, where it differs from the plan above.** Decided while building stage 1.

- **The job counter is the one that exists.** `nvs_host::counts::Counts::blocking_jobs` already counts
  every job a thread hands off. It is debug-only and thread-local, so release builds pay nothing,
  which is less than the planned relaxed add per job. No counter was added beside `pool_size`.
- **`in_one_job` returns `InOneJob<T>`:** `answer`, plus the spans `begun` and `ended`. Statements
  inside the steps make their own spans on the pool thread and return them in `answer`. A caller
  such as the queue then names them all after the job, because `&mut Spans` cannot cross to the
  pool thread.
- **`Statements` has `query` and `execute_many`, and the trait `nvs_db::sqlite::RunsStatements` is
  implemented by it and by `SqliteConn`.** So a helper such as the session store's `laid_out`, or
  the queue's `sqlite_statement`, is written once for both forms. `query` is also `execute` on this
  driver, as on the connection.
- **A refused `COMMIT` inside the job rolls back**, so the connection is never left in a
  transaction after the call. No caller of a job retries a commit. A panic in the steps rolls back
  through a drop guard before it is carried to the caller.
- **The busy timeout is the one already filed on the connection.** The job reads no deadline of its
  own. Every caller files one before its statements, as it did before.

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

- [x] `crates/nvs-host/src/blocking.rs:540`: `bound_this_core` and the job counter.
  `rule:http-server/a-core-is-never-blocked-on-a-syscall`.
- [x] `crates/nvs-stdlib/src/session/sqlite.rs:701`: `many_write_backs_on_one_core_with_a_small_pool_all_commit`,
  written first and run once by name with `cargo test --lib -- session::sqlite`. Its result before the
  fix goes in `### State`.
- [x] `crates/nvs-db/src/sqlite.rs:1543`: `SqliteConn::in_one_job` and `Statements`, beside
  `begin_immediate`, with their docs. `rule:core-classes/db-transactions`.
- [x] `crates/nvs-stdlib/src/session/sqlite.rs:336`: `atomically` runs on `in_one_job`, and
  `a_session_write_back_is_one_pool_job`. `rule:http-server/a-session-is-loaded-once-and-written-back-per-key`.
- [x] `crates/nvs-stdlib/src/queue.rs:4987` and `:5630`: the outermost push on `in_one_job`, and
  `a_queue_push_on_sqlite_is_one_pool_job`. `rule:concurrency/claiming-is-one-statement`.
- [x] `crates/nvs-cli/src/worker.rs:1444` and `:2071`: the claim and the dead-letter move on
  `in_one_job`, and `a_sqlite_claim_is_one_pool_job` in `crates/nvs-stdlib/tests/queue_sqlite.rs:239`.
- [x] Every other site the subagent listed whose statements are all Rust, the same way.
- [x] `data/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.json:1` and
  `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md:1`, then
  `bun nv rules --render`.

### 2. Core\Db's runTransaction on SQLite holds one pool thread for its life, a failed session write-back answers 500, and the website says what was fixed

- [ ] `crates/nvs-stdlib/src/db/transaction.rs:439`: `many_run_transactions_on_one_core_with_a_small_pool_all_commit`,
  written first, run once by name, its result before the fix in `### State`.
- [ ] `crates/nvs-db/src/sqlite.rs:1476` and `crates/nvs-stdlib/src/db/execute.rs:245`: a SQLite
  transaction a program opens pins one pool thread through `nvs_host::blocking::pin`
  (`crates/nvs-host/src/blocking.rs:955`), and its statements, commit and rollback run on it. The test
  `a_run_transaction_on_sqlite_keeps_one_pool_thread`.
- [ ] `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md:1`: the pinned half.
- [ ] `crates/nvs-stdlib/src/session/sqlite.rs:904`: `write_backs_to_many_sessions_and_a_load_all_finish_on_one_core`,
  run once by name. § *Many sessions at once is a test too*.
- [ ] `crates/nvs-stdlib/src/session.rs:2834` and `crates/nvs-host/src/isolate.rs:1554`: a failed
  write-back of a whole answer gives the `500` error answer, and one under a streamed answer only logs.
  The tests `a_failed_write_back_answers_the_error_page` and
  `a_failed_write_back_under_a_streamed_answer_is_only_logged`, written first and run once by name.
  § *A session write-back that fails answers the error*.
- [ ] `docs/rules/http-server/a-session-is-loaded-once-and-written-back-per-key.md:1`: the failed
  write-back paragraph and its Declined entry, then `bun nv rules --render`.
- [ ] `website/src/data/changes.json:1`: the three entries of § *Website*, and the session write-back's
  entry. `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal session-store-one-job`, and every proof it names is written.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done: `5d5d31db53` (session store), `366a531078` (queue), `92f9e19856` (worker),
and the rule commit after them.

- **The cause is confirmed.** Before the fix,
  `many_write_backs_on_one_core_with_a_small_pool_all_commit` (16 write-backs as tasks on one core,
  pool bound 2) failed 14 of 16 with `sqlite ERROR: the transaction was stopped to end a deadlock
  (code 5)` after 38 s. After the fix all commit in 0.06 s.
- **Built in nvs-db and the session store:** `nvs_host::blocking::bound_this_core`
  (`blocking.rs:544`); `SqliteConn::in_one_job` (`crates/nvs-db/src/sqlite.rs:1587`), `Statements`,
  `RunsStatements`, `InOneJob` and `one_job` (`:1900` to `:2075`); the session store's `atomically`.
- **The queue** (`crates/nvs-stdlib/src/queue.rs`): `sqlite_transaction` replaces `sqlite_opened`.
  At depth 0 it runs the steps through `in_one_job(true, …)`; above 0 it keeps `begin`, the
  savepoint, `commit` and `roll_back` on the connection. The steps take `&dyn RunsStatements` and a
  `Vec<QuerySpan>`, and return `SqliteFailed` (`Refused(io::Error)` or `Malformed(String)` for the
  old `Fault::fatal`s). A malformed row ends the job with a rollback and returns its message.
  `Spans::all_named` names the spans after the job. `push_in_sqlite` and `sqlite_counted` use it.
  `a_queue_push_on_sqlite_is_one_pool_job` counts one job for a keyed push and one for its dedupe hit.
- **The worker** (`crates/nvs-cli/src/worker.rs`): `sqlite_claim` and `sqlite_dead_letter_in_two` run
  on `in_one_job`; `sqlite_claimed_in_two` and `sqlite_apply` take `&dyn RunsStatements`.
  `crates/nvs-stdlib/tests/queue_sqlite.rs`'s `claim` and `dead_letter` helpers mirror them, and
  `a_sqlite_claim_is_one_pool_job` counts one job for each. The whole `queue_sqlite` suite ran: 36 pass.
- **The rule** `core-classes/a-sqlite-transaction-holds-one-pool-thread` exists with the runtime half
  only, listed in `data/rules/core-classes.json` after `db-transactions`. `bun nv rules --check` is
  clean.
- Clippy is clean. The nightly CI failures the sweep named are all from run 48341303290 on
  `8e91f6267e`, and each is fixed on `main` already: `7616981df1`, `6758b29e63`, `7431720c80` and
  `805a2260a5`.

### Next

Stage 2, in the order its items give.

1. **`runTransaction`'s test first**: `many_run_transactions_on_one_core_with_a_small_pool_all_commit`
   in `crates/nvs-stdlib/src/db/transaction.rs`'s test module (`:742`). The session store's
   `on_one_core` (`session/sqlite.rs:904`) is the shape to copy: `bound_this_core(2)`, one
   `Scheduler`, N tasks, `run_until_idle`, results through an `Rc<RefCell<…>>`. Record its result
   before the fix in `### State`.
2. **The pin**: a SQLite transaction a program opens (`transaction.rs:439` calls `.begin`; the
   connection's `begin` is `crates/nvs-db/src/sqlite.rs:1467`, `commit` `:1643`, `roll_back` `:1669`)
   pins one thread with `nvs_host::blocking::pin` (`blocking.rs:977`), and its statements, commit and
   rollback are asked through the handle. `begin_test_transaction` (`transaction.rs:702`) must take
   the pin too. The SQLite walk (`SqliteCursor`) already uses `pin`, so it is the model. Then
   `a_run_transaction_on_sqlite_keeps_one_pool_thread`.
3. **The rule's pinned half** in `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md`,
   and add `crates/nvs-stdlib/src/db/transaction.rs` to its `guardedBy`. Then `bun nv rules --render`.
4. The session items (`:904` many-sessions test, the failed write-back's `500`), the rule paragraph,
   `changes.json` and `proofs --owed`, as stage 2's list says.

No existing test is expected to go red.

### Backlog` with what blocked it.

**Lanes.** Stage 1 and stage 2 share `crates/nvs-db/src/sqlite.rs` and `blocking.rs`, so they run in
order. `case-options-and-retry-hints` stage 2 later edits `worker.rs` and `conn.rs`. This goal runs
first on the chain, so neither waits on the other.

## Stages

### 1. nvs-db runs a whole SQLite transaction in one job, and the session store, the queue and the worker use it

**Split:** an `Explore` subagent lists every `begin_immediate` and every outermost `begin` on a
`SqliteConn` outside `crates/nvs-db/src/sqlite.rs`, as `file:line` and one line each, saying whether
program code runs between the statements.

- [x] `crates/nvs-host/src/blocking.rs:540`: `bound_this_core` and the job counter.
  `rule:http-server/a-core-is-never-blocked-on-a-syscall`.
- [x] `crates/nvs-stdlib/src/session/sqlite.rs:701`: `many_write_backs_on_one_core_with_a_small_pool_all_commit`,
  written first and run once by name with `cargo test --lib -- session::sqlite`. Its result before the
  fix goes in `### State`.
- [x] `crates/nvs-db/src/sqlite.rs:1543`: `SqliteConn::in_one_job` and `Statements`, beside
  `begin_immediate`, with their docs. `rule:core-classes/db-transactions`.
- [x] `crates/nvs-stdlib/src/session/sqlite.rs:336`: `atomically` runs on `in_one_job`, and
  `a_session_write_back_is_one_pool_job`. `rule:http-server/a-session-is-loaded-once-and-written-back-per-key`.
- [x] `crates/nvs-stdlib/src/queue.rs:4987` and `:5630`: the outermost push on `in_one_job`, and
  `a_queue_push_on_sqlite_is_one_pool_job`. `rule:concurrency/claiming-is-one-statement`.
- [x] `crates/nvs-cli/src/worker.rs:1444` and `:2071`: the claim and the dead-letter move on
  `in_one_job`, and `a_sqlite_claim_is_one_pool_job` in `crates/nvs-stdlib/tests/queue_sqlite.rs:239`.
- [x] Every other site the subagent listed whose statements are all Rust, the same way.
- [x] `data/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.json:1` and
  `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md:1`, then
  `bun nv rules --render`.

### 2. Core\Db's runTransaction on SQLite holds one pool thread for its life, a failed session write-back answers 500, and the website says what was fixed

- [ ] `crates/nvs-stdlib/src/db/transaction.rs:439`: `many_run_transactions_on_one_core_with_a_small_pool_all_commit`,
  written first, run once by name, its result before the fix in `### State`.
- [ ] `crates/nvs-db/src/sqlite.rs:1476` and `crates/nvs-stdlib/src/db/execute.rs:245`: a SQLite
  transaction a program opens pins one pool thread through `nvs_host::blocking::pin`
  (`crates/nvs-host/src/blocking.rs:955`), and its statements, commit and rollback run on it. The test
  `a_run_transaction_on_sqlite_keeps_one_pool_thread`.
- [ ] `docs/rules/core-classes/a-sqlite-transaction-holds-one-pool-thread.md:1`: the pinned half.
- [ ] `crates/nvs-stdlib/src/session/sqlite.rs:904`: `write_backs_to_many_sessions_and_a_load_all_finish_on_one_core`,
  run once by name. § *Many sessions at once is a test too*.
- [ ] `crates/nvs-stdlib/src/session.rs:2834` and `crates/nvs-host/src/isolate.rs:1554`: a failed
  write-back of a whole answer gives the `500` error answer, and one under a streamed answer only logs.
  The tests `a_failed_write_back_answers_the_error_page` and
  `a_failed_write_back_under_a_streamed_answer_is_only_logged`, written first and run once by name.
  § *A session write-back that fails answers the error*.
- [ ] `docs/rules/http-server/a-session-is-loaded-once-and-written-back-per-key.md:1`: the failed
  write-back paragraph and its Declined entry, then `bun nv rules --render`.
- [ ] `website/src/data/changes.json:1`: the three entries of § *Website*, and the session write-back's
  entry. `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal session-store-one-job`, and every proof it names is written.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1's first four items landed in `5d5d31db53`.

- **The cause is confirmed.** Before the fix,
  `many_write_backs_on_one_core_with_a_small_pool_all_commit` (16 write-backs as tasks on one core,
  pool bound 2) failed 14 of 16 with `sqlite ERROR: the transaction was stopped to end a deadlock
  (code 5)` after 38 s. After the fix all commit in 0.06 s, and `a_session_write_back_is_one_pool_job`
  counts one job per save.
- **Built:** `nvs_host::blocking::bound_this_core` (`blocking.rs:544`); `SqliteConn::in_one_job`
  (`crates/nvs-db/src/sqlite.rs:1587`), `Statements` (`:1900`), `RunsStatements` (`:1952`),
  `InOneJob` (`:1991`) and `one_job` (`:2025`); the session store's `atomically` on it, with each
  caller's parameters built before the job and moved in. The test helper `on_one_core`
  (`session/sqlite.rs:904`) runs N writers on one core and returns their results and the job count.
- Clippy is clean. Only the session store's tests ran, by name, and all six pass.
- The nightly CI failures the run named are each fixed on `main` already, after that run's commit
  `8e91f6267e`: serde 1.0.230 (`7616981df1`), the Miri rounds (`6758b29e63`), the example's U+FFFD
  cut (`7431720c80`), and `Expand-Archive` for wit-bindgen (`805a2260a5`).

### Next

Stage 1's queue and worker items, in order.

1. **The queue's outermost transactions**: `push_in_sqlite` (`crates/nvs-stdlib/src/queue.rs:4936`)
   and `sqlite_counted` (`:5597`) both open through `sqlite_opened` (`:4980`). At depth 0 they move to
   `in_one_job(true, …)`. At depth above 0 they keep `begin` and the savepoint, because that is the
   program's own transaction (stage 2). The steps cannot capture `&mut Spans` or the `refused`
   closure, so they return `(answer, Vec<QuerySpan>)` and an `io::Error`. The caller maps the error
   with `refused` and names each span after the job. `sqlite_deduped`'s `Fault::fatal` for a
   non-integer id must become an `io::Error` inside the job, or a marker the caller maps back.
   `sqlite_statement` (`:5659`) and `sqlite_inserted` (`:5059`) take `&impl RunsStatements`. Then the
   test `a_queue_push_on_sqlite_is_one_pool_job`, in `queue.rs`'s test module.
2. **The worker**: `sqlite_claim` (`crates/nvs-cli/src/worker.rs:1438`) and
   `sqlite_dead_letter_in_two` (`:2056`) are all Rust, and move the same way. Then
   `a_sqlite_claim_is_one_pool_job` in `crates/nvs-stdlib/tests/queue_sqlite.rs:239`.
3. **No other site.** The subagent found no other all-Rust SQLite transaction. `db/transaction.rs:439`
   (`runTransaction`) and `:707` (`begin_test_transaction`, the test runner's per-test transaction)
   run program code between their statements, so both are stage 2's pinned thread. Stage 2 should
   check that the test runner's transaction takes the pin too.
4. **The rule pair**, `core-classes/a-sqlite-transaction-holds-one-pool-thread`, then
   `bun nv rules --render`. The session code's docs already cite the rule id, so `bun nv rules
   --check` stays red until it exists.

No existing test is expected to go red. `queue_sqlite.rs`'s claim tests read the same rows.

### Backlog
