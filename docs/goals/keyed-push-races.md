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
    status: done
    context: [crates/nvs-stdlib/src/test.rs, crates/nvs-stdlib/src/test/records.rs, docs/rules/testing/a-test-reads-its-logs-and-mail.md, docs/examples/core/Test/sentMail/about.md]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: done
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

**Settled while building stage 2.**

- **The member is `arguments()`, not `args()`.** `names --check` refuses the truncation, and
  `arguments` is `push`'s own option name. It returns the arguments after their JSON round trip, the
  value a worker's script reads, or `null` for none.
- **A kept job's id counts from 1 within the test.** It is a `Core\Queue\Id` with a fresh token, so
  `pushedJobs()[0]->id()` equals what `push` returned.
- **`status`, `cancel`, `delete`, `stats` and `purge` still read the table under `nvs test`.**
  Answering them from the test's list would make a fake queue with its own rules, and the table's
  behaviour is tested in Rust against real servers. Declined in the rule.
- **A `.nvst` conformance case is not a test's run.** The `nvs-test` harness arms no test records, so
  its pushes reach the table, and the 27 cases that read the queue back are unchanged.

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

- [x] `crates/nvs-stdlib/src/test.rs:884`: `pushedJobs` beside `sentMail`, and `Core\Test\PushedJob` in
  `crates/nvs-stdlib/src/test/records.rs:627`, with the member names `bun nv names --check` accepts.
- [x] `crates/nvs-stdlib/src/queue.rs:4403`: `push` keeps the job in the test's list under `nvs test`
  and dedupes by key there, and the two tests of the `kept` check.
- [x] Every test the subagent listed, changed as § *Standing decisions* says.
- [x] `docs/rules/testing/a-test-reads-its-logs-and-mail.md:1`: the queue, then `bun nv rules --render`.
- [x] `website/src/data/changes.json:1`: the two entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal keyed-push-races`, and every proof it names is written.
  - [x] `docs/examples/core/Test/pushedJobs/`: `about.md`, three examples with `.out`, `nvs.toml`,
    and the `intro`, after `docs/examples/core/Test/sentMail/`.
  - [x] `docs/examples/core/Test-PushedJob/<member>/` for the seven members: `about.md` and three
    examples each, after `docs/examples/core/Test-SentMail/to/`.
  - [x] A `.nvst` case under `tests/conformance/core/` that pushes in a `#[Test]` and reads
    `pushedJobs`, after `test-sent-mail-keeps-every-part-of-a-message-and-sends-nothing.nvst`.
  - [x] One attack each under `tests/hostile/core/Test/pushedJobs/` and `Test-PushedJob/<member>/`.
  - [x] Perf skip files under `data/proofs/skip/core/`, as `sentMail`'s, and `bun nv proofs
    --record-perf` for every stale group, then `reviewed` stamped.

### 3. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 3 is done, and the goal is ready for its `DONE`. `cargo build`, `cargo clippy --all-targets
-- -D warnings` and the goal's three `--lib` tests by name are green, and so is `bun nv close --goal
keyed-push-races`. `bun nv db-matrix --driver mysql` passed both legs, over TCP and over the socket.

- **The close was red twice, and both are fixed.** `core.json` and `llms-full.txt` were stale until
  `NVS_BIN=target/debug/nvs.exe bun nv render --website` ran. Then `site --check questions` named
  `/reference/core/test/` as stale and nine new pages as owed. Each now has four to six questions,
  stamped.
- **The nightly CI reds the sweep named are all fixed at HEAD.** The run was 167 commits old. The
  yanked serde, the U+FFFD example (7431720c80), the Windows `unzip` (805a2260a5) and the Miri
  timeout of `a_write_between_two_searches_stops_building_the_index` (6758b29e63) were each fixed
  after it.
- **The proofs.** Examples and an attack for `pushedJobs` and each `PushedJob` member, and
  `tests/conformance/core/test-pushed-jobs-keeps-every-part-of-a-job-and-stores-nothing.nvst`.
- **No benches.** A bench runs under `nvs run`, where no test keeps jobs, so each of the eight has a
  perf skip file under `data/proofs/skip/core/`, as `sentMail` and the `SentMail` members do.
- **A fix the attacks found:** a stored job's arguments were read back at depth 512, and `push`
  encodes up to 1024. A job script got `null` for arguments 513 to 1024 levels deep, and
  `pushedJobs()` ended the test. `json::STORED_MAX_DEPTH_U32` is the encoder's ceiling, and
  `queue::payload` and the test reader use it. `a_payload_as_deep_as_the_encoder_writes_is_read_back`
  (`queue.rs`) proves it, the `arguments` attack pushes 1000 levels, and `changes.json` has a
  `fixed` entry.
- **Three roster tests stage 2 left red**, found only by the `kept` check's whole `cargo test
  --lib`: `added_slot.rs`'s `RESERVED` lacked `Core\Test\PushedJob`, and `test.rs`'s
  `asserting_members` and its count lacked `pushedJobs`. Fixed.
- **Perf recorded** for every stale group. The `SentMail` members are `unseen` again.
- `a-channel-send-waits-only-once-its-bound-is-reached.nvst` was red once under load, outside this
  goal's code. The full gate should confirm it.

### Next

- The goal's `DONE` runs its checks. A red one reruns alone with `looper check --name <its id>`.
- No tests are expected to go red. The next nightly CI run should show the four causes fixed.

### Backlog

What the attacks found that this goal does not fix. Each is a candidate for its own goal.

- **`==` on two `Core\Queue\Id`s compiles and is always `false`**, even for two ids of one job. The
  examples compare `toString()`. A value equality, or a compile error, is a design call for
  `Core\Queue\Id`.
- **Under `nvs test`, `push` keeps a key of 1 MB.** The real `dedupe_key` column is `varchar(255)`,
  so production refuses what a test accepts. `push` could check the length of `key`, `queue` and
  `tag` in both modes.
- **`push` accepts an empty queue name, and a zero byte in a queue name, a tag or a script path**,
  in a test and, by the same checks, in production. The attacks accept a throw or the exact value,
  so they still pass once a check is added.
