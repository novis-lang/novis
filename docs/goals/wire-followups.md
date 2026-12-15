---
looper: 1
title: a cookie read is a lookup, a cut body is a 400, and hyper's head parser is fuzzed
summary: "Reached when many cookie reads parse the head's cookies once, a request body cut before its Content-Length is answered 400, a connection whose request left work running sets its buffer aside as idle, and a fuzz target drives hyper's head parser through serve_connection."
context: [crates/nvs-runtime/src/ctx/inbound.rs, crates/nvs-server/src/body.rs, crates/nvs-runtime/src/ctx/safepoint.rs, crates/nvs-fuzz-checks/src/request_head.rs]
stages:
  - id: 1
    title: "many cookie reads parse the head's cookies once"
    status: done
    context: [crates/nvs-stdlib/src/request.rs]
  - id: 2
    title: "a body cut before its Content-Length is a 400"
    status: open
    context: [crates/nvs-cli/tests/malformed/mod.rs]
  - id: 3
    title: "after-response work leaves the connection's buffer idle"
    status: open
    context: [crates/nvs-runtime/src/budget/gauge.rs]
  - id: 4
    title: "a fuzz target drives hyper's head parser"
    status: open
    context: [crates/nvs-server/src/serve.rs, docs/agent/testing.md]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: cookie
    stage: 1
    name: "many cookie reads compare each pair of the head once"
    run: [cargo, test, --lib]
    tests: [many_cookie_reads_compare_each_pair_once]
    timeout: 1800
  - id: cut-body
    stage: 2
    name: "a body cut before its Content-Length is answered 400 or closed"
    run: [cargo, test, --test, zero_growth]
    tests: [every_malformed_wire_request_kind_grows_nothing]
    timeout: 1800
  - id: after-response
    stage: 3
    name: "a connection whose request left work running sets its buffer aside as idle"
    run: [cargo, test, --lib]
    tests: [after_response_work_leaves_the_connections_buffer_idle]
    timeout: 1800
  - id: fuzz
    stage: 4
    name: "every saved fuzz input passes its target's check, the hyper head target among them"
    run: [cargo, test, --lib]
    tests: [every_saved_fuzz_input_passes_its_targets_check]
    timeout: 1800
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, wire-followups]
    timeout: 900
---

# a cookie read is a lookup, a cut body is a 400, and hyper's head parser is fuzzed

## Why

`wire-memory-bounded` bounded what a client can make the server hold before a request starts. Its
work found four things outside its scope, each a gap record that names this goal:

- `gap:nvs-runtime/a-cookie-read-scans-the-whole-head`: work that grows with reads times cookies.
- `gap:nvs-server/a-body-cut-before-its-length-is-a-500`: the client's fault answered as the server's.
- `gap:nvs-runtime/after-response-work-keeps-the-connections-buffer-counted`: idle bytes counted
  as a request's.
- `gap:nvs-fuzz-checks/hypers-head-parser-is-not-fuzzed`: the wire limits pinned only by hand.

Each record's text says what is on disk and what the fix is. The four touch different crates and
share no file, so the stages run in any order.

## Standing decisions

**The cookie table is per request, and built on the first read.** A request that reads no cookie pays
nothing. The table is a list of `(name, value)` ranges into the head's bytes, so it copies no value.
The visibility rules of `Inbound::cookie` (the `__Host-` and `__Secure-` prefixes, a duplicated
`__Host-` name, the first value winning) read the table the way they read the scan now. The proof is
a count of pairs compared, never a timing (`rule:programs/less-work-is-taken`).

**A cut body is answered by the server.** The program's read fails as now, and the server answers
`400` where the body's stream ended before its length, in place of the `500` the program's error
gives. Where the connection is already closed, nothing is answered, as now.

**Lanes.** Stages 1 to 4 share no file and can run side by side.

## Stages

### 1. many cookie reads parse the head's cookies once

- [x] `Inbound` keeps a cookie table built on the first `cookie` call, and a test-only count of the
  pairs compared; `many_cookie_reads_compare_each_pair_once` reads many names over many cookies
- [x] the gap record is deleted

### 2. a body cut before its Content-Length is a 400

- [ ] the server answers `400` for a body that ended before its length, and the malformed kind
  "a body dropped half-way" asserts `400` or no answer
- [ ] the gap record is deleted

### 3. after-response work leaves the connection's buffer idle

- [ ] `Ctx::between_requests` carries the connection's figure into the fresh tree, and
  `after_response_work_leaves_the_connections_buffer_idle` reads the core's idle figure
- [ ] the gap record is deleted

### 4. a fuzz target drives hyper's head parser

- [ ] a target in `crates/nvs-fuzz-checks/` feeds its bytes to `serve_connection` over an in-memory
  stream, and its check holds each input to an answer or a close inside the head limit
- [ ] a few saved inputs, one per wire limit, replay green
- [ ] the gap record is deleted

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. `Inbound::cookie` builds a table of the head's cookie pairs on its first call,
sorted by name with a stable sort, as offsets into `Head::bytes`. Every read is a binary search
of that table. `push_header` empties the table. The test-only thread-local `COOKIE_PAIRS_SPLIT`
counts the pairs split out of the head, and `many_cookie_reads_compare_each_pair_once` ran green
once, by name. The three other gap records under `data/gaps/` say what is on disk for stages 2 to 4.

### Next

1. Stage 2: `data/gaps/nvs-server/a-body-cut-before-its-length-is-a-500.json`. Start at
   `crates/nvs-server/src/body.rs` (`Supply::pump`, where `Incoming` gives its error) and the
   kind "a body dropped half-way" in `crates/nvs-cli/tests/malformed/mod.rs`.
2. Stage 3: `data/gaps/nvs-runtime/after-response-work-keeps-the-connections-buffer-counted.json`,
   `Ctx::between_requests` and `crates/nvs-runtime/src/budget/gauge.rs`.
3. Stage 4: `data/gaps/nvs-fuzz-checks/hypers-head-parser-is-not-fuzzed.json`,
   `crates/nvs-fuzz-checks/src/request_head.rs` and `crates/nvs-server/src/serve.rs`
   (`serve_connection`).

**Tests that may go red:** none expected. The stdlib cookie cases (`Core\Request::cookie`, the
session open and the CSRF door) read through `Inbound::cookie` and should stay green. A red there
means the table changed a visibility rule.

### Backlog

- Nothing beyond the stages.
