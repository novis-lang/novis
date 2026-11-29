---
looper: 1
title: "the debug viewer shows everything Novis records about a program"
summary: "Reached when the debug viewer is the one place a developer opens for everything Novis records about their program: every Core\\Debug dump, profile and trace is listed with its call site and grouped by site, and the rail's count reads one counting endpoint; the server's own log lines (start, reload, compile errors and warnings, keys not applied, components that did not load, a queue schema behind, a lease warning, a scheduler that stopped) reach the spool without nvs debug --tail; every refused request names its cause and the request list filters by it; nvs test and nvs run record each test's result, its failure message and the run's output, and the run page draws them with the profiles, copies and coverage a run records; the scheduler's armed entries, their next runs and the entries that did not start, and each queue's pending, due, failed and dead-letter jobs have a page; outbound calls have a page by target and outcome, and search finds them; LDAP, IMAP, file transfer, Redis, database transactions, migrations and schema applies emit trace events; WebSocket and server-sent event connections record their lifecycle and a bounded sample of frames; panics, limit hits and TLS failures are events with a cause; copies and coverage have views across requests; a production record keeps no dumped value, a recorded body that may hold a password is replaced and marked, every sign-in to the viewer is logged, and [debug] mode has its reference page; the demo writes every new kind, and the rules, the feature proofs and the website say so."
context: [crates/nvs-runtime/src/spool.rs, crates/nvs-cli/src/debug/ingest.rs, crates/nvs-cli/src/debug/index.rs, crates/nvs-cli/examples/debug_demo.rs, docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md]
stages:
  - id: 1
    title: "every Core\\Debug profile and trace is recorded with its call site, and the API lists and counts them"
    status: done
    context: [crates/nvs-stdlib/src/debug.rs, crates/nvs-cli/src/debug/calls.rs, crates/nvs-cli/tests/debug_api.rs]
  - id: 2
    title: the Debug page lists traces, groups every kind by site, and its count reads the counting endpoint
    status: done
    context: [viewer/src/views/debug.tsx, viewer/src/views/health.tsx, viewer/src/api.ts, viewer/test/runs.browser.test.ts]
  - id: 3
    title: the server's own log lines reach the spool and the Logs page without nvs debug --tail
    status: done
    context: [crates/nvs-cli/src/serve.rs, crates/nvs-cli/src/reload.rs, crates/nvs-cli/src/debug/tail.rs, viewer/src/views/log.tsx]
  - id: 4
    title: every refused request names its cause, and the request list and search filter by it
    status: done
    context: [crates/nvs-server/src/spooled.rs, crates/nvs-server/src/serve.rs, viewer/src/views/requests.tsx, crates/nvs-cli/src/debug/search.rs]
  - id: 5
    title: nvs test records each test's result, and nvs test and nvs run record their output
    status: done
    context: [crates/nvs-cli/src/runner.rs, docs/rules/testing/a-run-is-recorded-like-a-request.md, crates/nvs-cli/src/debug/runs.rs]
  - id: 6
    title: the run page draws a run's tests, output, profiles, copies and coverage
    status: done
    context: [viewer/src/views/run.tsx, viewer/src/api.ts, crates/nvs-cli/src/debug/runs.rs]
  - id: 7
    title: the scheduler's entries and each queue's jobs have a page
    status: done
    context: [crates/nvs-cli/src/serve.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-cli/src/queue.rs]
  - id: 8
    title: outbound calls have a page by target and outcome, and the stream and search show them
    status: done
    context: [crates/nvs-cli/src/debug/summary.rs, crates/nvs-cli/src/debug/search.rs, viewer/src/views/statements.tsx, docs/rules/observability/trace-events-carry-a-kind.md]
  - id: 9
    title: "LDAP, IMAP and file transfer calls emit trace events"
    status: done
    context: [crates/nvs-runtime/src/ctx/trace.rs, crates/nvs-stdlib/src/ldap/mod.rs, crates/nvs-stdlib/src/imap/mod.rs, crates/nvs-stdlib/src/file_transfer/mod.rs]
  - id: 10
    title: "Redis, database transactions, migrations and schema applies emit trace events"
    status: done
    context: [crates/nvs-runtime/src/ctx/trace.rs, crates/nvs-stdlib/src/cache/redis.rs]
  - id: 11
    title: WebSocket and server-sent event connections record their lifecycle and a bounded sample of frames
    status: done
    context: [crates/nvs-host/src/isolate.rs, docs/rules/concurrency/a-connection-is-a-root-isolate.md, crates/nvs-stdlib/src/sse.rs]
  - id: 12
    title: panics, limit hits and TLS failures are recorded as events with a cause
    status: done
    context: [crates/nvs-server/src/spooled.rs, crates/nvs-stdlib/src/tls_fix.rs]
  - id: 13
    title: copies and coverage have views across requests
    status: done
    context: [viewer/src/views/coverage.tsx, crates/nvs-cli/src/debug/summary.rs]
  - id: 14
    title: "a record on a server keeps no secret: no dumped value in production, credential fields replaced, every viewer sign-in logged"
    status: done
    context: [docs/examples/config/debug-store/about.md, docs/rules/testing/a-recorded-request-keeps-its-input-with-credentials-replaced.md, docs/rules/testing/the-viewer-is-framed-only-by-the-editor-under-a-token-path.md, crates/nvs-cli/src/debug/secure.rs]
  - id: 15
    title: "the feature proofs of every feature the goal reached, and [debug] mode's reference page"
    status: open
    context: [docs/agent/testing.md, docs/agent/prose.md, docs/rules/testing/debug-mode-directive.md]
  - id: 16
    title: the help, the reference and the website say what the viewer shows
    status: open
    context: [docs/agent/prose.md, website/src/data/changes.json, website/src/content/docs/tools/debug-viewer/index.mdx]
  - id: 17
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: debug-calls
    stage: 1
    name: "a profile and a trace carry their call site through the spool, the index and GET /api/debug, By site groups all three kinds, and the counting endpoint counts them"
    run: [cargo, test, --test, debug_api, debug_calls]
    timeout: 1800
  - id: server-log
    stage: 3
    name: "a reload's outcome, a key not applied and a start-up warning reach the index as server log rows with no request"
    run: [cargo, test, server_log_reaches_the_spool]
    timeout: 1800
  - id: refusal-cause
    stage: 4
    name: "each refused request is recorded with its cause, and the list filters by it"
    run: [cargo, test, refusal_cause]
    timeout: 1800
  - id: test-results
    stage: 5
    name: "nvs test records each test's result and failure message under its run, and a run's output is kept within its bound"
    run: [cargo, test, test_results_recorded]
    timeout: 1800
  - id: schedule-state
    stage: 7
    name: "the schedule and queue records list every entry and every queue, with the entries that did not start and their reasons"
    run: [cargo, test, schedule_state]
    timeout: 1800
  - id: client-events
    stage: 10
    name: "every client stages 9 and 10 name emits one trace event per call, with its target and outcome"
    run: [cargo, test, --lib, client_trace_event]
    timeout: 1800
  - id: connections
    stage: 11
    name: "a WebSocket and a server-sent event connection record their open, close and cause, and the frame sample stops at its bound"
    run: [cargo, test, connection_record]
    timeout: 1800
  - id: production-record
    stage: 14
    name: "a production record keeps no dumped value, a credential field of a recorded body is replaced and marked, and a viewer sign-in is logged"
    run: [cargo, test, production_record_keeps_no_secret]
    timeout: 1800
  - id: proofs
    stage: 15
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, viewer-sees-everything]
    timeout: 600
  - id: close
    stage: 17
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, viewer-sees-everything]
    timeout: 900
