---
looper: 1
title: "a keyed push that races another push of its key returns the pending job, and a push under nvs test is kept for the test"
summary: "Reached when concurrent Core\\Queue::push calls with one new key on PostgreSQL, MySQL and MariaDB all return the one pending job and none throws, a push in the caller's own transaction that loses a deadlock says it can be repeated, and under nvs test a push stores nothing and Core\\Test::pushedJobs returns it."
context: [crates/nvs-stdlib/src/queue.rs, crates/nvs-stdlib/tests/queue.rs, docs/rules/concurrency/a-tag-groups-jobs-and-a-key-dedupes-them.md, docs/rules/core-classes/queue-storage-is-a-table.md]
stages:
  - id: 1
    title: "a keyed push that loses the race to another push of its key returns the pending job on every server backend"
    status: done
  - id: 2
    title: "under nvs test a push stores nothing, Core\\Test::pushedJobs returns it, and the website says what changed"
    status: open
    context: [crates/nvs-stdlib/src/test.rs, crates/nvs-stdlib/src/test/records.rs, docs/rules/testing/a-test-reads-its-logs-and-mail.md, docs/examples/core/Test/sentMail/about.md]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: races
    stage: 1
    name: "many concurrent pushes of one new key on the run's server leg all return the same job id, none throws, and the table holds one pending row for the key"
    run: [cargo, test, --test, queue]
    tests: [concurrent_pushes_of_a_new_key_return_one_job, concurrent_pushes_of_a_new_key_inside_transactions_throw_a_repeatable_error_or_return_one_job]
    timeout: 1800
  - id: kept
    stage: 2
    name: "under nvs test a push stores no row, a second push of its key returns the first job, and Core\\Test::pushedJobs returns each push of the test in order"
    run: [cargo, test, --lib]
    tests: [a_push_under_nvs_test_is_kept_for_the_test, a_keyed_push_under_nvs_test_dedupes_within_the_test]
    timeout: 1800
  - id: proofs
    stage: 2
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, keyed-push-races]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, keyed-push-races]
    timeout: 900
---

# a keyed push that races another push of its key returns the pending job, and a push under nvs test is kept for the test

## Why

`Core\Queue::push` with a `key` promises that a second push of a pending key adds nothing and returns the
pending job (`rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them`). Two pushes of one new key at
the same moment break that promise on every server backend, and one of them throws an `IOError`, so its
job is lost.

- **MySQL and MariaDB.** `INSERT_MYSQL` (`crates/nvs-stdlib/src/queue.rs:887`) reads
  `select … where dedupe_pending = ? for update`, then inserts. On a key with no pending row, the read
  takes a gap lock on the unique index `nvs_jobs_dedupe`. Gap locks do not conflict, so both sessions
  hold one. Each insert then waits for an insert intention lock in the gap the other holds, and InnoDB
  ends the deadlock with error 1213. A finished job of the key leaves a delete-marked entry in the index
  until purge, so the gap sits right behind a key that was used before, which is when a busy key meets
  this most.
- **PostgreSQL.** `INSERT_POSTGRES` (`queue.rs:597`) is one statement, but at read committed both
  statements' `existing` arm sees nothing, both insert, and the second waits on the unique index and
  then fails with a unique violation.
- **SQL Server.** `INSERT_SQLSERVER` (`queue.rs:943`) reads with `updlock, holdlock`, a range lock, which
  meets the same deadlock shape. Not reproduced; stage 1 checks it on the SQL Server leg.
- **Every refusal is thrown.** `push_in_one` (`queue.rs:4664`), `push_in_two` (`queue.rs:4737`) and
  `push_in_tds` (`queue.rs:4789`) map every refused statement through `insert_refused`
  (`queue.rs:4646`), an `IOError`. Nothing reads the key again.
- **SQLite is safe.** `INSERT_SQLITE` runs in `begin_immediate`'s transaction, which takes the write lock
  before the read.

A second ask came with it. Under `nvs test`, a push lands in the instance's real queue, and a worker runs
the job against whatever the job calls. `Core\Mail` sends nothing under `nvs test`, and
`Core\Test::sentMail` returns the messages (`rule:testing/a-test-reads-its-logs-and-mail`), because a test
never reaches a real person or service. A queue push is the one outbound effect that still does.

## Standing decisions

**A keyed push that loses the race reads the key again and returns the pending job.** A push outside a
transaction of the caller's own treats a unique violation (PostgreSQL `23505`, MySQL `1062`, SQL Server
`2601`/`2627`), a deadlock (MySQL `1213`, PostgreSQL `40P01`, SQL Server `1205`) and a serialization
failure (`40001`) on its keyed insert as "another push of this key won": it runs the dedupe read once more
and returns that job's id and token. If that read finds nothing, the winner's job already finished, and
the push inserts once more. The loop is bounded at three attempts, and the third refusal throws as today.

- **PostgreSQL.** The insert arm gains `on conflict (dedupe_pending) do nothing`, so the loser gets no
  error and no row; an empty answer then runs the dedupe read alone. No transaction is aborted, so this
  also holds inside the caller's transaction.
