---
looper: 1
title: "no client can fill the server's memory before a request starts"
summary: "Reached when connections that hold memory between requests are closed once the server's memory is full, a flood of malformed and unfinished requests is tested to stay under the server's limit while a valid request is still answered, and every wire limit has a test one byte over it."
context: [crates/nvs-runtime/src/budget/gauge.rs, crates/nvs-server/src/admit.rs, docs/rules/http-server/admission-is-arithmetic-not-a-number.md, docs/rules/http-server/four-idle-waits-all-finite.md, docs/rules/http-server/two-deployments-and-nothing-a-proxy-owns.md]
stages:
  - id: 1
    title: "what one connection holds is measured, and the head's byte limit is tested one byte over"
    status: done
    context: [crates/nvs-server/src/io.rs, docs/rules/http-server/a-request-head-has-at-most-100-header-lines.md]
  - id: 2
    title: "connections between requests are closed, largest first, once the server's memory is full"
    status: done
    context: [crates/nvs-runtime/src/ctx/safepoint.rs, crates/nvs-server/src/io.rs]
  - id: 3
    title: "a flood of malformed and unfinished requests is tested to hold nothing afterwards"
    status: done
    context: [crates/nvs-cli/tests/zero_growth.rs, crates/nvs-cli/tests/serve_isolation.rs]
  - id: 4
    title: "every wire limit without a test gets one, one byte over"
    status: done
    context: [crates/nvs-server/src/io.rs, crates/nvs-server/src/socket.rs, crates/nvs-server/src/bounds.rs, crates/nvs-stdlib/src/multipart.rs]
  - id: 5
    title: "the attacks, the multipart fuzz bound and the website"
    status: done
    context: [tests/hostile/README.md, crates/nvs-fuzz-checks/src/multipart.rs, crates/nvs-stdlib/src/fuzz.rs]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: head
    stage: 1
    name: "what one connection holds idle, mid-head and after a large head is measured, and a head one byte over its byte limit or a request line over the URI limit is refused and closed"
    run: [cargo, test, --lib]
    tests: [a_connection_holds_its_read_buffer_as_measured, a_head_one_byte_over_its_byte_limit_is_a_431_that_closes, a_request_line_over_the_uri_limit_is_refused_and_closes]
    timeout: 1800
  - id: shed
    stage: 2
    name: "unfinished heads past the server's memory are closed while a valid request is still answered, a head in progress goes before an idle connection, a request in flight is never closed by it, and every core publishes what its idle connections hold"
    run: [cargo, test, --lib]
    tests: [unfinished_heads_past_the_servers_memory_are_closed_and_a_request_is_still_answered, an_unfinished_head_is_closed_before_an_idle_connection, a_connection_with_a_request_in_flight_is_never_closed_for_memory, every_core_publishes_what_its_idle_connections_hold]
    timeout: 1800
  - id: malformed-zero-growth
    stage: 3
    name: "two hundred runs of every malformed wire request kind leave the live heap at rest where it started"
    run: [cargo, test, --test, zero_growth]
    tests: [every_malformed_wire_request_kind_grows_nothing]
    timeout: 3600
  - id: malformed-flood
    stage: 3
    name: "a flood of malformed and unfinished requests beside valid ones answers every valid one, and every byte and task comes back"
    run: [cargo, test, --test, serve_isolation]
    tests: [a_flood_of_malformed_requests_is_survived_and_every_byte_comes_back]
    timeout: 3600
  - id: over
    stage: 4
    name: "every wire limit that had no test is tested one byte or one step over"
    run: [cargo, test, --lib]
    tests: [a_stalled_body_is_closed_at_the_body_wait, a_client_that_reads_no_answer_is_closed_at_the_write_wait, a_chunk_extension_past_its_limit_is_refused_and_closes, trailers_past_their_limit_are_refused_and_close, a_chunk_size_line_past_its_limit_is_refused_and_closes, an_inbound_frame_over_max_frame_closes_the_socket, a_fragmented_message_over_max_message_closes_the_socket, an_upgrade_past_max_open_is_closed_with_1013, a_part_header_block_one_byte_over_its_limit_is_refused]
    timeout: 1800
  - id: proofs
    stage: 5
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, wire-memory-bounded]
    timeout: 1800
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, wire-memory-bounded]
    timeout: 900
