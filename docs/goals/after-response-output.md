---
looper: 1
title: echo in after-response work reaches the log on a server
summary: "Reached when echo inside Core\\Task::runAfterResponse work under nvs serve is one log record per registration on the request's trace id, a joined isolate's after-response output reaches its completion, nvs run still prints it to stdout, the echo-always-has-a-sink table has the row, and the examples, about.md and website say so."
context: [crates/nvs-runtime/src/deferred.rs, crates/nvs-host/src/isolate.rs, docs/rules/tooling/echo-always-has-a-sink.md, docs/rules/concurrency/deferred-work-cannot-write-the-response.md]
stages:
  - id: 1
    title: "the rules give after-response output a row"
    status: done
    context: [docs/rules/concurrency/after-response-outlives-the-connection.md, docs/rules/security/isolate-output-is-captured.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "a served request's after-response output is logged, and a joined isolate's crosses"
    status: done
    context: [crates/nvs-runtime/src/ctx/output.rs, crates/nvs-runtime/src/floor.rs, crates/nvs-host/tests/deferred.rs, crates/nvs-server/src/schedule.rs]
  - id: 3
    title: the examples, the feature proofs and the website
    status: open
    context: [docs/agent/prose.md, docs/examples/core/Task/runAfterResponse/, website/src/content/docs/guides/how-to-use/sending-mail.mdx, website/src/data/changes.json]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: deferred-output
    stage: 2
    name: "after-response output is one log record on a server, and crosses at a joined isolate's completion"
    run: [cargo, test, --test, deferred]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "Core\\Task::runAfterResponse owes no feature proof"
    run: [bun, nv, proofs, --gate, --goal, after-response-output]
    timeout: 1800
  - id: close
    stage: 4
    name: the goal closes
    run: [bun, nv, close, --goal, after-response-output]
    timeout: 900
---

# echo in after-response work reaches the log on a server

## Why

`echo` inside `Core\Task::runAfterResponse` work compiles, and
`rule:concurrency/deferred-work-cannot-write-the-response` calls it "the work's own output". Under
`nvs run` it prints to stdout after the script. Under `nvs serve` it goes nowhere. `finish` takes the
response body at `crates/nvs-host/src/isolate.rs:1560`. The deferred work runs later, at
`crates/nvs-host/src/isolate.rs:1353`, and writes into a buffer that is freed with the context.
Nothing reports it. That breaks `rule:tooling/echo-always-has-a-sink`'s promise that `echo` never has
an undefined meaning. The same loss happens where the joiner waits for the work, `Core\Test::request`
(`crates/nvs-host/src/isolate.rs:1317`) and `run_here` on a host with no scheduler
(`crates/nvs-host/src/isolate.rs:1404`), because each takes the output before the work runs. The mail guide's example showed this.
`a98036446b`'s snippet tabs now show both results on the website.

## Standing decisions

The user's calls (2026-11-30), not to be reopened:

- **`nvs run` works as today.** After-response output goes to stdout once the script ends.
- **The server is one more case, not a new mechanism.** After-response work on a server gets its own
  row in `rule:tooling/echo-always-has-a-sink`'s table.

The session's calls, each with its fallback:

- **On a server, the output is captured and logged, the way a scheduled run's is.** A scheduled run
  has no response either, and its captured output goes into its log line
  (`crates/nvs-server/src/schedule.rs:548`). Each after-response registration's output becomes **one
  log record when that registration ends**, at level `info`. It is written with `Ctx::write_log_record`,
  so it reaches `[log] target` and the debug viewer's spool. It carries the request's trace id and the
  `origin` field `deferred.rs` already writes (`ORIGIN`, `crates/nvs-runtime/src/deferred.rs:352`), and
  the text goes in an `output` field. A registration that wrote nothing writes no record. This is not
  the Declined "route `echo` to `Core\Log`": no single `echo` becomes a record, only a whole run's
  captured text does, as for a scheduled run.
- **Every request logs it, and so does every isolate whose answer is filed before the work runs.**
  A request's response may not change (`rule:concurrency/deferred-work-cannot-write-the-response`), so
  `Core\Test::request`, the one joiner that waits for the work (`Isolate::awaiting_after_response`),
  logs it too: its response is the one a server sends. Only an isolate that answers no request on a
  host with no scheduler (`run_here`) appends the work's output to `completion.output`, after the body.
  Stage 2 decided this: stage 1's text had the waiting request append too, which put the work's `echo`
  in the test's `body()` and broke `tests/conformance/core/an-after-response-tree-outlives-its-connection.nvst`
  and `rule:testing/in-process-request`'s "the response is the same". The rule's paragraph says it now.
- **The carrier is `Cli\Text`, the carrier of every other captured row.** The response is gone, so
  HTML escaping would only corrupt the log text. Before the drain, the context's sink becomes a plain
  buffer. If the carrier cannot change at run time without a checker change, the fallback is to keep the
  HTML carrier and log the escaped text. **Landed: `Cli\Text`.** The carrier is read off the sink at
  each write, so the swap needed no checker change.
- **No new limit** (the user's standing preference). The buffer is bounded by the tree's `[limits]
  memory`, like every buffer. `[limits] max_output` does not apply, because it counts response bytes. If
  the log already caps a record or a field, that cap applies.
- **What it spends:** one buffer per registration while it runs, freed when its record is written.
  A request that defers nothing pays nothing, because the sink is swapped only when `has_deferred()` is
  true. Record this in the doc comment of the code that swaps the sink.
- **The three `runAfterResponse` examples keep their `echo`**, and each comment says where the line goes
  on a server. They show `echo` in deferred work, which is now defined on every host.

**Lanes:** one lane. Stage 2 reads stage 1's rule, and stage 3 writes the website from stage 2's code.

## Stages

### 1. the rules give after-response output a row

- [x] `docs/rules/tooling/echo-always-has-a-sink.md:1`'s table gets the row: after-response work of a
  served request writes to one log record per registration, on the request's trace id, carrier
  `Cli\Text`. The row says a joined isolate's after-response output crosses with its completion. One
  sentence below the table says why this row is not the Declined routing to `Core\Log`.
- [x] `docs/rules/concurrency/deferred-work-cannot-write-the-response.md:8`'s "`echo` in deferred work is
  the work's own output" names where that output goes on each host, and cites the table.
- [x] `docs/ground-rules.md`'s lines for both rules still match. `bun nv rules --check` is green.

### 2. a served request's after-response output is logged, and a joined isolate's crosses

**Split:** one session; every file is in the goal's `context` and this stage's.

- [x] Before the drain on the detached path (`crates/nvs-host/src/isolate.rs:1353`), the context's sink
  becomes a plain buffer, and only when the context has deferred work.
- [x] `run_one` (`crates/nvs-runtime/src/deferred.rs:242`), or the host around it, takes each
  registration's captured output when it ends and writes the one record. The record has the `origin`
  and `output` fields and the request's trace id.
- [x] The awaited path (`crates/nvs-host/src/isolate.rs:1317`) and `run_here`
  (`crates/nvs-host/src/isolate.rs:1404`) append the drain's output to `completion.output` before the
  completion is filed or returned. Landed as the standing decision now says: a request logs on both
  paths, and `run_here` appends for an isolate that answers no request.
- [x] `nvs run`'s drain (`crates/nvs-cli/src/main.rs:2786`) is unchanged. A test pins that its
  after-response output still reaches stdout after the script's own output.
- [x] Rust tests in `crates/nvs-host/tests/deferred.rs:313`'s file:
  - a served request's deferred `echo` is one log record with the trace id, `origin` and `output`
  - a registration that writes nothing writes no record
  - a joined child's deferred `echo` is in its completion's output, after the body
  - a request that defers nothing keeps its body sink (a count, not a time)

  The check `deferred-output` runs them.

### 3. the examples, the feature proofs and the website

- [ ] `docs/examples/core/Task/runAfterResponse/01-send-a-receipt-after-the-response.nvs:10`,
  `02-callables-run-in-the-order-you-add-them.nvs:10` and `03-send-the-audit-log-with-a-time-limit.nvs:13`:
  each comment above the deferred `echo` says that on a server the line goes to the log, under
  AGENTS.md § *Text an end user reads*.
- [ ] `docs/examples/core/Task/runAfterResponse/about.md` says where after-response output goes on
  each host, in one or two plain sentences.
- [ ] The background section of `website/src/content/docs/guides/how-to-use/sending-mail.mdx:159` is
  reread. Its example writes with `Core\Log::write`, and that stays right. Its text may add that an
  `echo` there reaches the log too.
- [ ] A `website/src/data/changes.json` entry, changed `Core\Task::runAfterResponse`, and
  `bun nv site --check stale changes review` green.
- [ ] `bun nv proofs --owed --goal after-response-output` names nothing.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. `nvs_runtime::deferred::run_deferred_logged` replaces the sink with a plain
buffer, lifts `[limits] max_output`, and after each registration writes one `info` record with
`msg` "after-response output", `origin` and `output`, stamped with the request's ids through
`Ctx::stamp_envelope` and written with `Ctx::write_log_record` (not the floor's coalescing window).
The detached path and the awaited path (`Core\Test::request`) call it; `run_here` calls it for an
isolate answering a request and otherwise appends to `completion.output` with the new
`Written::append`. `logged_drains()` is the count the no-defer test reads. `nvs run`'s drain is
unchanged.

Stage 2 changed one standing decision: a waiting request logs too, so its response stays the one a
server sends. Both rule fragments say so. Tests: four new cases in `crates/nvs-host/tests/deferred.rs`
and the new `crates/nvs-cli/tests/deferred.rs` (`nvs run` pin). `cargo test --test deferred` runs
all 16, green. `an-after-response-tree-outlives-its-connection.nvst` still prints `body=answered`
under `bun nv try`; no test is expected to go red.

The acceptance sweep's six nightly reds were the stale run of `9967a08c26` again, each fixed after
it as stage 1's handoff said.

### Next

Stage 3, in one session: the three examples under `docs/examples/core/Task/runAfterResponse/`
(`01-…:10`, `02-…:10`, `03-…:13`) each say in one plain line that on a server the line goes to the
log; `about.md` there says where the output goes on each host (stdout under `nvs run`, one log
record per piece of work on a server, `Core\Test::request` included); the background section of
`website/src/content/docs/guides/how-to-use/sending-mail.mdx:159`; a `changes.json` entry; then
`bun nv site --check stale changes review` and `bun nv proofs --owed --goal after-response-output`.

### Backlog