- **MySQL and MariaDB.** The read loses its `for update` and becomes a plain read, then the insert runs.
  A plain read takes no gap lock, so two inserts meet only on the unique index, as a `1062` or, behind a
  delete-marked entry, a `1213`, and both are retried as above. `push_in_two`'s own transaction stays for
  `rule:concurrency/enqueue-commits-with-your-write`.
- **Inside the caller's own transaction on MySQL, MariaDB and SQL Server a deadlock still throws.** The
  server rolls back the whole transaction, the caller's writes included, so the push cannot repeat it.
  The error is `Core\Db\DbError` of kind `Deadlock` (`rule:core-classes/db-error`), and its message says
  the transaction was rolled back and can be run again. A unique violation inside the caller's
  transaction rolls back only the push's savepoint, so it is retried like any other.
- **Memory.** Nothing new is held. A retried push costs one more round trip, only when it loses a race.
- **Speed.** The common push is one round trip fewer on MySQL and MariaDB (no locking read) and the same
  on PostgreSQL.
- **Simplicity.** The promise of `key` holds with no change to its API, and the reason a push throws
  shrinks to "the database refused it three times".

**Under `nvs test`, a push stores nothing and the test reads it back.** `Core\Queue::push` keeps the job
in the test's list and writes no row, as `Core\Mail::send` keeps a message. `Core\Test::pushedJobs():
array<Core\Test\PushedJob>` returns the pushes since the test started, by the test, its requests and its
runs, in order. `Core\Test\PushedJob` reads back what `push` took: `queue()`, `script()`, `args()`,
`key()`, `tag()` and `runAt()`, plus `id()`, the id the push returned. A keyed push dedupes within the
test's list exactly as against the table. A test that wants a job's effect runs its script itself with
`Core\Test::run`. Stage 2's first item names the final member names after `bun nv names --check`.

- **Every test that today pushes and reads the real queue back** is listed by an `Explore` subagent in
  stage 2's first item and changed to read `Core\Test::pushedJobs`, or moved to a Rust test where it
  tests the queue's storage itself.
- **No setting turns it off.** A test that reaches the real queue is the bug this closes, as a test that
  sends real mail is.
- **Memory.** The pushes of one test, freed with it.

**Declined:**

- **A retry around the whole push in every case.** Inside the caller's transaction it would repeat a
  push whose transaction the server already rolled back, and commit it without the caller's writes.
- **`insert ignore` on MySQL.** It turns every error of the insert into a warning, not just the
  duplicate, so a real failure would return a job that was never stored.
- **A table lock or an advisory lock per key.** Every push would wait on every other push of any key, or
  pay a round trip for the lock.
- **Running pushed jobs under `nvs test` in process.** A test would run work it never asked for, and a
  job that calls a service would reach it.

**Settled while building stage 1.**

- **The throw inside the caller's transaction carries the server's kind.** It is `Deadlock` for
  `1213`, `40P01` and `1205`, and `SerializationFailure` for `40001`. Both are the kinds
  `runTransaction`'s `retries` repeats (`crates/nvs-stdlib/src/db/transaction.rs:478`), so a caller
  with `retries` set gets the repeat with no code of its own.
- **On MySQL and MariaDB, the second read inside the caller's transaction locks.** It is
  `REREAD_MYSQL`, `lock in share mode`. The transaction's plain reads see the snapshot of its first
  read, and the winner committed after it, so a plain read would miss the winner three times.
  Outside the caller's transaction each attempt opens its own, and the read stays plain.
- **SQL Server's read loses `updlock, holdlock` too.** It is the same gap-lock deadlock, and the
  unique key decides the race as on MySQL.
- **The retry is `queue::push_row`, `pub`, over `queue::PushConn`.** `tests/queue.rs` runs it on
  connections of its own, so the race tests run the push's own statements and loop, not a copy.
  `push` builds the row in `INSERT_MYSQL`'s order once, and `push_row` reorders it for PostgreSQL.
- **Every attempt losing to a job already gone throws `IOError`.** That is `PushRefused::Contended`,
  and it needs the winner's job claimed three times between a loser's insert and its read.

**The rules.** Stage 1 adds the race to `rule:concurrency/a-tag-groups-jobs-and-a-key-dedupes-them` and
the statement shapes to `rule:core-classes/queue-storage-is-a-table`. Stage 2 adds the queue to
`rule:testing/a-test-reads-its-logs-and-mail`. Each fragment states the trade-offs above and its
Declined list. `bun nv rules --render` after each.

**Website.** `website/src/data/changes.json` gets a `fixed` entry for `Core\Queue::push` and a `new`
entry for `Core\Test::pushedJobs`, each with the feature id `bun nv proofs --owed --goal
keyed-push-races` prints. Their texts follow AGENTS.md § *Text an end user reads*, for example "Two
pushes with the same `key` at the same moment both return the one pending job. Before, one of them could
throw an `IOError`, and its job was lost." `Core\Test::pushedJobs` gets its `about.md`, three examples
and its help, as `bun nv proofs --id` lists.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** `session-store-one-job` moves the SQLite push onto one blocking job (`queue.rs:4987`), and
`case-options-and-retry-hints` edits the queue's retry hints after this goal. This goal runs between
them on the chain, and stage 1 touches only the server dialects' push.

## Stages

### 1. a keyed push that loses the race to another push of its key returns the pending job on every server backend

- [x] `crates/nvs-stdlib/tests/queue.rs:97`: `concurrent_pushes_of_a_new_key_return_one_job`, many
  threads pushing one new key at once on the run's leg, written first and run once by name on the
  PostgreSQL and MariaDB legs. Its result before the fix goes in `### State`.
