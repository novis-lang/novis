---
looper: 1
title: "a mail server's try-later is retried by the queue"
summary: "Reached when Core\\Mail::send throws a Core\\Mail\\SendError whose kind and retryAfter say whether to retry, a queued job waits at least retryAfter after an error that has one and dead-letters at once after one that says give up, Core\\Queue::status shows the next run and the last error, Core\\Test::answerMail makes a send fail in a test, and the examples, about.md and website say so."
context: [crates/nvs-stdlib/src/mail/smtp.rs, crates/nvs-hir/src/errors.rs, crates/nvs-cli/src/worker.rs, crates/nvs-stdlib/src/queue.rs, docs/rules/core-classes/mail-transport.md, docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md]
stages:
  - id: 1
    title: "the rules say what a failed send is and how the queue reads it"
    status: open
    context: [docs/rules/concurrency/queue-four-members.md, docs/rules/concurrency/a-job-between-attempts-is-pending.md, docs/rules/testing/a-test-reads-its-logs-and-mail.md, docs/rules/core-classes/ldap-error.md, docs/rules/core-api/core-classes-are-sealed.md, docs/rules/enums/an-enum-lives-in-the-class-that-uses-it.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "Core\\Mail::send throws a Core\\Mail\\SendError that says whether to retry"
    status: open
    context: [crates/nvs-stdlib/src/mail/mod.rs, crates/nvs-stdlib/src/mail/pool.rs, crates/nvs-runtime/src/throwable.rs, crates/nvs-types/src/error_lib.rs]
  - id: 3
    title: "a queued job's retry follows the error's retryAfter, and a give-up dead-letters at once"
    status: open
    context: [crates/nvs-runtime/src/host.rs, crates/nvs-stdlib/tests/queue.rs]
  - id: 4
    title: "Core\\Queue::status shows the next run and the last error"
    status: open
    context: [docs/examples/core/Queue/status/]
  - id: 5
    title: "Core\\Test::answerMail makes the next send fail in a test"
    status: open
    context: [crates/nvs-stdlib/src/test.rs, crates/nvs-stdlib/src/test/records.rs, crates/nvs-runtime/src/test_records.rs, crates/nvs-stdlib/src/mail/mod.rs]
  - id: 6
    title: the examples, the feature proofs and the website
    status: open
    context: [docs/agent/prose.md, docs/examples/core/Mail/send/, docs/examples/core/Queue/push/, website/src/content/docs/guides/how-to-use/sending-mail.mdx, website/src/content/docs/guides/testing/test-doubles.mdx, website/src/data/changes.json]
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: send-error
    stage: 2
    name: "every SMTP failure of Core\\Mail::send is a Core\\Mail\\SendError of the kind the table says, with its retryAfter"
    run: [cargo, test, --lib, send_error]
    tests: [a_451_reply_is_try_later_for_five_minutes, a_421_greeting_is_try_later, a_refused_connection_is_try_later, a_550_reply_is_rejected_with_no_retry, a_recipient_list_with_one_5xx_is_rejected, a_recipient_list_of_only_4xx_is_try_later, a_failed_tls_check_is_rejected, a_lost_connection_after_the_final_dot_is_unknown, an_uncaught_try_later_names_the_queue_and_the_wait]
    timeout: 1800
  - id: retry-hint
    stage: 3
    name: "a job's retry waits at least the error's retryAfter, doubles to one hour, and a give-up or an unknown send dead-letters with attempts left"
    run: [cargo, test, --lib, retry_hint]
    tests: [a_try_later_waits_at_least_its_retry_after, a_try_later_wait_doubles_up_to_one_hour, a_retry_after_over_one_hour_is_the_wait_itself, a_longer_backoff_wins_over_retry_after, a_give_up_dead_letters_with_attempts_left, an_unknown_send_dead_letters_at_once, an_error_without_a_hint_keeps_the_ladder, the_errors_entry_records_the_retry_after]
    timeout: 1800
  - id: queue-try-later
    stage: 3
    name: "Core\\Queue\\TryLater and Core\\Queue\\GiveUp thrown by a job reach the worker as data, and an after outside one second to one day throws"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/queue-a-job-says-try-later-or-give-up.nvst]
    timeout: 1800
  - id: queue-status
    stage: 4
    name: "Core\\Queue::status returns a Core\\Queue\\JobStatus with the state, the attempts, the next run time and the last error"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/queue-status-shows-the-next-run-and-the-last-error.nvst]
    timeout: 1800
  - id: answer-mail
    stage: 5
    name: "Core\\Test::answerMail makes the next send throw the SendError its reply gives, and a test without it still captures"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/mail-an-answered-reply-throws-its-send-error.nvst]
    timeout: 1800
  - id: proofs
    stage: 6
    name: "every feature this goal reached owes no feature proof"
    run: [bun, nv, proofs, --gate, --goal, mail-try-later]
    timeout: 1800
  - id: close
    stage: 7
    name: the goal closes
    run: [bun, nv, close, --goal, mail-try-later]
    timeout: 900