---

# no client can fill the server's memory before a request starts

## Why

An interactive review on 2026-12-14 asked whether any request, malformed or not, can fill the
server's memory. Every bound on one request holds: a head has at most 100 lines and
`MAX_HEAD_BYTES` (`crates/nvs-server/src/serve.rs:287`), a body is read only when the program asks
for it, and admission refuses before it allocates. But no test sends malformed requests in bulk
and checks memory, and one hole is in the design.

**A connection between requests counts against nothing.** Its tree's bytes leave the core's gauge at
each park (`crates/nvs-runtime/src/budget/gauge.rs:13`, `crates/nvs-runtime/src/ctx/safepoint.rs:367`),
and a connection enters that state before its first head (`crates/nvs-server/src/serve.rs:3010`).
The rule `four-idle-waits-all-finite` says it: "A connection in its head phase counts against no
cap." Nothing caps the count of connections, by `rule:http-server/two-deployments-and-nothing-a-proxy-owns`.
So one client with 10,000 connections, each sending about 400 KiB of a head it never finishes, holds
about 4 GB for `header_timeout` (10 s), and can start again at once. Admission never sees those
bytes, and the process limit (`set_process_limit`, `gauge.rs:299`) stops only a request that grows.
The proxy bounds this in production. Without one, a single client fills the machine, and the
out-of-memory killer ends every request at once. That breaks tier A of
`rule:http-server/a-requests-blast-radius-is-bounded-at-four-tiers`, which is security and request
isolation, the first priority.

## Standing decisions

**The fix is shedding, not a count.** When the memory every core holds, plus what their
connections between requests hold, passes the server's limit (`set_process_limit`), the core that
crossed it closes its own connections between requests, largest holder first, until its idle total
has dropped by the excess or is zero. A connection with an unfinished head goes before an idle
keep-alive connection at any size. A connection with a request in flight is never closed by this:
that request is stopped by the limit's existing path. This is the out-of-memory killer's job done
one connection at a time, the same as the existing request stop. No setting, no cap on connections
and no per-IP state is added, so the proxy rule's Declined list stands.