- [x] `crates/nvs-stdlib/src/queue.rs:597`: `INSERT_POSTGRES` with `on conflict (dedupe_pending) do
  nothing`, and `push_in_one` reads the key again on an empty answer.
- [x] `crates/nvs-stdlib/src/queue.rs:887` and `:4737`: `INSERT_MYSQL`'s read without `for update`, and
  `push_in_two` retries a `1062` or `1213` outside the caller's transaction, at most three attempts.
- [x] `crates/nvs-stdlib/src/queue.rs:4789`: `push_in_tds` the same, checked on the SQL Server leg.
- [x] `crates/nvs-stdlib/src/queue.rs:4646`: a deadlock inside the caller's transaction throws
  `Core\Db\DbError` of kind `Deadlock` with the message of § *Standing decisions*, and
  `concurrent_pushes_of_a_new_key_inside_transactions_throw_a_repeatable_error_or_return_one_job`.
- [x] `docs/rules/concurrency/a-tag-groups-jobs-and-a-key-dedupes-them.md:1` and
  `docs/rules/core-classes/queue-storage-is-a-table.md:1`, then `bun nv rules --render`.

### 2. under nvs test a push stores nothing, Core\Test::pushedJobs returns it, and the website says what changed

**Split:** an `Explore` subagent lists every `.nvst`, `.nvs` example and Rust test that pushes under
`nvs test` and reads the queue back, as `file:line` and one line each.

- [ ] `crates/nvs-stdlib/src/test.rs:884`: `pushedJobs` beside `sentMail`, and `Core\Test\PushedJob` in
  `crates/nvs-stdlib/src/test/records.rs:627`, with the member names `bun nv names --check` accepts.
- [ ] `crates/nvs-stdlib/src/queue.rs:4403`: `push` keeps the job in the test's list under `nvs test`
  and dedupes by key there, and the two tests of the `kept` check.
- [ ] Every test the subagent listed, changed as § *Standing decisions* says.
- [ ] `docs/rules/testing/a-test-reads-its-logs-and-mail.md:1`: the queue, then `bun nv rules --render`.
- [ ] `website/src/data/changes.json:1`: the two entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal keyed-push-races`, and every proof it names is written.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done, in commit `fix(queue): a keyed push that loses the race …`.

- **Before the fix**, run by name with one attempt and the old statement texts: on PostgreSQL both race
  tests failed in round 0 with `23505` on `nvs_jobs_dedupe`. On MariaDB the outside-a-transaction test
  failed in round 0 with `1213` (deadlock), and the inside-a-transaction one passed.
- **After the fix**, `bun nv db-matrix` was green on the PostgreSQL, MariaDB and SQL Server legs, both
  sockets included, with both race tests in the `queue` suite. The MySQL leg was not run. It sends
  MariaDB's texts unchanged, and stage 3 can run it with `bun nv db-matrix --driver mysql`.
- The retry is `queue::push_row` (`crates/nvs-stdlib/src/queue.rs`, `PushConn`, `PushRefused`,
  `retry_after`), and § *Standing decisions* § *Settled while building stage 1* records its choices.
- No tests are expected to go red. `INSERT_MYSQL.first` lost `for update` and `INSERT_SQLSERVER.first`
  lost `updlock, holdlock`, and no test pinned either text.
- The sweep's six nightly failures (run 48341303290) were already fixed at HEAD before this session:
  serde 1.0.230 in every lockfile, `Expand-Archive` for wit-bindgen, the Miri test's 500 rounds, and the
  U+FFFD example, whose 3 examples and 2 attacks pass locally.

### Next

- Stage 2, after its `**Split:**` line: an `Explore` subagent lists every test that pushes under
  `nvs test` and reads the queue back. Then `pushedJobs` beside `sentMail` at
  `crates/nvs-stdlib/src/test.rs:884`, and `Core\Test\PushedJob` in
  `crates/nvs-stdlib/src/test/records.rs:627`. Then `push`'s test branch at the top of
  `crates/nvs-stdlib/src/queue.rs`'s `push` body, before `open_named`.
- The `changes.json` `fixed` entry for `Core\Queue::push` needs a `// covers:` marker on the two race
  tests first (playbook: a fix proved by new Rust tests).

### Backlog