---

# a mail server's try-later is retried by the queue

## Why

A mail server that throttles a sender, or greylists it, replies `451` (or `421`, `450`, `452`). RFC
5321 calls a 4xx reply temporary: the sender tries again later. Mail servers do this with a queue on
disk, from minutes up to days. Today Novis gives a program no way to do the same:

- `Core\Mail::send` throws a plain `IOError` for every failure (`crates/nvs-stdlib/src/mail/smtp.rs:339`).
  A `451` and a `550` differ only in the message text.
- `rule:core-classes/mail-message`'s Declined list sends retries to `Core\Queue`, but the queue retries
  a `550` five times and gives up on a `451` within seconds. Its backoff starts at one second and is
  capped at five minutes (`crates/nvs-stdlib/src/queue.rs:1315`), and a greylist usually opens after
  five minutes.
- `Core\Queue::status` returns only the state (`crates/nvs-stdlib/src/queue.rs:2376`). A program cannot
  show when a delayed mail runs next, or why it failed.
- Under `nvs test` mail never reaches a socket, so no test can produce a `451`.

## Standing decisions

The user's calls (2026-12-03), not to be reopened:

- **No retry inside `Core\Mail::send`, and no opt-in retry option on it.** The wait a throttle needs is
  minutes, which a request cannot hold, and a retry after the final `.` can deliver twice. The pool's
  one replacement of a session the server closed (`crates/nvs-stdlib/src/mail/pool.rs:68`) stays the
  only in-call retry.
- **`Core\Mail\SendError` extends `IOError`**, so every existing `catch (IOError $e)` still catches it.
  Its properties are `kind` (`Core\Mail\SendError::Kind`: `TryLater`, `Rejected`, `Unknown`),
  `retryAfter` (`?Core\Time\Duration`: five minutes for `TryLater`, `null` otherwise), `code` (the
  reply code, `0` where there was no reply), `status` (the enhanced status such as `4.7.1`, or `null`)
  and `rejected` (`array<string>`, the refused addresses).
- **The retry hint belongs to the error, not to mail.** The queue reads `retryAfter` from any error
  that has one. A job's own failure uses `Core\Queue\TryLater` (with `after`) and `Core\Queue\GiveUp`.
- **The queue's rule:** after an error with `retryAfter`, the next wait is at least that long, doubles
  with each attempt, and stops growing at one hour. After `Rejected`, `Unknown` or `GiveUp`, the job
  moves to the dead-letter table at once, whatever attempts are left. An error with no hint keeps
  today's ladder unchanged.
- **No `nvs.toml` setting for the five minutes.** A longer wait comes from `push`'s `backoff` (the
  larger of the two wins). Any other wait comes from the job's own `Core\Queue\TryLater`.
- **`Core\Queue::status` shows the whole situation**: the state, the attempts used and allowed, when the
  next run happens, and the last error with its retry wait.
- **An uncaught `SendError` names the fix in its message**: what the server said, that nothing was sent
  (or that it may have been), and that a queued job tries again after the wait.
- **No warning on a `Core\Mail::send` outside a queued job.** Sending from a request is right for most
  programs.
- **A test can make a send fail.**

The session's calls (2026-12-03), each with its fallback:

- **Which failure is which kind.** The rule is "would the same send work later without a change?"
  - `TryLater`: any 4xx reply before the message is accepted (greeting `421`, `AUTH` `454`, `MAIL FROM`,
    `DATA`, and the reply after the final `.`); a recipient list whose refusals are all 4xx; a
    connection that is refused, times out or closes before the final `.` is written.
  - `Rejected`: any 5xx reply; a recipient list with at least one 5xx refusal, because the whole
    message fails each time (`rule:core-classes/mail-transport` declines sending to part of a list); a
    certificate that does not verify, a missing `STARTTLS`, no usable `AUTH` mechanism, and a message
    over the server's `SIZE`. Each fails the same way until somebody changes a setting.
  - `Unknown`: the connection closes or times out after the final `.` and before the reply. The mail
    may have been delivered.
  - Fallback: where a path cannot be told apart, it is `TryLater` while nothing after `DATA` was
    written, and `Unknown` after.
