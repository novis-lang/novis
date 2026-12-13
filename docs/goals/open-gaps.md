---
looper: 1
title: "every gap record that no feature goal owns is built, or struck as a stated bound"
summary: "Reached when each of the fourteen gap records this goal owns is built and its record deleted, or struck as a stated bound in its module's prose, and bun nv owners --closes open-gaps is green."
context: [tools/nv/cmd/owners.ts, docs/agent/conventions.md]
stages:
  - id: 1
    title: "the secret, the memory ceiling and the mail limits hold"
    status: done
    context: [crates/nvs-ssh/src/kex.rs, crates/nvs-db/src/sqlite.rs, crates/nvs-host/src/worker.rs, crates/nvs-stdlib/src/mail/mod.rs]
  - id: 2
    title: "the compiler, the queue and Retry-After give the right result"
    status: done
    context: [crates/nvs-hir/src/autoload.rs, crates/nvs-types/src/case_options.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-stdlib/src/http.rs]
  - id: 3
    title: "every unproven path has a test that runs it"
    status: done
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
The one path the bound left open is a private `:memory:` main database: its own tables grow
with every insert, and the next session closes it. `cap_pages` sets that database's whole
`max_page_count` to the request's headroom, at a cost of two pragmas per statement on a private
target only. The cap is on the total, not page count plus headroom: the pages are never charged,
so the headroom does not shrink as they grow, and a moving cap bounded nothing.

**The mail pool counts the cores that may send, not the cores started so far** (stage 1). Worker
cores start lazily, so a count of started cores would let a session kept early hold the only place
a later core's send waits for. `task_cores_bound` is therefore an upper bound: a server's serving
cores, or the program's thread plus every placement set's bound. A limited block in a process with
more such cores than `connections` pays one handshake per send. A block with no limit takes no
place and always keeps. A thread with no runtime host sleeps through a mail wait, as
`nvs_host::timer::park_until` does off a core; the wait is bounded by `acquire` and `until`.

**`Core\Queue\Id` compares by value** (stage 2). It joins the six `Core\Time` classes on
`nvs_stdlib::registry::value_slots`, over its row, queue and token, and so takes no added slot.
An `Id` is immutable and exact, and every `parse` and `jobs` row gives a fresh object for one job,
so identity told a program nothing and `$listed->id() == $pushed` was a trap. A `Uri` stays off
the list because its value has more than one normal form. The cost is one integer and two short
strings per `==` of two different `Id`s. `rule:expressions/object-identity-equality` states it.

**`Core\Queue::jobs` throws for the whole list on one unreadable row** (stage 2). It is struck as
a stated bound in `queue.rs`'s module doc. Every row the runtime writes reads, so a text `id` or a
non-integer `attempts` is a table changed by hand. Skipping the row would return a list that
leaves a job out, a wrong answer to a program that counts, cancels or retries what it lists, and
correctness outranks one listing's availability. The `IOError` names the queue, the table and the
column, as `status` does. `queue-jobs-throws-for-a-row-it-cannot-read.nvst` pins it.

**The vendored `fancy-regex` tests run from a lockfile of their own** (stage 3). The record's plan,
dev-dependencies resolved from the root, cannot work: cargo resolves dev-dependencies for
workspace members only, and the root lockfile did not change when they were added. So
`vendor/fancy-regex/Cargo.lock` pins them, `ci.ts`'s `VENDORED_LOCKFILE_DIRS` audits it for
advisories and never lints upstream's code, and the build goes to `target/vendored`. The cost
is one more lockfile and one cold build of a small crate per CI run, on one leg.

**A watch event for a file nobody wrote queues no index turn** (stage 3). FSEvents reports writes
made just before the watch started, so a loaded macOS runner marked every file of a fresh tree.
`SymbolIndex::unchanged_on_disk` now reads and hashes a disk-built record whose stamp matches or is
unset, as it did a buffer's. A moved stamp still means changed, with no read. The cost is one more
read of a really changed file only when it was written within `SETTLE` (2 s) of its last read. A
spurious event no longer checks the whole tree again, which the old code did twice.

**Two records left for a goal of their own** (stage 3). `Core\Test::sentCli` is a new `Core` API
with its feature proofs, so `process-answers` owns it. The DAP hang waits on a Windows CI report,
and only a full gate pushes. `open-gaps` is no longer the chain's last goal, so it pushes nothing,
and the record moved to `process-answers`, whose gate reads that run.

## Stages

### 1. the secret, the memory ceiling and the mail limits hold

