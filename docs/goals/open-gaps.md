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

- [ ] `data/gaps/nvs-cli/a-dap-launch-of-a-broken-program-can-hang-on-windows.json`: the test's
  waits are bounded, so a hang reports, and the lost event is found.
- [ ] `data/gaps/nvs-lsp/opening-a-settled-file-can-resolve-more-than-counted.json`: reproduced with
  `bun nv copies`, then fixed in the server.
- [x] `data/gaps/nvs-stdlib/the-vendored-regex-tests-run-nowhere.json`: the vendored tests run in CI.
  - [x] the dev-dependencies resolve, and the 377 tests pass over the patched copy
  - [x] `ci.yml`'s `test` job and `bun nv deep`'s `test-vendored` step run them
  - [x] the new lockfile is audited, and `bun nv disk` judges its target directory
  - [x] the record is deleted
- [x] `data/gaps/nvs-stdlib/the-sql-server-requeue-is-unproven.json`: the SQL Server leg runs it.
  - [x] two cases in `crates/nvs-stdlib/tests/queue.rs` retry a dead job through `queue::requeued`
  - [x] CI's `five-driver matrix` job runs them, since the `queue` suite is in `db-matrix.ts`'s `SUITES`
  - [x] the record is deleted
- [ ] `data/gaps/nvs-stdlib/a-test-cannot-read-the-commands-a-program-ran.json`: built as
  `Core\Test::sentCli` with its feature proofs, or moved to a goal of its own.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. In stage 3, the vendored regex record is built and deleted: upstream's
377 unit tests pass over the patched `vendor/fancy-regex`, from its own `Cargo.lock` (standing
decision). `ci.yml`'s `test` job runs them on the `linux-x86_64` `conformance 2/2` leg, and
`bun nv deep --only test-vendored` runs them here. The `supply-chain` job and `PRE_PUSH` audit
the lockfile (`ci.ts`, `VENDORED_LOCKFILE_DIRS`), and `bun nv disk` judges `target/vendored`
by it. Four records name this goal.

**CI is not green on macOS.** The sweep's nightly reds (run 49004866603, `a786f45`) are gone at
`16f76a36ba` (push run 49065972455) but for `test / macos-aarch64 (tests)`: five live-heap
tests, all macOS only. `zero_growth.rs:542`
`a_cores_first_request_grows_nothing` (256 bytes, red on macOS since nightly 48852666865 on
`e3a5a4e8`), `zero_growth.rs:409` `a_cancelled_or_limited_request_grows_nothing` (1526) and
`every_reload_kind_grows_nothing` (738), `cold_memory.rs:1170`
`a_long_idle_after_many_programs_leaves_the_rest_of_a_few`, and `lsp_zero_growth.rs:388`
`a_disk_change_grows_nothing` (-80). No fix was guessed: this host cannot run macOS. The best
lead, unconfirmed, is a std `Mutex` or `Condvar` that macOS boxes on its first lock (64 bytes
each, so 256 is four) and that is first locked by a request. `reactor.rs:524` and
`cpuclock.rs:227-237` name the class and its earlier fix. The 12-10 and 12-11 accept-share
commits (`f1d1f6d286`, `3bbcff4aab`, `1afccb9d7a`, `crates/nvs-server/src/share.rs`) are the
likely new site. The way to find it is a CI run with the `blocks` feature and `NVS_BLOCKS_DIR`,
as commit `28545d66c2` did. This is CI work for `release-green`'s loop, not a gap of this goal.

### Next

Stage 3, one record a slice:

1. `data/gaps/nvs-stdlib/the-sql-server-requeue-is-unproven.json` (`queue.rs`,
   `REQUEUE_SQLSERVER`): a case in `crates/nvs-stdlib/tests/queue.rs` beside the MySQL ones,
   run by `bun nv db-matrix`'s SQL Server leg in CI (standing decision: never struck for the
   host alone).
2. `data/gaps/nvs-stdlib/a-test-cannot-read-the-commands-a-program-ran.json`
   (`process.rs`, `crates/nvs-runtime/src/ctx/answers.rs`): likely large; moving it to a goal
   of its own is allowed by its item.
3. The DAP and LSP records, which need `bun nv copies` to reproduce.

Tests that may go red at the gate: a `Core\Queue\Id` layout or slot-count test, since `Id` lost
its added slot, and any test that expected two `Id`s of one job to differ under `==`. Any test
that read `job_status`'s old "has a `attempts`" message, or expected `retryAfter` of an RFC 850
or asctime date to be `null`. The five macOS tests above stay red on CI until their cause is
found.

### Backlog
