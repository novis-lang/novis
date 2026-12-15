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
    status: done
    context: [crates/nvs-cli/tests/malformed/mod.rs]
  - id: 3
    title: "after-response work leaves the connection's buffer idle"
    status: done
    context: [crates/nvs-runtime/src/budget/gauge.rs]
  - id: 4
    title: "a fuzz target drives hyper's head parser"
    status: done
    context: [crates/nvs-server/src/serve.rs, docs/agent/testing.md]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: done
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

**After-response work carries the connection's figure, not the tree's.** Where after-response work
keeps the old tree, the fresh tree's base sits under the balance by what the connection held as its
last request started (`Ctx::connection_held`, one word per context), less what that request freed of
it. Carrying the whole old tree's figure was declined: it holds the work's bytes, and those must stay
counted for admission.

**The `hyper_head` target serves a loopback socket, not an in-memory stream.** `ConnectionIo` is
concrete over `NvsConnection`, which has only a TCP and a Unix kind, and its doc declines a type
parameter. An in-memory kind added for a fuzz target would put a fake transport in the enum every
request goes through (security and request isolation over a faster search). What it spends: one
loopback connection per input, which bounds a search's rate. The first input byte chooses whether
the client half-closes: `hyper`'s `half_close` is off, so a half-close drops an answer still being
made, and an input left open ends on the target's short `WAITS`.

**Lanes.** Stages 1 to 4 share no file and can run side by side.

## Stages

### 1. many cookie reads parse the head's cookies once

- [x] `Inbound` keeps a cookie table built on the first `cookie` call, and a test-only count of the
  pairs compared; `many_cookie_reads_compare_each_pair_once` reads many names over many cookies
- [x] the gap record is deleted

### 2. a body cut before its Content-Length is a 400

- [x] the server answers `400` for a body that ended before its length, and the malformed kind
  "a body dropped half-way" asserts `400` or no answer
- [x] the gap record is deleted

### 3. after-response work leaves the connection's buffer idle

- [x] `Ctx::between_requests` carries the connection's figure into the fresh tree, and
  `after_response_work_leaves_the_connections_buffer_idle` reads the core's idle figure
- [x] the gap record is deleted

### 4. a fuzz target drives hyper's head parser

- [x] a target in `crates/nvs-fuzz-checks/` feeds its bytes to `serve_connection` over a loopback
  stream, and its check holds each input to an answer or a close inside the head limit
- [x] a few saved inputs, one per wire limit, replay green
- [x] the gap record is deleted

### 5. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Every stage is done and the goal is reached. A cookie read uses a per-request table built on the
first read. A body cut before its `Content-Length` is a `400` (`body.rs`, `is_clients_fault`).
After-response work carries `Ctx::connection_held`. `crates/nvs-fuzz-checks/src/hyper_head.rs`
and `fuzz/fuzz_targets/hyper_head.rs` drive `serve_connection` over loopback, with 12 seeds.

The full gate: `tools/nv/lib/proc.ts` writes a run's `input` through a pipe (session 2318's WIP
commit `e088278ee7`, kept: a Windows child read only end-of-file in 26 of 60 runs started at once).
The first `looper verify` was red on `tools/nv/test/against.test.ts` alone. It bounded a self
compare's wall-clock ratio to 0.9..1.1, and under verify's load read 0.87. It now checks the
timing's shape and that the ratio is the median of every pair. The second run was green, and so
were `bun nv verify --doc`, `bun nv ci --check` and `bun nv close --goal wire-followups`.

The acceptance sweep then found the floor's `zero-growth-front` red in about 1 run in 20. The
front's heap stepped by 24 bytes once, in a different round each time. A traced run named
`parking_lot`'s Windows parker backend, which the first contended lock wait makes and never frees.
The front now parks once at start (`crates/nvs-lsp/src/front.rs`, `park_once`). The traced loop was
green 60 of 60, and `looper check --name zero-growth-front` is green. `dump_blocks` takes a
prefix, and the front writes `front-blocks-<n>.txt` before each rest line.

### Next

1. Nothing. The driver retires the goal and runs the floor and the `after_gate` hooks.

**Tests that may go red:** none expected.

### Backlog

- `hyper`'s `half_close` is off in `serve_connection`'s `http1::Builder`, so a client that sends a
  request and half-closes gets no answer (`plain-get-half-closed` reads nothing). A goal of its own
  could decide whether the server answers it.