- [x] `data/gaps/nvs-ssh/the-ssh-shared-secret-is-not-cleared-on-drop.json`: `Secret` clears its
  buffer on drop as `ClearedKey` does, with a test.
  - [x] `Cleared` wipes the whole capacity on drop; `K`, the raw agreed secret and the exchange
    hash's input are each one, written at their final size.
  - [x] `kex::tests` pins the wipe and the no-growth writes; the record is deleted.
- [x] `data/gaps/nvs-db/sqlite-memory-is-outside-a-request-ceiling.json`: SQLite's allocations are
  charged to the request, or the module states the bound `cap_length` gives.
  - [x] Count first: `tests/sqlite_sort_memory.rs` shows a sort, a `GROUP BY` and a `DISTINCT`
    over three times an 8 MB `hard_heap_limit` complete under it; the decision is recorded.
  - [x] `cap_length` calls `cap_pages`, which sets a private main database's `max_page_count`
    to the headroom's pages, with a test that an insert past the headroom fails as an overrun.
  - [x] A `# What SQLite allocates` section in `sqlite.rs`'s module doc states the bound and
    names the test; the record is deleted.
- [x] `data/gaps/nvs-host/queue-workers-that-send-mail-are-not-counted.json`: the mail connection
  limit counts queue worker cores that send mail.
  - [x] `worker::task_cores_bound` counts every core that may run a task, before any starts,
    pinned by `worker::tests::a_process_that_serves_nothing_counts_every_core_it_may_start`.
  - [x] The send's `keep` reads it, and a send with no limit always keeps; the record is deleted.
- [x] `data/gaps/nvs-stdlib/a-send-with-no-host-does-not-wait.json`: a send with no runtime host
  waits, or every path that sends has a host, with a test for each.
  - [x] `wait_until` sleeps a thread with no host, in `take_slots` and `connection_for`.
  - [x] `mail::tests` pins the window wait, the connection wait and a pause with no
    `[cache.shared]`; the record is deleted.

### 2. the compiler, the queue and Retry-After give the right result

- [x] `data/gaps/nvs-hir/a-glob-folder-named-core-gets-the-core-prefix.json`: a folder named `Core`
  under a glob with no `prefix` gives `E0327`.
  - [x] `autoload.rs`'s `without_core` reports it at the build and drops it from `matched`.
  - [x] `an-autoload-glob-matching-a-core-folder-does-not-compile.nvst` pins it; the record is deleted.
- [x] `data/gaps/nvs-types/w1040-does-not-warn-for-a-constant.json`: `W1040` reads a constant's
  folded value.
  - [x] `case_options.rs`'s `written_text` reads a class constant through `reasons::folded_str`.
  - [x] `w1040_reads_a_class_constants_folded_value` pins `==` and `contains`; the record is deleted.
- [x] `data/gaps/nvs-stdlib/two-queue-ids-for-one-job-are-not-equal.json` and
  `data/gaps/nvs-stdlib/one-unreadable-row-fails-the-whole-job-list.json`: decide each, then build it.
  - [x] `Id` equality decided and built: `registry::value_slots`, `queue::ID_VALUE_SLOTS`, the rule,
    `queue-two-ids-of-one-job-are-equal.nvst`; that record is deleted.
  - [x] `jobs` and an unreadable row: the whole list throws, struck as a stated bound in
    `queue.rs`'s module doc, pinned by `queue-jobs-throws-for-a-row-it-cannot-read.nvst`; that
    record is deleted.
- [x] `data/gaps/nvs-stdlib/retry-after-reads-two-date-forms-and-the-real-clock.json`: all three date
  forms, against the test's clock. Then `Core\Http`'s perf is recorded.
  - [x] `transport::http_date` reads the RFC 850 and asctime forms; the two-digit year is read
    against `now`; `retry_after_reads_all_three_date_forms_at_a_fixed_now` pins it.
  - [x] `retryAfter` counts from `time::wall_clock`;
    `http-response-retry-after-reads-three-date-forms-at-the-test-clock.nvst` pins it, and the
    record is deleted.
  - [x] `bun nv proofs --goal open-gaps --record-perf` recorded the stale figures.

### 3. every unproven path has a test that runs it

- [x] `data/gaps/nvs-cli/a-dap-launch-of-a-broken-program-can-hang-on-windows.json`: the test's
  waits are bounded, so a hang reports, and the lost event is found.
  - [x] every wait of `dap.rs`'s `Client` is bounded by `HANG` and fails with the transcript
  - [x] a reproduction under load was tried: 240 green runs, six copies at once
  - [x] the record moved to `process-answers`, whose full gate pushes the bounded waits and reads
    the Windows legs' `HANG:` report (standing decision below)