- **What stays a `RuntimeError`.** The settings and argument errors `send` throws today
  (`crates/nvs-stdlib/src/mail/mod.rs:633`) are not `SendError`s. They are bugs, not server answers.
- **Where the names come from.** The enum is `Core\Mail\SendError::Kind`
  (`rule:enums/an-enum-lives-in-the-class-that-uses-it`). The properties are registered like
  `Core\Db\DbError`'s (`crates/nvs-hir/src/errors.rs:183`), in the order above.
- **The hint crosses the isolate as data.** `nvs_runtime::host::Failure`
  (`crates/nvs-runtime/src/host.rs:400`) gains a `retry` field: `After(ms)` or `GiveUp`, read on the
  child's side from the thrown object's class and `retryAfter`. The object never crosses
  (`rule:security/isolate-shares-nothing`). `Unknown` crosses as `GiveUp`.
- **How a program throws the queue's two errors.** `throw new Core\Queue\TryLater('the shop API is
  busy', after: Core\Time\Duration::minutes(10))` and `throw new Core\Queue\GiveUp('the account is
  gone')`. Both extend `RuntimeError`, and both are sealed like every `Core` class
  (`rule:core-api/core-classes-are-sealed`). Fallback, if a program cannot construct a `Core` error with
  `new`: static constructors `Core\Queue\TryLater::of` and `Core\Queue\GiveUp::of`. Record which landed.
- **`after` is between one second and one day**, and a value outside throws a `RuntimeError` where the
  error is built. Reason: `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` forbids an
  unbounded wait under another name. Thrown outside a queued job, both are ordinary errors, and the
  uncaught message says they change the retry only in a queued job.
- **The wait after a hint.** With attempt `n` (1 for the first failure), `base = max(retryAfter,
  backoff)` and `full = min(base × 2^(n-1), max(1 hour, retryAfter))`. The random part is added on top,
  up to a quarter of `full`, so the wait is never shorter than `retryAfter`. Today's ladder
  (`crates/nvs-stdlib/src/queue.rs:1334`) and its five-minute cap stay for errors without a hint.
- **The `errors` entry records the hint.** Each entry (`crates/nvs-stdlib/src/queue.rs:1274`) gains
  `retryAfter` in milliseconds, or `giveUp: true`. One fixed-size field per entry, so the row stays
  bounded.
- **`Core\Queue::status` returns `?Core\Queue\JobStatus`** in place of `?Core\Queue::State`. Pre-alpha
  keeps no old shape. Its methods: `state()`, `attempts()`, `maxAttempts()`, `nextRunAt():
  ?Core\Time\Instant` (only while `Pending`), `failedAt(): ?Core\Time\Instant` (only while `Dead`), and
  `lastError(): ?Core\Queue\AttemptError`. `Core\Queue\AttemptError` has `errorClass(): string`,
  `message(): tainted string`, `startedAt(): Core\Time\Instant` and `retryAfter():
  ?Core\Time\Duration`. The message is `tainted` because a server wrote part of it. `status` stays one
  statement over both tables (`crates/nvs-stdlib/src/queue.rs:1367`), with more columns. Where today's
  answer for a deleted or forged id is `null`, it stays `null`. What it spends: one object per call,
  plus the last `errors` entry, which is capped.
- **`Core\Test::answerMail(string $reply, { lost: bool })`**, beside `answerHttp` and `answerSocket`
  (`crates/nvs-stdlib/src/test.rs:892`). The next `Core\Mail::send` in the test throws the `SendError`
  that the reply gives, as if the server sent it after the final `.`. `lost: true` gives the `Unknown`
  case. The mail is not kept in `sentMail`. Fallback: if `answerHttp`'s shape needs a table of answers
  rather than a single one, mirror that shape and record it.
- **What it spends:** a `SendError` is built only on a failure, and its `rejected` array is as long as
  the refused recipients. A send that succeeds does no new work.

**Lanes:** one lane. Stages 2, 3 and 5 all write `crates/nvs-hir/src/errors.rs`, stages 3 and 4 both
write `crates/nvs-stdlib/src/queue.rs`, and stages 2 and 5 both write `crates/nvs-stdlib/src/mail/mod.rs`.

## Stages

### 1. the rules say what a failed send is and how the queue reads it

- [ ] A new fragment `docs/rules/core-classes/mail-send-error.md:1`: `Core\Mail\SendError`, its
  properties, the kind table from § *Standing decisions*, the error message, what stays a
  `RuntimeError`, and Declined: a retry inside `send`, an opt-in retry option, a `[mail]` setting for
  the wait, and a warning on `send` outside a job, each with its reason above.