**Admission still leaves idle bytes out.** Counting them would let idle connections refuse every
valid request with `503` (the admission rule's own reason). Shedding frees the bytes instead, so a
valid request is still admitted and answered during the flood.

**What a shed connection gets.** It is closed with no response, as a head past `header_timeout`
already is (`serve.rs:13219` asserts no response bytes). One warning line per minute at most, through
the same rate limit `TlsOnPlainPort` uses (`serve.rs:78`), names how many connections were closed
and how many bytes they held. No metric is added.

**Where it runs.** `gauge.rs` gives each `Gauge` a second padded field, `idle`, which `report`
(`gauge.rs:178`) stores the thread's `IDLE` into. `held_between_requests()` sums it the way
`held_by_cores` does (`gauge.rs:256`). On a publish where `IDLE` grew and a limit is set, the core
compares `held_by_cores() + held_between_requests()` with the limit, and on a crossing sets a
thread-local shed amount. The server keeps a per-core list of its connections between requests,
each with what its tree holds and a close signal (an `Rc` per core, since a connection never leaves
its core: `rule:concurrency/a-wake-never-moves-a-task`). The connection loop at `serve.rs:3004`
waits on its close signal beside the hyper connection, and drops the connection when signalled. If
a cleaner shape appears while building it, the session takes it, keeping the order and the
"largest first" rule.

**What it spends** (`rule:programs/memory-priority`): one padded atomic more per core, one
relaxed store per publish, and one load per core on a publish where `IDLE` grew while a limit is
set. Nothing on the allocation path. Per connection, one list entry of a few words on its core,
taken when it goes between requests and given back when its next request starts or it closes. A
server with no limit set pays the store alone.

**`MAX_HEAD_BYTES` stays at 417,792.** `hyper`'s read buffer is also the body's read size
(`max_buf_size` bounds the adaptive read strategy), so lowering it to 64 KiB would make an upload
take more reads. That trades latency for memory, which is the wrong direction, and shedding already
bounds the total. Stage 1 measures what a connection really holds and records the figure in the
constant's doc. If the measurement shows `hyper` keeps the grown buffer while idle, that figure is
written down too; it changes nothing here, because shedding counts the bytes, whatever they are.

**What stage 1 measured, and what it changes.** On Windows, one core: an idle keep-alive
connection after a small request holds 24,292 bytes; `MAX_HEAD_BYTES - 1` bytes of an unfinished
head 801,332 more; an idle connection after a head of `MAX_HEAD_BYTES - 1024` 802,404 more.
`hyper`'s `BytesMut` grows by doubling, so one connection holds up to twice `MAX_HEAD_BYTES`, and
`hyper` keeps the grown buffer between requests. The test asserts `2 × MAX_HEAD_BYTES` plus a 64 KiB
overhead, and reads `thread_live_bytes` on the serving core through a probe task, since no public
reading of a core's idle total exists yet. The limit still stays: shedding counts the bytes,
whatever they are. Stage 2's sizes in its flood test use these figures (about 800 KB per
unfinished head).

**A refused head lingers.** The one-byte-over test found that a head `hyper` refuses (`400`, `414`,
`431`) was closed at once, and the unread byte reset the socket, which can take the `431` from the
client. It now frees its read buffer and closes in `close_after_the_response`'s two steps
(`rule:http-server/a-response-is-not-lost-to-an-unread-body`). A malformed connection therefore
keeps its coroutine for up to `LINGER` (2 s) unless the client closes: stage 3's flood test waits
past that before it reads the quiet figures.

**Form, query and cookie counts get no new cap.** Each is bounded by the head bytes or by
`request_body`, and parsed lazily inside the request's own memory limit. Stage 5 adds the attacks
that prove it.

**Every status in a new test is read off a run, never guessed.** If a test one byte over a limit
finds no limit, that is a defect of this goal, fixed in the same stage, and the fix's status is the
one asserted.

**Where the tests set the limit.** In-crate server tests set the budget the way
`serve.rs:14023` does (`budget: Some(ENGINE_RESERVE + ...)`). The integration tests in stage 3 do
not need one: they assert that everything comes back, not that shedding fired.

**Website.** Shedding changes what the server does under memory pressure. One
`website/src/data/changes.json` entry of kind `fixed` for the server feature
`bun nv proofs --owed --goal wire-memory-bounded` names, and the page that documents `[server]`
waits and admission is reread and stamped (an `Explore` subagent finds it under `website/`).

**A shed connection runs first, and the bound it holds.** A shed wakes each chosen connection with
`nvs_host::Wake::wake_next`, which puts it at the front of its core's run queue, and the drive
takes the excess again right after the poll that crossed. With a plain wake, the freshly accepted
connections already ready each read a whole head before any close ran, and a flood held twice the
limit. The crossing is still seen inside the poll that reads, and that read ends first, so the
flood test asserts the limit plus one `STEP` and one read buffer (`2 × MAX_HEAD_BYTES`) per core.
It counts the closes once a request sent after the flood is answered, because the core accepts in
order. The run-order change is the same kind `spawn_child_next` made, and the admission rule's
Declined list says why the back of the queue was not enough.

**The list and the re-check.** A connection is listed for its whole life, not per idle period,
with `None` as its figure while a request is in flight, so listing costs one allocation per
connection and nothing per request. The close uses the task's own `Wake`, taken as the connection
starts. A shed connection's end re-reads `held_past_the_limit`, so a crossing that no later
publish repeats is still met by the connections that remain.