- [x] `data/gaps/nvs-lsp/opening-a-settled-file-can-resolve-more-than-counted.json`: reproduced,
  then fixed in the server.
  - [x] reproduced by forcing the order: a watch event for every unchanged file, right before the
    open, gives the CI figure `resolved=9` against 6
  - [x] `SymbolIndex::unchanged_on_disk` hashes a disk-built record whose stamp matches or is unset
  - [x] `a_watch_event_for_files_nobody_wrote_queues_no_index_work` pins it, red before the fix
  - [x] the record is deleted
- [x] `data/gaps/nvs-stdlib/the-vendored-regex-tests-run-nowhere.json`: the vendored tests run in CI.
  - [x] the dev-dependencies resolve, and the 377 tests pass over the patched copy
  - [x] `ci.yml`'s `test` job and `bun nv deep`'s `test-vendored` step run them
  - [x] the new lockfile is audited, and `bun nv disk` judges its target directory
  - [x] the record is deleted
- [x] `data/gaps/nvs-stdlib/the-sql-server-requeue-is-unproven.json`: the SQL Server leg runs it.
  - [x] two cases in `crates/nvs-stdlib/tests/queue.rs` retry a dead job through `queue::requeued`
  - [x] CI's `five-driver matrix` job runs them, since the `queue` suite is in `db-matrix.ts`'s `SUITES`
  - [x] the record is deleted
- [x] `data/gaps/nvs-stdlib/a-test-cannot-read-the-commands-a-program-ran.json`: built as
  `Core\Test::sentCli` with its feature proofs, or moved to a goal of its own.
  - [x] moved to `process-answers`, next on the chain: a new `Core` API with its proofs is a goal's work

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 3 are done, and no gap record names this goal (`bun nv owners --closes open-gaps`).
Stage 3 fixed the LSP record in `crates/nvs-lsp/src/index.rs` (`unchanged_on_disk`), pinned by
`walk.rs`'s `a_watch_event_for_files_nobody_wrote_queues_no_index_work`, and deleted it. It moved
the `sentCli` record and the DAP hang record to the new goal `process-answers`, next on the
chain, and added that goal to the public roadmap (`website/src/data/roadmap.json`, `README.md`).

The two SQL Server cases in `crates/nvs-stdlib/tests/queue.rs`
(`a_retried_dead_job_*_on_sql_server`) **have run against no server yet**. CI's `five-driver
matrix` job is their first run.

The acceptance sweep's nightly reds (run 49004866603, on `a786f45b5d`) are stale. The newer
push run 49065972455 is red on macOS alone.

**CI is not green on macOS** (push run 49065972455 on `16f76a36ba`; the sweep's other nightly
reds are gone). Five live-heap tests are red there alone: `zero_growth.rs:542` (256 bytes),
`zero_growth.rs:409`'s two, `cold_memory.rs:1170` and `lsp_zero_growth.rs:388`. The lead,
unconfirmed, is a std `Mutex` or `Condvar` that macOS boxes on first lock (64 bytes each),
first locked by a request, likely in the accept-share commits (`crates/nvs-server/src/share.rs`).
`reactor.rs:524` and `cpuclock.rs:227-237` name the class. A CI run with the `blocks` feature
and `NVS_BLOCKS_DIR` finds it, as `28545d66c2` did. This is `release-green`'s CI work.

### Next

Stage 4, the gate. This goal is not the chain's last, so it only closes: `cargo build`,
`cargo clippy --all-targets -- -D warnings`, this goal's tests by name, and
`bun nv close --goal open-gaps`, each red fixed. The tests it wrote:
`walk.rs`'s `a_watch_event_for_files_nobody_wrote_queues_no_index_work`, `queue.rs`'s two
`a_retried_dead_job_*_on_sql_server` (they skip without a server), `transport`'s
`retry_after_reads_all_three_date_forms_at_a_fixed_now`, and the two `.nvst` cases under stage 2.

Tests that may go red at the gate: any LSP test that touches a file without changing its text
and expects its owner to be checked again, since such an event now queues nothing, and any
that counts the reads of `revalidate`. a `Core\Queue\Id` layout or slot-count test, since `Id` lost
its added slot, and any test that expected two `Id`s of one job to differ under `==`. Any test
that read `job_status`'s old "has a `attempts`" message, or expected `retryAfter` of an RFC 850
or asctime date to be `null`. The two new SQL Server queue cases on the `five-driver matrix`
job, which have run against no server yet. The five macOS tests above stay red on CI until
their cause is found.

### Backlog