- [ ] `docs/rules/core-classes/mail-transport.md:28`'s rejected-recipient sentence and the `IOError`
  sentences cite the new rule.
- [ ] `docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md:1` gains the hint: the
  wait formula, the one-hour stop, the dead-letter at once after a give-up, `Core\Queue\TryLater` and
  `GiveUp` with the one-second-to-one-day bound, and the `errors` entry's new field. Its Memory
  paragraph names the field.
- [ ] `docs/rules/concurrency/queue-four-members.md:1`: `status` returns `?Core\Queue\JobStatus`, with
  its methods and `Core\Queue\AttemptError`'s, and what it spends.
- [ ] `docs/rules/testing/a-test-reads-its-logs-and-mail.md:7`: `Core\Test::answerMail` and `lost`.
- [ ] `docs/ground-rules.md` has a line for the new rule and the changed lines match.
  `bun nv rules --check` is green.

### 2. Core\Mail::send throws a Core\Mail\SendError that says whether to retry

**Split:** one session. Every file is in the goal's `context` and this stage's.

- [ ] `crates/nvs-hir/src/errors.rs:105`'s `TREE` gains `("Core\\Mail\\SendError", Some("IOError"))`,
  and `OWN_PROPERTIES` (`crates/nvs-hir/src/errors.rs:180`) its row in the decided order. The enum
  `Core\Mail\SendError::Kind` is registered the way `Core\Db\DbError::Kind` is.
  `crates/nvs-types/src/error_lib.rs:112` types the properties.
- [ ] `crates/nvs-stdlib/src/mail/smtp.rs`: `expect` (`:339`) and `reply` (`:357`) keep the code, and
  each failure builds a `SendError` of the kind the table says: the greeting (`:216`), `MAIL FROM`
  (`:798`), the recipients and their split into 4xx and 5xx (`:800`-`:822`), `DATA` (`:823`), the
  body write (`:826`) and the reply after the final `.` (`:835`). The TLS, `STARTTLS`, `AUTH` and
  `SIZE` failures are `Rejected`. A closed connection or timeout reading `:835` is `Unknown`.
- [ ] The enhanced status is read from the reply's last line when it starts with `2.`, `4.` or `5.`
  and three numbers (RFC 3463). Otherwise `status` is `null`.
- [ ] The message: what the server said, "Nothing was sent." or "The mail may have been delivered.",
  and for `TryLater` "A queued job tries again in 5 minutes." The words follow AGENTS.md § *Text an
  end user reads*.
- [ ] `crates/nvs-stdlib/src/mail/mod.rs:651`'s `IOError` card becomes a `Core\Mail\SendError` card that
  names the three kinds and what the queue does with each.
- [ ] The Rust tests the check `send-error` names, in a `mod send_error` beside the existing SMTP tests
  (`crates/nvs-stdlib/src/mail/smtp.rs:840`).

### 3. a queued job's retry follows the error's retryAfter, and a give-up dead-letters at once

- [ ] `crates/nvs-hir/src/errors.rs:105`: `Core\Queue\TryLater` and `Core\Queue\GiveUp` under
  `RuntimeError`. `TryLater` has the property `retryAfter`, set from `after`. A program can build both,
  and `after` outside one second to one day throws a `RuntimeError`.
- [ ] `crates/nvs-runtime/src/host.rs:400`'s `Failure` gains `retry`, filled on the child's side from a
  thrown `Core\Mail\SendError`, `Core\Queue\TryLater` or `Core\Queue\GiveUp`.
- [ ] `crates/nvs-cli/src/worker.rs:1751`'s `report`: a `GiveUp` takes the dead-letter branch
  (`:1784`) whatever `exhausted` says. An `After` computes `due_at` (`:1821`) with a new
  `nvs_stdlib::queue::retry_after_hint` beside `retry_at` (`crates/nvs-stdlib/src/queue.rs:1334`), by
  the decided formula.
- [ ] `errors_after` (`crates/nvs-cli/src/worker.rs:1715`) and `dead_errors`
  (`crates/nvs-stdlib/src/queue.rs:1274`) write `retryAfter` or `giveUp` into the entry.
- [ ] The Rust tests the check `retry-hint` names, in a `mod retry_hint` in `worker.rs`'s tests
  (`crates/nvs-cli/src/worker.rs:2446`) and `queue.rs`'s (`crates/nvs-stdlib/src/queue.rs:6675`).