**Lanes.** Stages 1, 2 and 4 all edit `crates/nvs-server/src/serve.rs` and run in order. Stage 3
touches only `crates/nvs-cli/tests/` and can run beside stage 2; its flood test does not depend on
shedding. Stage 5 touches only `tests/hostile/`, `crates/nvs-fuzz-checks/`, `crates/nvs-stdlib/src/fuzz.rs`
and `website/`, and runs as a side goal at any time.

**A frame or message over its cap closes with `1009`.** Stage 4's run found that `receive` threw
the codec's "Space limit exceeded" and sent no close frame, against
`rule:concurrency/connection-bounds-are-finite`'s "each bound ends in a defined close". It now
closes with `Closing::TooLarge` (RFC 6455's 1009, *message too big*) and returns `None`, as the
idle and lifetime bounds do. A program that caught the throw now reads `null` instead.

**A WebSocket past `max_open` is `101` and then `1013`, not `503`.** Its place is taken when the
socket is framed (`socket.rs`, `Framed::new`), after the `101`, and `Closing::AtCapacity` exists
for this. Moving the take before the `101` would be a design change to that rule for no gain in
safety: no isolate starts either way. The test is named for what a run shows,
`an_upgrade_past_max_open_is_closed_with_1013`, and the check `over` names it.

**A part's header limit is exact.** `PART_HEADERS` was checked only while the blank line was
missing, so a block that arrived inside one wire chunk was never measured. The parser now also
measures the block once found, so 16,384 bytes of header lines are accepted and one more refused at
any chunking.

**A later deadline never replaces an earlier one on a connection's timer.** Stage 4's stalled
body was never closed: the test's accept loop stops after one connection, which starts a drain,
and the connection loop filed the drain's cut (30 s away) with `crate::bounds::wake_at` over the
socket's 300 ms body wait. A task has one timer entry, and `wake_at` replaced it. It now files only
an earlier instant, the scheduler's own `merge_bound` rule. An entry no longer needed costs one extra
poll, and the loop files the cut again after it. Every socket wait during a drain was affected,
including the write and keep-alive waits.

**A probe read does not end a response whose write is parked.** Stage 4's write test parked eight
times and was never closed: `hyper` probes the read side between chunks, and `ConnectionIo`'s
`poll_read` took any read in `Phase::Write` as the response's end, so the parked write ran under
the keep-alive wait (75 s, or the drain's end). A read now leaves `Phase::Write` only when no write
is parked, and a write that parks in `Phase::KeepAlive` goes back to `Phase::Write` and is tried
once more, so the park files the write wait's deadline. That costs one extra write call on a park
after a probe, and nothing on any other path. A probe between chunks while the program has not
written the next one still gives the keep-alive wait, because the client is not the one waiting.
The Windows loopback does push back: the earlier "no park" reading was this defect, because the
client read the whole answer once its 20 s were up.

## Stages

### 1. what one connection holds is measured, and the head's byte limit is tested one byte over

**Does:** measures what a connection holds and pins the two head limits that have no test.

- [x] `crates/nvs-server/src/serve.rs:7464` (beside it): `a_connection_holds_its_read_buffer_as_measured`.
  On one core, read `held_by_this_core` plus that core's idle total at three points: idle after a
  small request, mid-head after `MAX_HEAD_BYTES - 1` bytes of a head with no end, and idle again
  after a head of `MAX_HEAD_BYTES - 1024` was answered. Assert the mid-head reading is at most
  `MAX_HEAD_BYTES` plus a fixed overhead the run measures. Write the three figures into the doc at
  `serve.rs:279`.
- [x] Same place: `a_head_one_byte_over_its_byte_limit_is_a_431_that_closes`. A head that ends
  exactly at `MAX_HEAD_BYTES` is answered, and one byte more gets `431` and a close.
  `rule:http-server/a-request-head-has-at-most-100-header-lines` names the byte limit beside the
  line limit.
- [x] Same place: `a_request_line_over_the_uri_limit_is_refused_and_closes`. A request line over
  `hyper`'s URI limit gets the status a run shows, and a close. The constant's doc names the limit
  as `hyper`'s, as `MAX_HEADER_LINES` does.
- [x] `cargo test --lib -- a_connection_holds a_head_one_byte a_request_line_over` once.

### 2. connections between requests are closed, largest first, once the server's memory is full

**Does:** builds § *The fix is shedding* and its rule.

- [x] `crates/nvs-runtime/src/budget/gauge.rs:88`: `Gauge` gets `idle`; `report` (`:178`) stores
  it; `held_between_requests` beside `held_by_cores` (`:256`); the crossing check of § *Where it
  runs*, and a public way for the core to take its shed amount. Module doc's *a connection between
  requests is not a request* paragraph rewritten whole to say what is shed and when.
  Unit test `every_core_publishes_what_its_idle_connections_hold`.
- [x] `crates/nvs-server/src/serve.rs:3004`: the per-core list of connections between requests,
  their close signal, and the order of § *The fix is shedding*. The rate-limited warning of
  § *What a shed connection gets*.
- [x] `crates/nvs-server/src/serve.rs:13713` (beside it): `unfinished_heads_past_the_servers_memory_are_closed_and_a_request_is_still_answered`.
  A budget of `ENGINE_RESERVE + 32 MiB`, connections sending unfinished heads that total four times
  the room, a sampler asserting held plus idle stays under the limit plus one `STEP` per core, the
  server closing many of them (a read returns `0`), and a valid `GET` during the flood answered `200`.
- [x] Same place: `an_unfinished_head_is_closed_before_an_idle_connection` and
  `a_connection_with_a_request_in_flight_is_never_closed_for_memory`.
- [x] Rules: `docs/rules/http-server/admission-is-arithmetic-not-a-number.md`'s paragraph *A
  connection between requests is not counted* says idle bytes are shed past the limit and are still
  left out of admission, and its Declined list gains "counting idle bytes in admission" and "lowering
  `MAX_HEAD_BYTES` to bound one connection", each with § *Standing decisions*' reason.
  `docs/rules/http-server/four-idle-waits-all-finite.md`'s last sentence says a connection in its
  head phase counts against no cap and is closed when the server's memory is full.
- [x] `cargo test --lib -- unfinished_heads an_unfinished_head a_connection_with_a_request every_core_publishes` once.

### 3. a flood of malformed and unfinished requests is tested to hold nothing afterwards

**Does:** the bulk tests the review found missing.

- [x] `crates/nvs-cli/tests/zero_growth.rs:595` (beside it): `every_malformed_wire_request_kind_grows_nothing`.
  Two hundred runs of each kind: a head one byte over its byte limit, a head of 101 lines, a request
  line over the URI limit, a chunk size that is not hex, a chunk extension past its limit, trailers
  past their limit, a head dropped half-way, a body dropped half-way, and a client that closes
  before it reads the answer. The live heap at rest ends at most 1536 bytes above its start, as the
  file's other tests assert.
- [x] `docs/goals/README.md:39`: the floor check `serve-heap-flat-over-runs` lists the new test.
- [x] `crates/nvs-cli/tests/serve_isolation.rs:636` (beside it): `a_flood_of_malformed_requests_is_survived_and_every_byte_comes_back`.
  The malformed kinds above, from many threads at once, beside a probe sending valid requests. Every
  valid one is answered `200` or `503` with `Retry-After`, and request memory and the task count
  come back to their quiet readings within `SETTLED`, as `:636` asserts.
- [x] `cargo test --test zero_growth -- every_malformed` and `cargo test --test serve_isolation -- a_flood_of_malformed` once each.

### 4. every wire limit without a test gets one, one byte over

**Does:** pins each limit the review found untested. § *Every status in a new test is read off a
run* applies to each.

- [x] `crates/nvs-server/src/serve.rs:13219` (beside it): `a_stalled_body_is_closed_at_the_body_wait`
  (a body that stops moving is closed at `body_idle_timeout`, `crates/nvs-server/src/io.rs:213`) and
  `a_client_that_reads_no_answer_is_closed_at_the_write_wait` (a large answer to a client that
  never reads is closed at `write_idle_timeout`, and its `max_in_flight` place comes back). Both set
  the waits short in the test's config.
  - [x] both tests written (`serve.rs`, after `a_head_sent_one_byte_at_a_time_is_closed_at_the_header_deadline`)
  - [x] the stalled body is closed at `body_idle_timeout` (red: no answer, no close in 10 s)
  - [x] the write wait closes a client that reads nothing on every platform (red on Windows)
  - [x] both `#[ignore]`s removed, and each green on one run by name
- [x] `crates/nvs-server/src/serve.rs:7539` (beside it): `a_chunk_extension_past_its_limit_is_refused_and_closes`,
  `trailers_past_their_limit_are_refused_and_close` and `a_chunk_size_line_past_its_limit_is_refused_and_closes`
  (a hex size of many digits). Each limit is `hyper`'s; the test names the number it found.
- [x] `crates/nvs-server/src/socket.rs:648` (beside it): `an_inbound_frame_over_max_frame_closes_the_socket`
  and `a_fragmented_message_over_max_message_closes_the_socket`, against the bounds set at
  `socket.rs:234`, asserting the close code a run shows.
- [x] `crates/nvs-server/src/serve.rs:15825` (beside it): `an_upgrade_past_max_open_is_closed_with_1013`
  (§ *A WebSocket past `max_open` is `101` and then `1013`*).
- [x] `crates/nvs-stdlib/src/multipart.rs:1291` (beside it): `a_part_header_block_one_byte_over_its_limit_is_refused`,
  at `PART_HEADERS` (`multipart.rs:85`) accepted and one byte more refused.
- [x] `cargo test --lib` once, filtered to the nine names of the check `over`.

### 5. the attacks, the multipart fuzz bound and the website

**Does:** the script-level attacks, one fuzz property that asserts a bound, and what the website owes.

**Split:** the three attacks go to one writing subagent, given `tests/hostile/README.md` and the
existing `tests/hostile/core/Request/queryParameter/02-a-query-whose-names-nest-past-the-memory-limit.nvs`
as the model. Its brief names AGENTS.md § *Text an end user reads*. The session writes the rest.

- [x] `tests/hostile/core/Request/queryParameters/02-a-query-of-many-parameters-past-the-memory-limit.nvs:1`,
  `tests/hostile/core/Request/formFields/02-a-form-of-many-fields-past-the-memory-limit.nvs:1` and
  `tests/hostile/core/Request/cookie/02-a-head-of-many-cookies.nvs:1`: as many parameters, fields or
  cookies as the head or `request_body` allows, read under a lowered memory limit. Each ends the
  way a run shows (`// hostile: ends-early` where it reaches the limit). Then
  `bun nv proofs --comments` on the three.
  - [x] the three scripts and their request files written; each stops at step 3 with `FATAL`
  - [x] `bun nv proofs --run --id` green for each, and `--comments` inside the bounds
  - [x] each reviewed and stamped
- [x] `crates/nvs-stdlib/src/fuzz.rs:73`: `multipart` also returns the most bytes its parser held at
  once. `crates/nvs-fuzz-checks/src/multipart.rs:16` asserts that figure is at most one chunk plus
  `PART_HEADERS` plus the boundary's length plus the form-field `CAP`.
  - [x] the parser keeps its buffer's peak (`Multipart::most_held`), and the wrapper returns it on a refusal too
  - [x] the check holds the wire peak to one chunk, `PART_HEADERS`, `CRLF--` and the boundary, and the fields to `CAP`
  - [x] the saved inputs replay green (`every_saved_fuzz_input_passes_its_targets_check`)
- [x] `website/src/data/changes.json:1`: the `fixed` entry of § *Website*, written to AGENTS.md
  § *Text an end user reads*. The `[server]` page reread and stamped with `bun nv site --stamp`.
  - [x] four entries: shedding, the waits during a drain, `Core\Socket::receive`'s `1009`, the part header limit
  - [x] `guides/production/limits-and-logs.mdx` and `Core\Socket::receive`'s `about.md` updated, reviewed and stamped
- [x] `bun nv proofs --owed --goal wire-memory-bounded` names nothing.

### 6. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 5 are done and committed. Stage 5 added the three attacks under
`tests/hostile/core/Request/{queryParameters,formFields,cookie}/02-*` (each with a request file of
65 to 410 KB, each stopping at step 3 with `FATAL`), and the multipart fuzz bound:
`Multipart::most_held` (`crates/nvs-stdlib/src/multipart.rs`) keeps the buffer's peak, and
`crates/nvs-fuzz-checks/src/multipart.rs` holds it to one chunk, `PART_HEADERS`, `CRLF--` and the
boundary, and the fields to `CAP`. The saved inputs replay green. `website/src/data/changes.json`
has four entries: shedding and the drain waits (`directive:server`), `Core\Socket::receive`'s
`1009` (breaking, with `instead`), and the part header limit (`Core\Request::files`). Rust-only
moves leave a feature's behaviour hash unchanged, so those entries carry `security: true`, which
the check accepts for a feature whose hash did not move. `guides/production/limits-and-logs.mdx`
and `Core\Socket::receive`'s `about.md` say the same. `site --check changes stale review` and
`proofs --owed` are green.

### Next

1. Stage 6: the close the pack names (`bun nv close --goal wire-memory-bounded`, the build,
   clippy and this goal's tests by name: the checks `head`, `shed`, `malformed-zero-growth`,
   `malformed-flood`, `over` and `proofs`). Then delete the goal's file after moving any decision
   only its prose holds into a rule or module doc (§ *Standing decisions* is mostly already in
   `docs/rules/http-server/admission-is-arithmetic-not-a-number.md` and `crates/nvs-runtime/src/budget/gauge.rs`).

**Tests that may go red:** any server test whose streamed answer parks and that expected the
keep-alive wait to bound it (it is now the write wait, `write_idle_timeout`), and any test that
relied on `wake_at` moving a timer later. Also those of earlier stages: the linger change of stage 1 (malformed heads now close after a linger),
any test that reads a core's published balance after a keep-alive connection's second request
(the base-carry fix moves those bytes from `held` to `idle`), and any scheduler test that assumed
every wake goes to the back of the queue (only the server's shed uses `wake_next`). Any
WebSocket test that expected a throw from `receive` on an over-size frame (it now returns `null`
after a `1009` close), and any multipart test whose header block sat past 16 KiB inside one chunk.
A fuzz seed that makes the multipart reader hold past its new bound fails
`every_saved_fuzz_input_passes_its_targets_check`.

### Backlog

- The fuzz target `crates/nvs-fuzz-checks/src/request_head.rs` fuzzes the smuggling scanner, not
  `hyper`'s parser. A target that feeds `hyper`'s head parser through `serve_connection` would cover
  the limits stage 4 pins by hand (`docs/agent/testing.md`).
- After-response work: `Ctx::between_requests` reroots to a fresh tree with a carried figure of `0`,
  so a connection whose request left work running loses its buffer to `held` until it closes.
- `Core\Request::cookie` seems to scan the whole head on each read: about 32,000 reads over 42,000
  cookies took 5.7 s in the release binary (the cookie attack's subagent's reading, not measured
  by a count). A parse cached per request would make each read a lookup.
- A request body that ends before its `Content-Length` reaches a program that reads it as a `500`.
  The client cut the body, so `400` would be the better status, and the answer would not race
  the connection's close (`crates/nvs-cli/tests/malformed/mod.rs`, "a body dropped half-way").