---

# the debug viewer shows everything Novis records about a program

## Why

The user's words: "The viewer will be the only and main place a dev will open all novis related
stuff." Everything Novis produces for a developer about their program is recorded and easy to find
in the debug viewer (`viewer/`, served by `nvs debug`, API under `crates/nvs-cli/src/debug/`, spool
`crates/nvs-runtime/src/spool.rs`, ingest `crates/nvs-cli/src/debug/ingest.rs`). A thing a developer
sets by hand and then tracks has one place to find it.

**Where it starts.** Commit 3738c0b4ba added the Debug page at `/debug`: *Newest* lists dumps and
profiles live, with filters by kind, site, route and text, and *By site* lists each call site with its
count, which triggers keep in the `debug_sites` table (`crates/nvs-cli/src/debug/index.rs:42`, index
schema 18 at `index.rs:118`). `GET /api/debug` and `GET /api/debug/sites` serve it
(`crates/nvs-cli/src/debug/calls.rs:1`, `viewer/src/views/debug.tsx`), and a stream dump row carries
its value. `bun nv viewer --demo` (`viewer/demo/README.md:1`) serves a demo shop with weeks of every
record kind, and `crates/nvs-cli/examples/debug_demo.rs:438` matches every spool `Record` exhaustively,
so a new record kind fails the build until the demo writes it.

**What is still missing, as the audit found it:**

- **A profile has no call site** (`crates/nvs-runtime/src/spool.rs:977` has only `path`, written at
  `crates/nvs-stdlib/src/debug.rs:683`), so `calls.rs:253`'s `SOURCES` marks it `sited: false` and
  *By site* lists dumps alone. **`Core\Debug::startTrace` writes no spool record at all**
  (`debug.rs:632`). The rail's count reads the newest 100 records of `GET /api/debug` and shows
  `100+` past them (`viewer/src/views/health.tsx:10`).