- [ ] The conformance case `tests/conformance/core/queue-a-job-says-try-later-or-give-up.nvst:1`.

### 4. Core\Queue::status shows the next run and the last error

- [ ] `Core\Queue\JobStatus` and `Core\Queue\AttemptError` as `Core` classes, next to `Core\Queue\Stats`
  in `crates/nvs-stdlib/src/queue.rs`.
- [ ] `STATUS_POSTGRES`, `STATUS_MYSQL`, `STATUS_SQLITE` and `STATUS_SQLSERVER`
  (`crates/nvs-stdlib/src/queue.rs:2011`) select `attempts`, `max_attempts`, `run_at`, `failed_at` and
  `errors` beside the state, still in one statement over both tables.
- [ ] `nvs_core_queue_status` (`crates/nvs-stdlib/src/queue.rs:5321`) builds the `JobStatus`, with the
  last `errors` entry as `AttemptError` and its message `tainted`. The method entry (`:2370`) and its
  card `STATUS_DOC` (`:2609`) say the new return type.
- [ ] Every caller of `status` in the tree compiles against the new type: the examples under
  `docs/examples/core/Queue/status/`, the conformance cases that call it, and the website snippets.
  An `Explore` subagent lists them first.
- [ ] The conformance case `tests/conformance/core/queue-status-shows-the-next-run-and-the-last-error.nvst:1`:
  a job that threw `TryLater` shows `Pending`, one attempt, a `nextRunAt` at least the wait away, and the
  error. A dead job shows `failedAt` and its last error.

### 5. Core\Test::answerMail makes the next send fail in a test

- [ ] `Core\Test::answerMail` in `crates/nvs-stdlib/src/test.rs` beside `answerHttp` (`:892`), with its
  card. The answer is kept per test in `crates/nvs-runtime/src/test_records.rs:98`'s store and is
  freed with the test.
- [ ] `crates/nvs-stdlib/src/mail/mod.rs:1262`'s capture branch takes the answer, if there is one, and
  throws the `SendError` stage 2's classifier builds from that reply. The mail is not kept.
- [ ] The conformance case `tests/conformance/core/mail-an-answered-reply-throws-its-send-error.nvst:1`:
  `451 4.7.1` gives `TryLater` with five minutes, `550 5.1.1` gives `Rejected`, `lost: true` gives
  `Unknown`, and the send after them is captured as before.

### 6. the examples, the feature proofs and the website

**Split:** the example folders and their `about.md` go to writing subagents, one per folder, once
stages 2 to 5 have landed. The session writes the website pages and `changes.json` itself.

- [ ] `docs/examples/core/Mail/send/05-the-mail-server-asks-to-try-later.nvs:1` and its `.out`: a send
  that gets `451 4.7.1`, caught, printing `kind` and `retryAfter`. An example has no failing server,
  so it gets the reply the way the `Core\Test` examples get theirs, through `Core\Test::answerMail`.
  If no example can run under a test, the example is a `.nvst` case shown on the page instead. Record
  which one landed. `docs/examples/core/Mail/send/about.md` gets two or three sentences on `SendError`.
- [ ] Examples for `Core\Queue\TryLater`, `Core\Queue\GiveUp`, `Core\Queue::status`'s new return,
  `Core\Test::answerMail` and `Core\Mail\SendError`, in the folders `bun nv proofs --owed --goal
  mail-try-later` names.
- [ ] One attack: a job throws `TryLater` with an `after` of a year, and the build throws. One bench:
  `Core\Queue::status` on a job with a full `errors` array, with its growth.
- [ ] `website/src/content/docs/guides/how-to-use/sending-mail.mdx:159`'s background section says what
  a `451` does in a queued job and shows `status` with `nextRunAt`. Its "Do and don't" line (`:212`)
  is reread. `website/src/content/docs/guides/testing/test-doubles.mdx:50` shows `answerMail`.
- [ ] `website/src/data/changes.json` entries: new `Core\Mail\SendError`, changed `Core\Mail::send`,
  new `Core\Queue\TryLater`, new `Core\Queue\GiveUp`, changed `Core\Queue::status`, new
  `Core\Queue\JobStatus`, new `Core\Queue\AttemptError`, new `Core\Test::answerMail`. `bun nv site
  --check stale changes review` is green.
- [ ] `bun nv proofs --owed --goal mail-try-later` names nothing.

### 7. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Nothing is built yet. The decisions above are settled. The goal came from a design talk with the user
on 2026-12-03 about mail servers that reply `451`.

### Next

Stage 1: the new rule fragment and the four changed ones, then stage 2 in the next session.

### Backlog