- **The server's own lines reach only stderr or `[log] target`.** Start-up warnings and errors are
  `eprintln!` (`crates/nvs-cli/src/serve.rs:274`, `:475`, `:575`, `:607`, `:621`), and so are a queue
  schema behind (`serve.rs:1934`), a lease that was not taken (`serve.rs:2074`) and a stopped ticker or
  scheduler (`serve.rs:1599`, `:1733`). A reload's outcome and each key not applied go to `[log]
  target` (`crates/nvs-cli/src/reload.rs:711`, `:908`, `:922`). The viewer sees them only when
  `nvs debug --tail <file>` reads that file (`crates/nvs-cli/src/debug/tail.rs:1`).
- **A refused request records its status and no reason** (`crates/nvs-server/src/spooled.rs:273`).
- **`nvs test` records one run and no test** (`crates/nvs-cli/src/runner.rs:1157`). The failed tests
  go to a file only (`runner.rs:1375`), and a run's output is not kept. The run page has no Coverage
  tab, and its records are events, dumps and logs (`viewer/src/api.ts:426`,
  `viewer/src/views/run.tsx:8`).
- **The scheduler's and the queues' state is not recorded.** An entry that did not start is a stderr
  warning (`serve.rs:2235`, `:2330`), and `nvs queue` only migrates (`crates/nvs-cli/src/queue.rs:1`).
- **Outbound calls have no page**, and search knows the kinds `query`, `request`, `dump`, `log` and
  `exception` only (`crates/nvs-cli/src/debug/search.rs:13`).
- **The trace kinds are ten** (`spool.rs:876`): call, gc, spawn, query, http, cache, session, file,
  mail and queue. LDAP, IMAP, file transfer, Redis outside the cache store, transactions,
  migrations and schema applies emit none.
- **A WebSocket or event-stream connection records nothing after its upgrade**
  (`crates/nvs-host/src/isolate.rs:627`, `rule:concurrency/a-connection-is-a-root-isolate`).
- **A panic, a memory or time limit hit and a TLS failure** show only as a request's status or an
  exception message.
- **Copies and coverage are per request** (`viewer/src/views/coverage.tsx:1`).
- **On a server:** production keeps no headers and no body (`docs/examples/config/debug-store/about.md:12`)
  but keeps every dumped value, a development body keeps a password typed into a form, and the one
  viewer token leaves no record of who opened it. `[debug] mode` has no reference page under
  `docs/examples/config/`, where every other `[debug]` key has one.

## Standing decisions

**The viewer is the one place (the user's call).** Everything Novis records for a developer about
their program reaches the spool and a viewer page. A new record is written under `[debug] store`, as
every record is, and never needs `nvs debug --tail`.

**The ranking of the stages is the user's**, and so are the Debug page's name and shape: *Newest* and
*By site*, with profiles in it. This goal follows `tls-failure-messages` on the chain (the user's
call).

**The rail's count reads a counting endpoint (my call).** `GET /api/debug/count?since=<us>` returns
the exact number of `Core\Debug` records written after a time, with no cap, counted on the
`dumps_at`, `profiles_at` and `traces_at` indexes. A `debug_sites` row counts its site's whole history,
so it cannot count from a time (stage 1 found this). It replaces reading the newest 100 records.
Spends one range of each time index per poll, which grows with the records since the tab opened.

**A profile or a trace with no call site makes no site row (my call, stage 1).** A line an older
build wrote has an empty file. Its record shows `null` for the file and line, as before, and the
`debug_sites` triggers skip it.

**Every new record kind and event kind extends the demo (my call).** The stage that adds it adds the
kind to `debug_demo.rs`'s names and generator and to the demo app under `viewer/demo/app/`, in the
same slice. The exhaustive match fails the build otherwise.

**A trace and a profile name their call site the way a dump does (my call).** `spool::Profile` gains
`file` and `line`. A new record kind `Trace` carries `path`, `file` and `line`, written once when
`startTrace` creates its file. The index gains a `traces` table, and the profiles and traces triggers
keep `debug_sites` as the dumps triggers do. `SOURCES` lists three sources, all `sited: true`.

**The index schema rises by one in each stage that changes a table (my call).** A file with another
schema is a cache miss and is rebuilt from the spool (`index.rs:117`), so no migration code is
written.

**The server's own lines are `Log` records with no request (my call).** `spool::Log` gains an
optional `source`: `start`, `reload`, `compile`, `schedule`, `queue` or `lease`. One function in
`nvs-cli` writes a line to stderr, as today, and the same line to the spool. The Logs page gets a
*Server* filter. A line written before the spool opens waits in a buffer of at most 256 lines, and
the buffer is written when the spool opens or dropped with a count when `[debug] store` is off.

**A refusal cause is one field on the `Request` record (my call).** `refused` is one of `csrf`,
`origin`, `body_limit`, `not_found`, `host`, `capacity`, `method`, `malformed` and `capability`.
The door puts the cause it decides on the answer it writes, as a response extension, and the one
place that writes the `request` line reads it. A refusal left on the carrier for a dispatching
program comes back with the program's ending. An uncaught `RuntimeError` whose message
`nvs_runtime::capability::is_denial` knows sets `capability`: a denial has no class of its own. The
`requests` table gains a `refused` column with a partial index, and search gains `refused:<cause>`.
Stage 4 changed the list: `access`, `rate_limit` and `taint` are declined, because no door check
refuses by an access table, `Core\RateLimit`'s `429` is the program's own answer, and taint is a
compile error. `capacity`, `method` and `malformed` are added, because the door does refuse for
them. `rule:testing/a-refused-request-names-its-cause` has it all.

**Test results are a record kind of their own (my call).** `Test` has the run's trace id, the test's
name, class, file, line, outcome (`passed`, `failed`, `skipped`, or `flaky`, because the
runner never reports a retried test as passed; stage 5), duration and failure message, at
most 4 KiB. A run's output is kept as `Body` parts of the run, at most 64 KiB of its newest bytes, in
development only. Spends one line per test and at most 64 KiB per run, where the store is on.

**A run's page draws profiles and copies the way a request's does (my call, stage 6).** The
request page lists profiles and copies under its Timeline and has one Coverage tab, so the run page
does the same, and adds *Tests* and *Output*. A run's tabs show only when the run has what they
draw, because most runs have no tests, output or coverage. `GET /api/run` reads profiles, copies and
coverage by trace id alone, with `api.rs`'s shared functions.

**The schedule and the queues are snapshots (my call).** A `Schedule` record lists each entry with
its schedule, its next run, and whether it armed or why it did not. It is written at start, at each
reload and after each scheduled run. A `Queue` record has each queue's pending, due, failed and
dead-letter counts and its newest 20 dead-letter jobs, each error cut to its first line. The queue
worker writes it at most once a minute, and only when a count changed. Spends one count query per
queue per minute, and nothing where no queue is configured.

**An event names its target and outcome (my call).** Every outbound event kind carries `target` (a
host and port, a block name, or a database) and `outcome` (`ok` or the error's class). The outbound
page reads them, so the kinds stages 9 and 10 add appear on it with no change to the page. The page is
`/outbound`, beside `/queries`.
Stage 8 found both names taken on `spool::Event`: `target` is the editor lens's repeat key (a host
and path, a key), and `outcome` is the flattened outcome fields. So the two fields are
`spool::Outcome::peer` and `spool::Outcome::error`, and every producer fills them through the
`Outcome` it already builds. `peer` is a host and port, a mail block, a cache store (`memory` or
`shared`) or a queue's name. `error` is set by `site::watched_with` on any call that threw, from
`Fault::class_name`, and is absent on a call that returned: that is `ok`. An `http` call that threw
before a reply now files its event too (`traced_failure`). The index keeps both as `events.peer` and
`events.error`, out of the outcome JSON, with the partial index `events_peer`. A stage 9 or 10
kind appears on the page when its outcome sets `peer`.

**The new trace kinds (my call).** `ldap`, `imap`, `file_transfer`, `redis` and `transaction`, and
`migration` for a migration or a schema apply. Each is one event per call. A message read from IMAP
is part of the IMAP call's event. Parsing a `Core\Mail\Message` (`crates/nvs-stdlib/src/mail/receive.rs:1`)
reads bytes already in memory, so it emits no event. Redis events come from the commands a program
sends. The cache store's reads and writes keep the `cache` kind.
Stage 10 found that no `Core` class sends a program's own Redis command but
`Core\RateLimit::consume`, whose step is an `EVAL` on the shared store. So a `redis` event is one
`consume` call, with the peer `shared`. A shared `Core\Cache\Store` call keeps its `cache` event
and a session its `session` event, so no call is counted twice. A `transaction` event is one
`runTransaction` call, every retry inside it, and a `migration` event one `applySafe` or
`applyIncludingRisky` call. Both name the `[db.<name>]` block as the peer
(`db::bind::peer_of`), and a connection with no block has none. `nvs queue migrate` and
`nvs schema apply` run in no recorded request and emit nothing. Spends: one event per call, where
the request is recorded.

**A connection records a bounded sample (my call).** A `Connection` record is written at open and at
close, with the kind (`websocket` or `event_stream`), the route, the duration, the frame counts each
way and the close cause. The first 32 frames each way are kept, each cut to 1 KiB, in development
only. Spends at most 64 KiB per open connection while it is open, and nothing in production.

**Panics, limits and TLS failures are events (my call).** A `fault` event has the cause (`panic`,
`memory_limit`, `cpu_time`, `timeout` or `tls`) and the message. A TLS failure's message is the one
`tls-failure-messages` builds (`crates/nvs-stdlib/src/tls_fix.rs`). This goal records it and writes no
wording of its own.
Stage 12 built it (`crates/nvs-runtime/src/spool/fault.rs`). `fault` is the spool's own
`EventKind`, with no `TraceKind`, and its outcome carries `cause` and `message` (at most 4 KiB).
- A sixth cause, `output_limit`, is added for `[limits] max_output`, which stops a request the same
  way. `max_tasks` and `max_script_depth` are throws a program can catch, so they are not faults.
- A panic is one a member's boundary contained (`abi.rs`'s `contained_panic`), noted in a byte on
  the context (`Ctx::panicked`). `Finished::fault` carries the cause, and the door, `spool::run` and
  `spool::run_in` write the event before their line (`spool::faulted`). A panic at a task's root,
  outside every member, ends with no completion and writes no fault: that is a runtime bug that
  `run_task` already reports.
- A TLS failure is found in `site::file`, the one place every outbound event is filed. A thrown
  message that has `tls_fix`'s opening (`tls_fix::is_failure`) files a `tls` fault beside the
  call's event. A TLS failure in a call that files no event, such as `Core\Db::connect`, is seen
  only as the error the program gets.

**What a record on a server keeps (my call, stage 14).**
- **Production keeps no dumped value.** A dump record keeps its call site, its value's type and its
  size. The value is left out, as headers and bodies already are. A program that needs a value in
  production writes it with `Core\Log`, which the operator controls. Fallback if a check forces a
  value: the type and size alone, never a partial value. An armed capture is the one exception
  (the user's call), and goal `viewer-reaches-servers` builds it after this goal.
- **A credential in a recorded body is replaced and marked.** In development, a form or JSON field
  whose name is `password`, `passwd`, `secret`, `token`, `api_key` or `apikey`, in any case, has its
  value replaced with `[redacted]`, as the four credential headers are
  (`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`). The record lists the
  fields it replaced, and the viewer shows a mark. A plain-text body is kept and marked *not checked*.
  The user asked for a mark. Security comes first, so the value is replaced as well.
- **Every sign-in to the viewer is logged.** Each request that presents the token and sets the
  viewer's cookie writes a `Log` record with source `viewer`, with the time, the address and the user
  agent. The Settings page lists the newest 50.
- **Per-person access is goal `viewer-reaches-servers`'s.** A remote server is reached with a key
  per developer, listed in the server's `[debug.remote] keys` (the user's call). This goal keeps the
  one token file for the local viewer and logs each sign-in with it.

**Copies and coverage across requests are one Code page (my call, stage 13).** `/api/coverage`
was taken by one record's counts, so the sum is `GET /api/coverage/summary`. It names, for each
file, the newest coverage record that has it, and the page reads the text with `GET /api/source?
coverage=<id>`. So `source`'s check is unchanged: the page never names a path of its own choosing,
and the summed view reads no file a request's view could not (security first). Copies and
coverage are both per line of the program, so they are two tabs of one rail item, *Code*
(`/code`, `/code?tab=copies`), not two new rail items. Spends per answer: at most 200 coverage
texts parsed one at a time and one count per line of at most 500 files, or a group over 20,000
copy rows.

**What it costs** (`rule:programs/memory-priority`). Every new record is written only where `[debug]
store` is on, and each is bounded: a call site per profile and trace, one field per refused request,
one line per test, 64 KiB of output per run, one snapshot per schedule change and per queue minute,
one event per client call, 64 KiB per open connection in development, and one event per fault.
Nothing grows with traffic past the spool's cap and the index's `index_max`.

**The schedule snapshot is read from the configuration and arm's notes (my call, stage 7).**
`crates/nvs-cli/src/schedule_snapshot.rs` lists every `[[schedule]]` entry as `nvs_server::arm`
names it. An entry arm did not return is not armed, and the arm note that quotes its name is the
reason. The next minute is asked of the same `Cron::next_after`, from the clock, when the line is
written. So the ticker in `nvs-server` needs no hook. A fire's outcome comes from `Fires::ran` and
from `Scheduled::not_started`. Stage 7 runs over two sessions: the first landed the kinds, the
scheduler, the index, the API and the demo, and the second writes the queue snapshot and the page.
The rule is `designed` until the page lands.

**A client call is filed with no call site, and its peer is read after the call (my call, stage
9).** `crate::site::outbound` (`crates/nvs-stdlib/src/site.rs`) runs the call and, only when the
request is recorded, reads the peer from the call's result or the request's connection. An
`ldap`, `imap` or `file_transfer` event names the member and the block, or the address a
`Core\Ldap::open` connection dialled, as a `mail` event does. A site would add an argument to
about thirty members on `RECORDED_SITE_MEMBERS`, and the editor's lens reads none of these kinds by
line. A `list` or `walk` files its event for its first listing, and an `Ldap\Entries` loop for its
first page, so a large directory cannot fill the request's event ceiling. A failed argument check
in a file transfer member is a failed event too, because the event wraps the member's whole body.
Spends: one event per call, where the request is recorded.

**The demo app makes no LDAP, IMAP or file transfer call (my call, stage 9).** It has no
directory server, mailbox or partner server, and a call to a block it cannot reach would fail every
request of that route. The demo's history writes the events at the app's login and report, as it
already writes the rates call the report never makes.

**Declined, for the rules' Declined lists:**
- **The viewer reading a queue's table directly.** The debug service would need every `[db.<name>]`
  credential. The server writes snapshots instead.
- **Keeping every WebSocket frame.** It grows with traffic and records user data. The sample is bounded.

**Lanes.** Stages 1, 3, 4, 5, 7, 8, 9, 10, 11, 12 and 14 each add to `spool.rs`, `ingest.rs`,
`index.rs` and `debug_demo.rs`, so they run in order. Stage 2 needs stage 1, and stage 6 needs
stage 5. Stages 2, 6 and 13 touch only the viewer and the API, and can run as side goals once the
stage they need is committed. Stage 9's file transfer events wait for `file-transfer` to be reached:
its gate is that `docs/goals/file-transfer.md` no longer exists. Stage 15's proof files are disjoint
and go to writing subagents.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage
that does not close in two sessions writes what holds it in the handoff, and the next session splits
it. **A stage that would record data without a bound per request, or a change that weakens request
isolation, stops and is redesigned before it lands:** the session writes the bound into its standing
decision first. No item is added to a stage after it starts.

## Stages

### 1. every Core\Debug profile and trace is recorded with its call site, and the API lists and counts them

**Split:** none, one session.

- [x] `crates/nvs-runtime/src/spool.rs:977`: `Profile` gains `file` and `line`, and a new `Trace`
  record kind carries `path`, `file` and `line`. `crates/nvs-stdlib/src/debug.rs:683` writes the call
  site, and `debug.rs:632` writes the `Trace` record when its file is created.
- [x] `crates/nvs-cli/src/debug/ingest.rs:1` and `crates/nvs-cli/src/debug/index.rs:289`: the
  `traces` table, `file` and `line` on `profiles`, the profiles and traces triggers that keep
  `debug_sites`, and `SCHEMA` 19 (`index.rs:118`). The index module doc says what each spends.
- [x] `crates/nvs-cli/src/debug/calls.rs:253`: `SOURCES` lists dumps, profiles and traces, all sited.
  `KINDS` (`calls.rs:37`) gains `trace`, and the module doc is rewritten as a whole.
- [x] `GET /api/debug/count?since=<us>`, routed beside `/api/debug` in
  `crates/nvs-cli/src/debug/listen.rs:372`.
- [x] `crates/nvs-cli/examples/debug_demo.rs:438`: the `Trace` kind, and the generator writes profiles
  and traces with call sites. The demo app calls `startTrace`.
- [x] Rust tests in `crates/nvs-cli/tests/debug_api.rs`, each named with `debug_calls`: a profile and
  a trace with their sites, *By site* with all three kinds, and the count. The check `debug-calls`
  runs them.

### 2. the Debug page lists traces, groups every kind by site, and its count reads the counting endpoint

**Split:** none, one session.

- [x] `viewer/src/views/debug.tsx:1`: traces in *Newest* with their file and call site, the kind
  filter's third kind, and *By site* rows for each kind.
- [x] `viewer/src/views/health.tsx:10`: the count reads `GET /api/debug/count`, with no `100+`.
- [x] `viewer/test/debug.browser.test.ts:1`: a browser test in the shape of
  `viewer/test/runs.browser.test.ts`, for *Newest*, its filters and *By site*. It runs once, by name:
  `NV_BROWSER=1 bun test viewer/test/debug.browser.test.ts`.
- [x] `docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md:1`: the Debug
  page's paragraph names traces, the sites of every kind and the count. Then `bun nv rules --render`
  and `bun nv rules --check` are green.

### 3. the server's own log lines reach the spool and the Logs page without nvs debug --tail

**Split:** an `Explore` subagent lists every `eprintln!` in `crates/nvs-cli/src/serve.rs` and
`crates/nvs-cli/src/reload.rs` that a running server prints, as `file.rs:NN` and one line each.

- [x] `crates/nvs-runtime/src/spool.rs:141`: `Log` gains `source`. The ingest writes it to the `logs`
  table, and `SCHEMA` rises by one.
- [x] One function in `nvs-cli` writes a server line to stderr and to the spool, with the 256-line
  buffer for the lines before the spool opens. Every site the subagent listed calls it, among them
  `serve.rs:274`, `:475`, `:575`, `:607`, `:621`, `:1599`, `:1733`, `:1934`, `:2074` and `:2330`.
- [x] `crates/nvs-cli/src/reload.rs:711`, `:347` and `:366`, and `reload.rs:1047`: each reload
  record and each key not applied also goes to the spool, with source `reload`. A compile error or
  warning on a reload or an incremental recompile has source `compile`.
- [x] `viewer/src/views/log.tsx:1`: the *Server* filter, and a server line shows its source where a
  request line shows its request.
- [x] `debug_demo.rs`: server lines of each source.
- [x] Rust tests, each named with `server_log_reaches_the_spool`: a reload's outcome, a key not
  applied and a start-up warning each reach the index with no request. The check `server-log` runs
  them.

### 4. every refused request names its cause, and the request list and search filter by it

**Split:** an `Explore` subagent lists every place in `crates/nvs-server/src/` where the door answers
a request without running its program (CSRF, origin, access, rate limit, body limit, 404, a host it
does not know), as `file.rs:NN` and one line each.

- [x] `crates/nvs-runtime/src/spool.rs:242`: `Request` gains `refused`.
  `crates/nvs-server/src/spooled.rs:273` writes it, from a cause each door site the subagent listed
  passes.
- [x] A program's uncaught capability or taint error sets `capability` or `taint` from its exception
  class. (`capability` from the message; `taint` is declined, see the standing decision.)
- [x] The `requests` table's `refused` column and its index, and `SCHEMA` rises by one.
- [x] `viewer/src/views/requests.tsx:1`: a filter by cause, and a refused row shows its cause.
  `crates/nvs-cli/src/debug/search.rs:13`: the `refused:` field term, with the module doc rewritten.
- [x] `debug_demo.rs`: refused requests of every cause.
- [x] Rust tests, each named with `refusal_cause`, one per cause. The check `refusal-cause` runs them.

### 5. nvs test records each test's result, and nvs test and nvs run record their output

**Split:** none, one session.

- [x] `crates/nvs-runtime/src/spool.rs:131`: the `Test` record kind. `crates/nvs-cli/src/runner.rs:1157`
  writes one per test case under the run's trace id, with the failure message.
- [x] A run's output, in development, as `Body` parts of the run within 64 KiB, for `nvs test` and
  `nvs run`. An `Explore` subagent finds where `nvs run` writes its `Run` record first.
- [x] The ingest's `tests` table and the run's output, and `SCHEMA` rises by one.
  `crates/nvs-cli/src/debug/runs.rs:1`: `GET /api/run` returns them.
- [x] `debug_demo.rs`: test runs with passed, failed and skipped tests, and run output.
- [x] Rust tests, each named with `test_results_recorded`. The check `test-results` runs them.

### 6. the run page draws a run's tests, output, profiles, copies and coverage

**Split:** none, one session.

- [x] `crates/nvs-cli/src/debug/runs.rs:1`: read which of profiles, copies and coverage
  `GET /api/run` returns for a run today, and return the rest the index holds for its trace id.
- [x] `viewer/src/api.ts:426`: `Records` and the run's types gain tests, output, profiles, copies and
  coverage.
- [x] `viewer/src/views/run.tsx:8`: a *Tests* tab with each result and its failure message, an
  *Output* tab, and the *Profiles*, *Copies* and *Coverage* tabs the request page has. The module doc
  is rewritten as a whole.
- [x] `viewer/test/runs.browser.test.ts:1`: a case for the *Tests* tab, run once by name with
  `NV_BROWSER=1`.

### 7. the scheduler's entries and each queue's jobs have a page

**Split:** none, one session.

- [x] `crates/nvs-runtime/src/spool.rs:131`: the `Schedule` and `Queue` record kinds.
  - [x] `Schedule`, `ScheduleEntry`, `ScheduleFire`, `FireOutcome`, `Queue`, `QueueState`, `DeadJob`
  - [x] `server_record`: the server's shared writer buffers any record, not only a log line
  - [x] one of each in `one_of_each`, and the fixture rewritten
- [x] `crates/nvs-cli/src/serve.rs:2235`: the scheduler writes `Schedule` at start, at each reload and
  after each run, with the entries that did not start and why (`serve.rs:2240`, `:2330`).
  - [x] `crates/nvs-cli/src/schedule_snapshot.rs`: `Listed`, read from the configuration and arm's notes
  - [x] `arm_roster` writes it, and `Scheduled::not_started` and `ran` record each fire
- [x] The queue worker writes `Queue` at most once a minute when a count changed. An `Explore`
  subagent finds where the worker polls in `crates/nvs-stdlib/src/queue.rs` first.
  - [x] `SNAPSHOT_*` and `SNAPSHOT_DEAD_*` in each dialect, listed in `texts()`
  - [x] `crates/nvs-cli/src/worker/snapshot.rs`: one count per minute per connection, written when it changed
  - [x] `spool::server_records_open`, so nothing is read where the store is off
- [x] The ingest keeps the newest snapshot of each, `SCHEMA` rises by one, and `GET /api/schedule`
  and `GET /api/queues` serve them, routed in `crates/nvs-cli/src/debug/listen.rs:372`.
  - [x] `snapshots` table, schema 23, an older line changes nothing
  - [x] `crates/nvs-cli/src/debug/snapshots.rs`, routed
- [x] `viewer/src/views/schedule.tsx:1`: one page, `/schedule`, with the entries and their next runs,
  the entries that did not start, and each queue's counts and dead-letter jobs. Its rail entry in
  `viewer/src/app.tsx:43`.
- [x] `debug_demo.rs`: schedule and queue snapshots.
- [x] Rust tests, each named with `schedule_state`. The check `schedule-state` runs them.
  - [x] `schedule_state_lists_every_entry_and_why_one_did_not_start` (`schedule_snapshot.rs`)
  - [x] `schedule_state_reaches_the_api_and_the_newest_snapshot_is_kept` (`debug_api.rs`)
  - [x] `schedule_state_counts_each_queue_and_lists_its_newest_dead_jobs` (`worker/snapshot.rs`)

### 8. outbound calls have a page by target and outcome, and the stream and search show them

**Split:** none, one session.

- [x] `crates/nvs-runtime/src/spool.rs:755`: `Event` gains `target` and `outcome`, and the HTTP, mail,
  cache and queue events fill them. The ingest stores both, and `SCHEMA` rises by one.
- [x] `GET /api/outbound` in `crates/nvs-cli/src/debug/summary.rs:1`, beside `/api/statements`
  (`crates/nvs-cli/src/debug/listen.rs:390`): calls grouped by kind and target, with counts, failures
  and total time.
- [x] `viewer/src/views/outbound.tsx:1`: the page `/outbound`, built the way
  `viewer/src/views/statements.tsx` is, and its rail entry in `viewer/src/app.tsx:43`.
- [x] The stream's event rows show the target and the outcome. `crates/nvs-cli/src/debug/search.rs:13`
  gains `kind:http` and the other outbound kinds, and `target:`.
- [x] `debug_demo.rs`: events with targets and failures.

### 9. LDAP, IMAP and file transfer calls emit trace events

**Gate:** `docs/goals/file-transfer.md` no longer exists. Until then, the file transfer item waits and
the other two go ahead.

**Split:** an `Explore` subagent lists each network call site in `crates/nvs-stdlib/src/ldap/`,
`crates/nvs-stdlib/src/imap/` and `crates/nvs-stdlib/src/file_transfer/`, as `file.rs:NN` and one
line each.

- [x] `crates/nvs-runtime/src/ctx/trace.rs:112` and `spool.rs:876`: the kinds `ldap`, `imap` and
  `file_transfer`, with `target` and `outcome`.
  - [x] `TraceKind`, `EventKind`, the ingester's `kind`, the stream's and search's lists
  - [x] `nvs-server`'s span match: no span, as `mail`
  - [x] the viewer's `EventKind`, `RECORD_KINDS`, the timeline's names and the colours
- [x] `crates/nvs-stdlib/src/ldap/mod.rs:1` and `crates/nvs-stdlib/src/imap/mod.rs:1`: one event per
  call, with the call site (`Ctx::record_site_event`). No site: the standing decision says why.
  - [x] `site::outbound`, the peer read after the call
  - [x] `ldap::traced` around every member that reaches the server, and `connect` and `open`
  - [x] `imap::traced` around every member that reaches the mailbox, and `open`
- [x] `crates/nvs-stdlib/src/file_transfer/mod.rs:1`: one event per call, after the gate holds.
- [x] `debug_demo.rs`'s `EVENTS` (`debug_demo.rs:482`) and the demo app. The app makes no such
  call: the standing decision says why.
- [x] Rust tests, each named with `client_trace_event`.
  - [x] `an_outbound_call_files_one_client_trace_event_and_reads_its_peer_after` (`site.rs`)
  - [x] `an_open_that_is_not_granted_files_one_failed_client_trace_event` (`site.rs`)
- [x] The rules: the kind rule's thirteen kinds, the spool's event row, the search terms

### 10. Redis, database transactions, migrations and schema applies emit trace events

**Split:** an `Explore` subagent lists where a program's Redis command, a transaction's begin and
end, a migration and a schema apply run, as `file.rs:NN` and one line each.

- [x] `crates/nvs-runtime/src/ctx/trace.rs:112` and `spool.rs:876`: the kinds `redis`,
  `transaction` and `migration`.
  - [x] `TraceKind`, `EventKind`, the ingester's `kind`, the stream's and search's lists
  - [x] `nvs-server`'s span match: no span, as `mail`
  - [x] the viewer's kinds, names and colours, and `viewer/dist/` rebuilt
- [x] Each site the subagent listed emits one event per call. `crates/nvs-stdlib/src/cache/redis.rs`'s
  store reads and writes keep `cache`.
  - [x] `Core\RateLimit::consume` files `redis`
  - [x] `runTransaction` files `transaction`, and the two schema applies `migration`
- [x] `debug_demo.rs` and the demo app.
  - [x] a rate limit at login, a transaction around an order, and a schema apply in the cleanup run
  - [x] the demo app's `Store::placeOrder` already runs `runTransaction`
- [x] Rust tests, each named with `client_trace_event`. The check `client-events` runs every test of
  stages 9 and 10.

### 11. WebSocket and server-sent event connections record their lifecycle and a bounded sample of frames

**Split:** none, one session.

- [x] `crates/nvs-runtime/src/spool.rs:131`: the `Connection` record kind.
- [x] `crates/nvs-host/src/isolate.rs:627` and the WebSocket handover beside it: open and close, with
  the cause, and the frame sample in development. The rule
  `docs/rules/concurrency/a-connection-is-a-root-isolate.md:1` states what it spends.
- [x] The ingest, `SCHEMA` rises by one, and the stream and the request page show a connection.
  - [x] the ingest and the `connections` table, `SCHEMA` 25
  - [x] `GET /api/request` lists the request's connections
  - [x] the stream lists `connection` rows
  - [x] the request page draws them
- [x] `debug_demo.rs` and the demo app open both kinds.
  - [x] the demo history writes both kinds and every cause
  - [x] the demo app has a WebSocket route and an event stream route
- [x] Rust tests, each named with `connection_record`: open, close, cause, and the sample stops at 32
  frames. The check `connections` runs them.

### 12. panics, limit hits and TLS failures are recorded as events with a cause

**Gate:** `docs/goals/tls-failure-messages.md` no longer exists.

- [x] `crates/nvs-runtime/src/spool.rs:876`: the `fault` kind with its cause.
- [x] Where a request's isolate panics or stops at its memory or time limit, the event is written. An
  `Explore` subagent lists those sites first.
- [x] Each TLS failure writes the event with `tls_fix`'s message.
- [x] *Errors* (`viewer/src/views/exceptions.tsx:1`) lists faults beside exceptions.
  - [x] `GET /api/faults` in `crates/nvs-cli/src/debug/summary.rs`, newest first, with `cause=`
    and `before=`, each row's request or run.
  - [x] A *Faults* tab on the Errors page beside the groups.
  - [x] A Rust test in `debug_api.rs` that writes `viewer/test/fixtures/faults.json`.
- [x] `debug_demo.rs` and the demo app.

### 13. copies and coverage have views across requests

- [x] `crates/nvs-cli/src/debug/summary.rs:1`: `GET /api/copies` (copy sites over every recorded
  request, the most copies first, on the `copies_site` index) and `GET /api/coverage` (each file's
  lines summed over the recorded requests).
  - [x] `GET /api/copies` over the newest 20,000 copy rows, at most 200 sites
  - [x] `GET /api/coverage/summary` (`/api/coverage` is one record's) over the newest 200 records
  - [x] `copies_and_coverage_are_summed_over_every_recorded_request` writes both fixtures
- [x] `viewer/src/views/coverage.tsx:1`: the coverage view reads the summed counts when no request is
  named, and a copies view lists the sites.
  - [x] `Coverage` with no `coverage` sums, and reads each file through its newest record
  - [x] `viewer/src/views/code.tsx`: the Code page, with *Coverage* and *Copies* tabs
  - [x] the rail, the router, the viewer rule and `viewer/dist/`

### 14. a record on a server keeps no secret: no dumped value in production, credential fields replaced, every viewer sign-in logged

**Split:** none, one session.

- [x] The `Dump` record (`spool.rs:139`): in production it keeps the site, the type and the size. An
  `Explore` subagent finds where `Core\Debug::dump` builds it in `crates/nvs-stdlib/src/debug.rs` first.
- [x] `crates/nvs-server/src/spooled.rs:1`: the credential fields of a recorded form or JSON body are
  replaced, the record lists them, and a plain-text body is marked. The viewer's request page shows
  the mark.
- [x] `crates/nvs-cli/src/debug/secure.rs:1`: each sign-in with the token writes its `Log` record, and
  the Settings page (`viewer/src/views/settings.tsx:1`) lists the newest 50.
- [x] `docs/rules/testing/a-recorded-request-keeps-its-input-with-credentials-replaced.md:1` and
  `docs/rules/testing/the-viewer-is-framed-only-by-the-editor-under-a-token-path.md:1`: what this stage
  decided. `docs/examples/config/debug-store/about.md:12`
  says a production record keeps no dumped value.
- [x] Rust tests, each named with `production_record_keeps_no_secret`. The check `production-record`
  runs them.

### 15. the feature proofs of every feature the goal reached, and [debug] mode's reference page

**Split:** one writing subagent per feature `bun nv proofs --owed --goal viewer-sees-everything`
names, side by side, and none of them builds. Each gets § *Text an end user reads* in AGENTS.md and
the feature's current proofs. The session builds and runs `bun nv proofs --comments` over every new
or changed `.nvs` once they all end.

- [ ] `docs/examples/config/debug-mode/about.md:1`: `[debug] mode`'s reference page, with its examples,
  in the shape of `docs/examples/config/debug-store/`.
- [ ] `Core\Debug::startProfile` and `Core\Debug::startTrace`: each `about.md` says the viewer lists
  the file under its call site.
- [ ] `bun nv proofs --owed --goal viewer-sees-everything` names nothing, and the check `proofs` is
  green. Each feature it names is paid here, new or changed, listed above or not.

### 16. the help, the reference and the website say what the viewer shows

- [ ] `website/src/content/docs/tools/debug-viewer/index.mdx:1`: a section for each page this goal
  added or changed: Debug, Logs, Requests, Runs, Schedule, Outbound, Errors and the views across
  requests, and what a production record keeps. Reread and stamped (`bun nv site --stamp`).
- [ ] `website/src/content/docs/tools/profiler/index.mdx:1` and
  `website/src/content/docs/syntax/errors/assert-and-dump.mdx:1` say the viewer lists profiles, traces
  and dumps by call site. Reread and stamped.
- [ ] `docs/reference/tools/20-config.md`: `[debug] mode` links to its new reference page.
- [ ] `website/src/data/changes.json`: a `changed` entry for `nvs debug` for each stage that changed a
  page, a `changed` entry for `Core\Debug::startProfile` and `Core\Debug::startTrace`, a `changed`
  entry for `nvs test`, and a `changed` entry for what a production record keeps.
- [ ] `bun nv site --check stale` and `changes` are green.

### 17. the goal is verified once, and every failure is fixed

- [ ] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, over every page,
  `about.md` and help text this goal changed, and `bun nv site --check review` is green.
- [ ] `bun nv viewer --demo --no-open` serves every new record and event kind, and each new page
  shows rows.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 14 are done. Stage 14 landed in one session, in four commits.
- A production dump (`Ctx::spool_dump`, `crates/nvs-runtime/src/ctx/output.rs`) writes
  `withheld: true` and a tree of one `$withheld` node from `spool::withheld_tree`: each value's
  type and size, no value. `viewer/src/preview.ts` (`withheld`) and `value-tree.tsx` draw it.
- `crates/nvs-runtime/src/spool/credentials.rs` finds credential fields in a JSON, URL-encoded or
  multipart request body by token scan. `Recorder::check_credentials` (called from
  `spooled::read_into` with the `Content-Type`) and `Recorder::replace_credentials` replace them in
  `finish`. `Body` gained `replaced` and `unchecked`; the index's `inputs` gained `body_replaced`
  and `body_unchecked` (schema 27); `GET /api/request` returns both; `request/body.tsx` shows the mark.
- `LogSource::Viewer`. `secure::signed_in` logs each `?token=` sign-in from `Site::admit`, and
  `secure::open_sign_in_log` opens the server log in `nvs debug`. `GET /api/sign-ins` lists the
  newest 50, and the Settings page's *Sign-ins* part draws them. The demo writes a sign-in a day, a
  replaced login body and one unchecked ping (`body:replaced`, `body:unchecked`, `server:viewer`).
- Both rules and `docs/examples/config/debug-store/about.md` say all of it.
- `cargo test production_record_keeps_no_secret` (four tests), the build, clippy, rustfmt, tsc,
  `curl.test.ts`, `api.test.ts` and `rules --check` are green. Run 46138941811's failures were all
  fixed on `main` already, and its Miri job was cancelled, not failed.

### Next

Stage 15, the feature proofs (`**Split:**` one writing subagent per feature). Start with
`bun nv proofs --owed --goal viewer-sees-everything`, then `[debug] mode`'s reference page under
`docs/examples/config/debug-mode/`. The Backlog lists what stages 8 to 14 left owed.

Tests that may go red at the full gate, from stage 14: any test that opens `index.sqlite` with
schema 26 rebuilds it. A test that records a request body through `Recorder` with no
`Content-Type`, or of a type that is not JSON or a form, now sees `"unchecked": true`, and one with
a `password`, `token` or `secret` field sees it replaced. A test that dumps on a production request
now sees a `$withheld` tree. A test that lists `LogSource::ALL` or the Logs page's *Server* choices
now sees `viewer`. A browser test that stubs the Settings page's API now meets a fetch of
`/api/sign-ins`. A test that runs `listen::start` in a process that also writes server lines now
has the server log open. The demo's history gained a sign-in line a day, so a test that counts its
server lines moves.

Tests that may go red at the full gate: a browser test that counts the rail's items, or reads the
item after Outbound, now meets *Code*. Tests that may go red at the full gate: a test that opens `index.sqlite` with schema 25 rebuilds it.
A browser test that reads the Errors page's heading or its first list now meets the tabs and the
`Errors` heading above the list, and the list's section label is `Errors`, not `Exceptions`. A
stream or filter test that lists every record kind now sees `fault`. A test that counts the events of a failed request, a
request stopped by a limit, or a client call that failed on TLS now sees one `fault` event more.
The demo report draws one more random number, so every later draw moves again. The request fixture `viewer/test/fixtures/request.json`
gained `"connections": []` by hand, and the `debug_api.rs` test that writes it should write the
same bytes. A stream test that counts every row of a spool with a connection line now sees it.
The demo history's draws moved again: the connection's kind and cause no longer draw.
A `crates/nvs-server` test that counts every spool line of
a WebSocket or event stream request now sees two `connection` lines. Any test that opens
`index.sqlite` with schema 24 rebuilds it. Also the `texts()` property tests in
`crates/nvs-stdlib/src/queue.rs` (`the_mysql_statements_spell_nothing_only_postgresql_has`,
`no_sqlite_statement_binds_another_dialects_placeholder`) and `crates/nvs-stdlib/tests/queue.rs`
(`every_statement_the_queue_sends_has_a_sql_server_text`, `queue_runs_on_every_driver`, and any
server-matrix case that sends every text) now meet the two snapshot statements, which were checked
against them by reading only. `one-of-each.spool` gained a `schedule` and a `queue` line
in stage 7, and its `dropped` line is now seq 17. A test that counts its lines or rows needs them. `the_runs_list_pages_and_filters_and_a_run_opens_to_its_records_and_its_exception`
in `debug_api.rs` writes `run.json` and `runs.json`, which gained `output`, `tests`, `counts`,
`cut.tests`, `profiles`, `copies`, `coverage`, `cut.profiles` and `cut.copies` by hand. `one-of-each.spool` now has a `test` line too. `viewer/test/fixtures/requests.json`, `request.json`,
`exception.json` and `search.json` gained `"refused": null` on each request row by hand. The
`debug_api.rs` tests that write them should write the same bytes. `crates/nvs-cli/tests/debug_ingest.rs`
and `debug_viewer.rs` read `fixtures/debug/one-of-each.spool`, which gained a `profile` and a
`trace` line in stage 1. A test that counts the fixture's rows or lines needs the two new ones.
`viewer/test/fixtures/stream.json` gained `"origin": null` on each record by hand.
Stage 8 changed no committed fixture by hand. A test that compares a whole event's outcome JSON, or
counts the events a demo request writes, may meet the new `peer` and `error`: the demo's rates call
draws one more random number, so every later draw in the demo's history moves. A test of a failed
`Core\Http\Client` call that counted no `http` event now sees one. The `/api/outbound` route has no
browser test yet.
Stage 9's and stage 10's demo draws more random numbers at login, in the report, and in the
cleanup run, so every later draw in the demo's history moves again. A test that counts the
`ldap`, `imap` or `file_transfer` member events of a recorded request now sees one per call, and a
failed argument check in a file transfer member files a failed event. A test of
`Core\RateLimit::consume`, `runTransaction` or a schema apply on a recorded request now sees one
event per call, a refused one included.

### Backlog

- Run 46212908933 (`2d3b8043d1`) failed for five causes. The chain's full gate fixes each one
  that `HEAD` still has:
  - `crates/nvs-stdlib/tests/file_scan.rs:559`: the two memory-limit tests of line and walk
    reading get `FATAL` (2) where a catchable throw is expected, on every runner and ASAN.
  - `crates/nvs-cli/tests/file_transfer_interop.rs:128` uses `eprintln!`, and lines 364 and 374
    are unreachable `pub` items, so clippy fails `lint` and `extension sandbox probes`.
  - `tests/hostile/core/FileTransfer-Entry/isLink/01-links-that-loop-or-leave.nvs` names
    `C:\Windows\System32\cmd.exe`, so it does not compile on Linux or macOS.
  - Miri times out at 300 s on the nested-message tests in `mail::receive::smime` and
    `mail::receive::outlook`.

- `proofs --owed` will name `Core\RateLimit::consume`, `runTransaction`, `applySafe` and
  `applyIncludingRisky`, which stage 10 wrapped. Stage 15 pays them.
- `proofs --owed` will name the `Core\Ldap`, `Core\Imap` and `Core\FileTransfer` members stage 9
  wrapped, and `site.rs`. Stage 15 pays them.
- The Outbound page has no row of an `ldap`, `imap` or `file_transfer` event in a fixture. Stage 15
  or 17 may add one to `one-of-each.spool` with the `http` line's `peer`.
- `proofs --owed` was not run. `crates/nvs-stdlib/src/debug.rs` changed `startProfile` and
  `startTrace`, and `crates/nvs-stdlib/src/queue.rs` gained the snapshot statements and
  `last_error`, so stage 15 pays what they owe.
- `the_debug_page_lists_every_dump_and_profile_and_counts_each_site` in
  `crates/nvs-cli/tests/debug_api.rs` writes `viewer/test/fixtures/debug.json` from a spool with no
  trace and a profile with no site. Stage 15 or 17 may add a sited profile and a trace to that spool.
  The new browser test then reads them from the fixture and drops its own.
- The Logs page's *Server* select and the request list's *Refused* chip have no browser test.
  Stage 16 or 17 may add them to `viewer/test/`, with a server line in the stream fixture and a
  refused row in the requests fixture.
- The viewer rule (`docs/rules/testing/the-viewer-shows-the-stream-and-hands-off-every-artifact.md`)
  does not name the Logs page's *Server* filter or the *Refused* chip yet. Stage 16 writes them with
  the help and the website.
- The Errors page's *Faults* tab has no browser test. Stage 16 or 17 may add one that reads
  `viewer/test/fixtures/faults.json`.
- The request page (`viewer/src/views/request.tsx`) does not show the cause yet, only the list
  does. Stage 16 may add it beside the status.
- The website's viewer pages do not name the run page's *Tests*, *Output* and *Coverage* tabs, or
  the Schedule and Outbound pages, yet. Stage 16 writes them with the help.
- `proofs --owed` will name the HTTP client, mail, cache and queue features stage 8 touched
  (`http.rs`, `mail/mod.rs`, `cache.rs`, `queue.rs`, `site.rs`). Stage 15 pays them.
- `crates/nvs-cli/tests/fixtures/debug/one-of-each.spool` has no event with a `peer`. Stage 15 or
  17 may give its `http` line a `peer` and an `error`, written by the spool module's test.
- `viewer/test/routes.browser.test.ts` does not open `/outbound`. Stage 16 or 17 may add it,
  reading `viewer/test/fixtures/outbound.json`.
