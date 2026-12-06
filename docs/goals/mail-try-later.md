---
looper: 1
title: "a mail server's try-later is retried by the queue"
summary: "Reached when Core\\Mail::send throws a Core\\Mail\\SendError whose kind and retryAfter say whether to retry, a queued job waits at least retryAfter after an error that has one and dead-letters at once after one that says give up, Core\\Queue::status shows the next run and the last error, Core\\Test::answerMail makes a send fail in a test, each mail account keeps to its [mail.<name>.limits] across the deployment, a throttle reply pauses every send of the account and it restarts slowly, and the examples, about.md and website say so."
context: [crates/nvs-stdlib/src/mail/smtp.rs, crates/nvs-hir/src/errors.rs, crates/nvs-cli/src/worker.rs, crates/nvs-stdlib/src/queue.rs, docs/rules/core-classes/mail-transport.md, docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md]
stages:
  - id: 1
    title: "the rules say what a failed send is and how the queue reads it"
    status: done
    context: [docs/rules/concurrency/queue-four-members.md, docs/rules/concurrency/a-job-between-attempts-is-pending.md, docs/rules/testing/a-test-reads-its-logs-and-mail.md, docs/rules/core-classes/ldap-error.md, docs/rules/core-api/core-classes-are-sealed.md, docs/rules/enums/an-enum-lives-in-the-class-that-uses-it.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "Core\\Mail::send throws a Core\\Mail\\SendError that says whether to retry"
    status: done
    context: [crates/nvs-stdlib/src/mail/mod.rs, crates/nvs-stdlib/src/mail/pool.rs, crates/nvs-runtime/src/throwable.rs, crates/nvs-types/src/error_lib.rs]
  - id: 3
    title: "a queued job's retry follows the error's retryAfter, and a give-up dead-letters at once"
    status: done
    context: [crates/nvs-runtime/src/host.rs, crates/nvs-stdlib/tests/queue.rs]
  - id: 4
    title: "Core\\Queue::status shows the next run and the last error"
    status: done
    context: [docs/examples/core/Queue/status/]
  - id: 5
    title: "Core\\Test::answerMail makes the next send fail in a test"
    status: done
    context: [crates/nvs-stdlib/src/test.rs, crates/nvs-stdlib/src/test/records.rs, crates/nvs-runtime/src/test_records.rs, crates/nvs-stdlib/src/mail/mod.rs]
  - id: 6
    title: "a mail account keeps to its [mail.<name>.limits] in one server process"
    status: done
    context: [crates/nvs-config/src/mail.rs, crates/nvs-config/src/tree.rs, crates/nvs-config/src/default.toml, crates/nvs-stdlib/src/mail/mod.rs, crates/nvs-stdlib/src/mail/pool.rs]
  - id: 7
    title: "the limits and the pause are counted across servers in [cache.shared]"
    status: done
    context: [crates/nvs-stdlib/src/ratelimit.rs, docs/rules/core-classes/ratelimit-gcra.md, docs/rules/core-classes/ratelimit-unreachable-store-throws.md, crates/nvs-stdlib/src/mail/mod.rs]
  - id: 8
    title: "a throttle reply pauses every send of the account, and it restarts slowly"
    status: done
    context: [crates/nvs-stdlib/src/mail/mod.rs, crates/nvs-stdlib/src/mail/pool.rs]
  - id: 9
    title: the examples, the feature proofs and the website
    status: done
    context: [docs/agent/prose.md, docs/examples/core/Mail/send/, docs/examples/core/Queue/push/, website/src/content/docs/guides/how-to-use/sending-mail.mdx, website/src/content/docs/guides/testing/test-doubles.mdx, website/src/data/changes.json]
  - id: 10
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
    run: [cargo, test, --lib, --bin, nvs, retry_hint]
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
  - id: mail-limits
    stage: 6
    name: "an account's sends never pass a [mail.<name>.limits] value in any window, a short wait waits, a long one throws TryLater until the slot, and the connection count holds across cores"
    run: [cargo, test, --lib, mail_limits]
    tests: [every_limits_key_is_checked_at_boot, the_count_never_passes_a_limit_in_any_window, a_send_within_acquire_of_a_free_slot_waits, a_send_further_from_a_free_slot_throws_try_later_until_it, a_recipients_limit_counts_each_address, two_blocks_on_one_account_share_one_count, the_connection_count_holds_across_cores, an_account_with_no_limits_keeps_four_connections_per_process]
    timeout: 1800
  - id: mail-limits-shared
    stage: 7
    name: "with [cache.shared], two processes share one count, one connection count and one pause, a dead process's connections expire, and an unreachable store throws TryLater"
    run: [cargo, test, --lib, mail_limits_shared]
    tests: [two_processes_share_one_count_through_the_shared_store, two_processes_share_one_connection_count, a_dead_process_s_connections_expire, a_pause_reaches_every_process, an_unreachable_store_throws_try_later_for_one_minute]
    timeout: 1800
  - id: mail-pause
    stage: 8
    name: "a throttle reply about the sender pauses every send of the account without a connection, a recipient's 4xx pauses nothing, and the account restarts at half its rate and climbs back"
    run: [cargo, test, --lib, mail_pause]
    tests: [a_greeting_421_pauses_every_send_of_the_account, a_4xx_after_the_message_pauses_the_account, a_recipient_4xx_pauses_nothing, a_send_during_a_pause_opens_no_connection, after_a_pause_the_account_sends_at_half_its_rate, the_rate_climbs_back_while_no_throttle_comes, a_configured_limit_caps_the_climb, a_pause_and_its_end_are_logged, a_test_s_pause_ends_with_the_test]
    timeout: 1800
  - id: proofs
    stage: 9
    name: "every feature this goal reached owes no feature proof"
    run: [bun, nv, proofs, --gate, --goal, mail-try-later]
    timeout: 1800
  - id: close
    stage: 10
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
- Nothing paces mail. A loop of sends goes as fast as the relay accepts. The pool's `max = 4` is per
  core (`crates/nvs-config/src/mail.rs:341`), so an 8-core server opens up to 32 connections to one
  relay. Providers limit each account by messages or recipients per time and by connections. Microsoft
  365 allows 30 messages a minute and 10,000 recipients a day per mailbox, and replies `554 5.2.0` past
  the daily one. Amazon SES counts recipients per second and per rolling 24 hours. Going past them gets
  throttle replies, then a temporary block. A throttle on one message does not slow the others.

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
- **A throttle reply about the sender pauses every send of the account**, to any recipient, for the
  reply's `retryAfter`. The account is `host` + `user`, or `host` + `from` for a block with no sign-in,
  so two blocks on one mailbox share one pause and one count. A 4xx to one `RCPT TO` pauses nothing.
  During the pause, `send` throws `TryLater` at once and opens no connection.
- **After a pause, the account restarts at half its rate** and speeds up again while no throttle comes.
- **The operator can write the provider's limits** in an optional `[mail.<name>.limits]` table. The keys
  are `messages_per_` and `recipients_per_`, each with `second`, `minute`, `hour` or `day`, and
  `connections`. A program never sees or sets them.
- **A connection cap per server process.** With no `connections` written, an account keeps at most 4
  connections per server process, across all its cores.
- **The limits, the connection count and the pause cover the whole deployment** through
  `[cache.shared]` when it is configured, the store `Core\RateLimit::consume` counts in. Without it,
  each server process counts alone, and the docs and the startup log say so.
- **No provider's numbers in the binary.** The website gives example settings for Microsoft 365, Amazon
  SES and Google Workspace, marked as values to check against the account.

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
- **`Core\Queue::status` returns `?Core\Queue\JobStatus`** in place of `?Core\Queue\State`. Pre-alpha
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
- **Which replies pause the account.** A `421` at the greeting or to any command, a 4xx to `EHLO`,
  `AUTH`, `MAIL FROM` or `DATA`, a 4xx after the final `.`, and a refused connection. The pause is the
  error's `retryAfter`, five minutes, and a second throttle within one pause doubles it, up to one hour.
  Fallback: a reply the table does not name pauses nothing.
- **Each limit counts the last whole window, in 60 slices.** "10,000 a day" is never more than 10,000
  in any 24 hours, the way Amazon SES counts. A token bucket or `Core\RateLimit`'s GCRA admits up to
  twice the limit in one window after a full burst, so neither is used. A slice is counted whole until it
  leaves the window, so the count can be early but never over. What it spends: 60 counters per limit
  per account, set by the configuration, never by traffic.
- **When a limit is full**, the send waits if the next free slot is within the pool's `acquire` (5 s by
  default). Otherwise it throws `SendError` with kind `TryLater`, code `0` and `retryAfter` set to the
  time until the slot. Its message names the limit, such as "the account of block `office` reached
  `messages_per_minute = 30`". A full daily limit gives a wait of at most a day, inside `TryLater`'s
  bound.
- **A recipients limit counts each address of `to`, `cc` and `bcc`** before `MAIL FROM`, and a send
  whose recipients alone are over the limit throws a `RuntimeError` at once, since no wait helps it.
- **A connection counts while it is open**, including the 30 seconds a kept session waits for the next
  send (`crates/nvs-stdlib/src/mail/pool.rs:37`). A send that gets no connection within `acquire`
  throws `TryLater` with 30 seconds. The `[mail.<name>.pool] max` per core stays as it is. The
  per-process cap is a second bound on top.
- **In `[cache.shared]`**, one script call per send reads the pause, checks every limit and takes the
  slots, the way `crates/nvs-stdlib/src/ratelimit.rs:498`'s `SCRIPT` runs GCRA, on the store's clock. A
  connection is a lease in the store that ends when the session closes, or by itself after the pool's
  `lifetime` plus the block's `timeout`, so a crashed process frees its connections. The keys are
  scoped by app and hold a hash of the account, never the user name. An unreachable store throws
  `TryLater` with one minute, following `rule:core-classes/ratelimit-unreachable-store-throws`: a limit
  that quietly stops limiting is worse than a delay. Fallback, if one script cannot check every limit
  within the store's script limits: one call for the pause and the limits and one for the connection.
- **The slow restart.** A throttle sets the account's rate to half the sends it made in the minute
  before it, at least one a minute. Each minute without a throttle raises it by a quarter, until the
  configured limits or no limit at all. This rate is kept with the pause, in the process or in
  `[cache.shared]`.
- **A pause is logged**: one `warning` record when an account pauses, naming the block, the reply and
  the end time, and one `info` record when it ends. The operator sees it in the log and the debug
  viewer without any code.
- **Under `nvs test`**, the pause and the counts belong to the test and end with it. Captured mail
  counts nothing, because it opens no connection.

- **Settled in stage 1.** `answerMail` keeps a list, not a table: each call adds one answer, each
  send takes the oldest one left, and sends capture again once none is left. Mail has no URL to key a
  table on. A failed `[mail] oauth_token_url` fetch is a `SendError` too: `Rejected` for a 4xx from
  the token server, `TryLater` for a 5xx, a timeout or no connection. The two new rules are
  `designed` with this goal as owner; stage 9 sets them `shipped` and fills `guardedBy`.

- **Settled in stage 2.** A `SendError` a program builds with `new` starts at kind `Unknown`, `code`
  `0`, an empty `rejected` and a `null` `retryAfter` and `status`: it says nothing about a retry, and
  `Unknown` is the kind with no wait. The ordinals are `TryLater` 0, `Rejected` 1, `Unknown` 2.
  `status` is `?tainted string`, because a server wrote it. For a recipient list, `code` and
  `status` come from the first 5xx refusal, or the first refusal when none is a 5xx, and `rejected`
  holds the bare addresses (the message keeps each server reply). A failed name lookup of the relay
  is `TryLater`. A full per-core pool (`[mail.<name>.pool] max`) is `TryLater` with 30 seconds, the
  wait the rule gives a connection not given within `acquire`. Bytes after the `STARTTLS` 220 and a
  reply that is not SMTP before the final `.` are `TryLater` by the fallback. A missing `SMTPUTF8`
  is `Rejected`. A write failure on the body is `TryLater`, and from the first byte of the final
  `.` it is `Unknown`. The builder is `crates/nvs-stdlib/src/mail/send_error.rs`, which every later
  stage that throws a `SendError` uses (`SendError::of(kind)`, `.wait`, `.fault(text)`).

- **Settled in stage 3.** `new` landed, so no `::of` fallback. `after` goes in the options bag like
  `previous`: `new Core\Queue\TryLater('…', {after: Core\Time\Duration::minutes(10)})`. It is
  optional. Without it, `retryAfter` is `null` and the job keeps the ordinary ladder. The synthesized
  constructor calls the row-less helper `nvs_stdlib::queue::TRY_LATER_AFTER_SYMBOL` before any slot
  is written, and the helper throws the `RuntimeError`. Only the three `Core` classes give a hint
  (`nvs_runtime::Thrown::retry`): they are sealed, so the class name is the test. A program's own
  class with a `retryAfter` gives none, because reading a property by name on an arbitrary layout
  costs a lookup on every failed job. The hint crosses in milliseconds, rounded up.
  `nvs_stdlib::queue::dead_errors` keeps its four arguments for its many callers, and
  `attempt_errors` is the same with the hint. The worker's choice is the pure `next_after`.

- **Settled in stage 4.** `Core\Queue::status` returns a non-null `Core\Queue\JobStatus`. Today's
  answer for a deleted or forged id is a `RuntimeError`, not `null`, so it stays an error, and a
  `?` return would make every caller test for a `null` that never comes. `attempts()` and
  `maxAttempts()` are `uint`, like `Core\Queue\Stats`' counts. `AttemptError::startedAt()` is a
  non-null `Instant`. An `errors` document `status` cannot read (not an array, or a last entry
  without `at`, `class` or `message`) gives `lastError()` `null` and no error, because the state is
  the part a caller always needs. `errorClass()` is a clean `string`, `message()` is `tainted`. The
  queue's `Counted` reader (`crates/nvs-stdlib/src/queue.rs`) now keeps text columns beside the
  integers, empty for every statement but `status`.

- **Settled in stage 5.** The list is `nvs_runtime::test_records::MailAnswer` (`Reply(line)` or
  `Lost`) in `TestRecords`, and the helper and card are in `crates/nvs-stdlib/src/test/records.rs`
  beside `sentMail`; `test.rs` holds only the method row. `$reply` is one line starting with a 4xx
  or 5xx code (`crate::mail::answer_code`); a 2xx, a line break or no code throws `LogicError` at
  the call, because no send could meet it. With `lost: true`, `$reply` must be `''`. Outside
  `nvs test` (no test records) the call throws `LogicError`. The thrown error is
  `send_error::answered`, the same `SendError` and message as that reply after the final `.` in
  `smtp.rs`. The answer is taken before the capture branch, so it fails a send on a
  `capture = true` block in a test too. No `Core\Mail\SendError`'s `rejected` comes from an answer.

- **Settled in stage 6.** The table is `MailLimits` in `tree.rs`, its values `i64` so a `0` or a
  negative reaches `nvs_config::mail::limits_for` and gets an `E0601` that names the key; a string or
  an unknown key fails at parse. `limits_for` returns `Limits { windows: Vec<Limit>, connections }`
  and is the one reader, at boot and per send. A window keeps 61 counters, not 60: the window
  `(now - length, now]` touches the current slice and the 60 before it, and a slice is
  `ceil(length / 60)`. The rule fragment says so. A free place's wait is exact, so a full daily limit
  can give up to a day plus one slice. The account key is `host\0user\0<user>` or
  `host\0from\0<from>` in memory; stage 7 hashes it for the store. The slots are taken before the
  name lookup, and a send that then fails keeps them counted (early, never over). The connection
  place is an RAII `account::Connection` taken in `pool::deliver` only when a session is opened, and
  kept in `pool::Kept`, so it frees when the pool drops the session. A core cannot wake a task on
  another core (`nvs_runtime::host::Waker` is not `Send`), so a send waiting for a connection polls
  every 50 ms (`CONNECTION_POLL`), up to `acquire`. A send waiting for a limit parks until the exact
  free instant. Two blocks on one account each check their own limits against the shared counts.
  `[mail.<name>.limits] connections` has a `defaults.rs` row (`MAIL_CONNECTIONS = 4`).

- **Settled in stage 7.** The store side is `crates/nvs-stdlib/src/mail/shared.rs`: one Lua
  `SCRIPT` with four steps (`take`, `connect`, `release`, `pause`), over one hash per account,
  because the store client's `eval` sends one key and a multi-key script is declined. So the
  fallback of two calls was not needed for the limits; a connection is a second call only when a
  session opens. The key is `nvs:mail:` and the SHA-256 of `cache::application` and
  `account::key`. Only a **written** `connections` is counted in the store
  (`Limits::connections_written`); the default 4 stays per process, because a fleet nobody
  configured must not share 4. A lease is ended by a queued release (`shared::released`) that
  the core's next store call sends first (`shared::drain`), because a `Connection` dropped inside
  the runtime's pool must not park; the lease's own end (`lifetime + timeout`) covers the rest. A
  send asks no `cache.shared` grant (`cache::open_for_runtime`), as `[queue] connection` asks none:
  the count is the operator's. With the store configured, every send takes one round trip, for
  the pause, even with no limits written. A paused account is `account::Take::Paused`, which
  `take_slots` throws as `TryLater` with the time left before any connection. The startup log is
  `nvs_stdlib::mail_limits_notes`, written by `serve.rs`'s `mail_limits` as `info` records.

- **Settled in stage 8.** The SMTP code marks a throttle on the send's `Endpoint`
  (`throttled`, a `RefCell<Option<String>>` holding what the server did), because a `Fault` has no
  room for it and a thread-local would mix two tasks on one core. `Session::refused` keeps the last
  refused reply, and `smtp::throttled` reads it at each call site: any 4xx to the greeting, `EHLO`,
  `AUTH`, `MAIL FROM`, `DATA` and after the final `.`, a `421` to `STARTTLS` or to a `RCPT TO`, and
  a refused connection. `RSET` marks nothing. `send` sets the pause after `pool::deliver` fails
  (`mod.rs`, `pause`), in the store or, when the store does not answer, in the process.
  "Within one pause" means before the pause's end plus its length, so the first sends after a pause
  can double it. A pause is never shortened. The climb's ceiling is the smallest
  `messages_per_second` (times 60) or `messages_per_minute`; an hour or day limit is no ceiling.
  With none, the ceiling is the sends of the minute before the throttle. Every send counts the
  account's last minute (`Account::sent`, the store's window `q`), even with no limits, and the
  process table now takes its lock on every send. The `info` record is written by the first send
  taken after the pause (`Take::Resumed`), the `warning` by the send that met the throttle; the end
  time is UTC from `jiff`. Under `nvs test`, `TestRecords::pause_mail` keeps the test's pauses, and
  any 4xx answer pauses. The store's `pause` step is `Replay::OnlyIfUnsent`, since a replay would
  double twice. The store's restart state ends when its hash expires (61 s after the last send at
  least).

- **Settled in stage 9.** The `Core\Mail::send` example is a `proof: test` example through
  `Core\Test::answerMail`, not a `.nvst`. **An answer is taken before the test's pause is read**
  (`mod.rs`), because the test asked for each answer; the pause then applies once the answers run
  out, so a send after a `4xx` answer throws the pause and one after a `5xx` is kept. The mail
  config examples are one folder, `docs/examples/config/mail-limits/`: no `[mail]` key is a roster
  feature, so `proofs --owed` names none. `Core\Config::get` reads a limit, as it reads every
  operator key, and only `set` is refused; the website says so. The 1,000-send limits attack and the
  limit-check bench are not `.nvs` files: captured mail counts nothing, and a send to no server
  pauses the account at once, so no program reaches the window count without a mail server.
  `the_count_never_passes_a_limit_in_any_window` is the proof, and the count is 61 counters per
  limit whatever the traffic. `Core\Queue::status` reads only the last `errors` entry
  (`queue.rs`, `last_entry`, borrowed slices), but the column read still grows with the job's
  attempts, so `benches/members/core/Queue/status.nvs` is `complexity linear` with a
  `status.scale.nvs` ramp. The reader caps the message at `MESSAGE_CAP` again and gives `null` for
  a negative `retryAfter`, since a hand-written row can hold either. An uncaught `TryLater` or
  `GiveUp` adds one sentence to its message (`Thrown::queue_note`, read in `floor::uncaught`) that
  is true inside and outside a job, so the record needs no knowledge of where it was thrown.
  `changes.json` names the limits and the per-process cap under `Core\Mail::send`, the feature they
  change.

- **Settled in stage 10.** `Core\Queue::State` is now `Core\Queue\State`, because `Core\Queue` and
  `Core\Queue\JobStatus` both use it (`rule:enums/an-enum-lives-in-the-class-that-uses-it`,
  `enum_owners`). Pre-alpha keeps no old name; `changes.json` has a breaking entry with `instead`.
  `TryLater`'s synthesized constructor stays in every program like every error constructor
  (`nvs_ir::lower`), and `core_calls_both_ways` skips the synthesized constructors: making it
  conditional would track construction through the class table to save one function per unit.

**Lanes:** one lane. Stages 2, 3 and 5 all write `crates/nvs-hir/src/errors.rs`, stages 3 and 4 both
write `crates/nvs-stdlib/src/queue.rs`, and stages 2, 5, 6, 7 and 8 all write
`crates/nvs-stdlib/src/mail/mod.rs`.

## Stages

### 1. the rules say what a failed send is and how the queue reads it

- [x] A new fragment `docs/rules/core-classes/mail-send-error.md:1`: `Core\Mail\SendError`, its
  properties, the kind table from § *Standing decisions*, the error message, what stays a
  `RuntimeError`, and Declined: a retry inside `send`, an opt-in retry option, a `[mail]` setting for
  the wait, and a warning on `send` outside a job, each with its reason above.
- [x] `docs/rules/core-classes/mail-transport.md:28`'s rejected-recipient sentence and the `IOError`
  sentences cite the new rule.
- [x] `docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md:1` gains the hint: the
  wait formula, the one-hour stop, the dead-letter at once after a give-up, `Core\Queue\TryLater` and
  `GiveUp` with the one-second-to-one-day bound, and the `errors` entry's new field. Its Memory
  paragraph names the field.
- [x] `docs/rules/concurrency/queue-four-members.md:1`: `status` returns `?Core\Queue\JobStatus`, with
  its methods and `Core\Queue\AttemptError`'s, and what it spends.
- [x] `docs/rules/testing/a-test-reads-its-logs-and-mail.md:7`: `Core\Test::answerMail` and `lost`.
- [x] A new fragment `docs/rules/core-classes/mail-account-limits.md:1`: the account and its key, the
  `[mail.<name>.limits]` keys, the 60-slice window, the wait or `TryLater`, the connection count and the
  per-process cap, the pause and which replies start it, the slow restart, the log records, the
  counting in `[cache.shared]` or per process, what each spends, and Declined: provider numbers in the
  binary, a token bucket or GCRA for the windows, a pause on a recipient's 4xx, and counting across
  servers through the database.
- [x] `docs/rules/core-classes/mail-transport.md:34`'s pool paragraph names the per-process cap and
  cites the new rule.
- [x] `docs/ground-rules.md` has a line for the new rule and the changed lines match.
  `bun nv rules --check` is green.

### 2. Core\Mail::send throws a Core\Mail\SendError that says whether to retry

**Split:** one session. Every file is in the goal's `context` and this stage's.

- [x] `crates/nvs-hir/src/errors.rs:105`'s `TREE` gains `("Core\\Mail\\SendError", Some("IOError"))`,
  and `OWN_PROPERTIES` (`crates/nvs-hir/src/errors.rs:180`) its row in the decided order. The enum
  `Core\Mail\SendError::Kind` is registered the way `Core\Db\DbError::Kind` is.
  `crates/nvs-types/src/error_lib.rs:112` types the properties.
- [x] `crates/nvs-stdlib/src/mail/smtp.rs`: `expect` (`:339`) and `reply` (`:357`) keep the code, and
  each failure builds a `SendError` of the kind the table says: the greeting (`:216`), `MAIL FROM`
  (`:798`), the recipients and their split into 4xx and 5xx (`:800`-`:822`), `DATA` (`:823`), the
  body write (`:826`) and the reply after the final `.` (`:835`). The TLS, `STARTTLS`, `AUTH` and
  `SIZE` failures are `Rejected`. A closed connection or timeout reading `:835` is `Unknown`.
- [x] The enhanced status is read from the reply's last line when it starts with `2.`, `4.` or `5.`
  and three numbers (RFC 3463). Otherwise `status` is `null`.
- [x] The message: what the server said, "Nothing was sent." or "The mail may have been delivered.",
  and for `TryLater` "A queued job tries again in 5 minutes." The words follow AGENTS.md § *Text an
  end user reads*.
- [x] `crates/nvs-stdlib/src/mail/mod.rs:651`'s `IOError` card becomes a `Core\Mail\SendError` card that
  names the three kinds and what the queue does with each.
- [x] The Rust tests the check `send-error` names, in a `mod send_error` beside the existing SMTP tests
  (`crates/nvs-stdlib/src/mail/smtp.rs:840`).

### 3. a queued job's retry follows the error's retryAfter, and a give-up dead-letters at once

- [x] `crates/nvs-hir/src/errors.rs:105`: `Core\Queue\TryLater` and `Core\Queue\GiveUp` under
  `RuntimeError`. `TryLater` has the property `retryAfter`, set from `after`. A program can build both,
  and `after` outside one second to one day throws a `RuntimeError`.
- [x] `crates/nvs-runtime/src/host.rs:400`'s `Failure` gains `retry`, filled on the child's side from a
  thrown `Core\Mail\SendError`, `Core\Queue\TryLater` or `Core\Queue\GiveUp`.
- [x] `crates/nvs-cli/src/worker.rs:1751`'s `report`: a `GiveUp` takes the dead-letter branch
  (`:1784`) whatever `exhausted` says. An `After` computes `due_at` (`:1821`) with a new
  `nvs_stdlib::queue::retry_after_hint` beside `retry_at` (`crates/nvs-stdlib/src/queue.rs:1334`), by
  the decided formula.
- [x] `errors_after` (`crates/nvs-cli/src/worker.rs:1715`) and `dead_errors`
  (`crates/nvs-stdlib/src/queue.rs:1274`) write `retryAfter` or `giveUp` into the entry.
- [x] The Rust tests the check `retry-hint` names, in a `mod retry_hint` in `worker.rs`'s tests
  (`crates/nvs-cli/src/worker.rs:2446`) and `queue.rs`'s (`crates/nvs-stdlib/src/queue.rs:6675`).
- [x] The conformance case `tests/conformance/core/queue-a-job-says-try-later-or-give-up.nvst:1`.

### 4. Core\Queue::status shows the next run and the last error

- [x] `Core\Queue\JobStatus` and `Core\Queue\AttemptError` as `Core` classes, next to `Core\Queue\Stats`
  in `crates/nvs-stdlib/src/queue.rs`.
- [x] `STATUS_POSTGRES`, `STATUS_MYSQL`, `STATUS_SQLITE` and `STATUS_SQLSERVER`
  (`crates/nvs-stdlib/src/queue.rs:2011`) select `attempts`, `max_attempts`, `run_at`, `failed_at` and
  `errors` beside the state, still in one statement over both tables.
- [x] `nvs_core_queue_status` (`crates/nvs-stdlib/src/queue.rs:5321`) builds the `JobStatus`, with the
  last `errors` entry as `AttemptError` and its message `tainted`. The method entry (`:2370`) and its
  card `STATUS_DOC` (`:2609`) say the new return type.
- [x] Every caller of `status` in the tree compiles against the new type: the examples under
  `docs/examples/core/Queue/status/`, the conformance cases that call it, and the website snippets.
  An `Explore` subagent lists them first.
- [x] The conformance case `tests/conformance/core/queue-status-shows-the-next-run-and-the-last-error.nvst:1`:
  a job that threw `TryLater` shows `Pending`, one attempt, a `nextRunAt` at least the wait away, and the
  error. A dead job shows `failedAt` and its last error.

### 5. Core\Test::answerMail makes the next send fail in a test

- [x] `Core\Test::answerMail` in `crates/nvs-stdlib/src/test.rs` beside `answerHttp` (`:892`), with its
  card. The answer is kept per test in `crates/nvs-runtime/src/test_records.rs:98`'s store and is
  freed with the test.
- [x] `crates/nvs-stdlib/src/mail/mod.rs:1262`'s capture branch takes the answer, if there is one, and
  throws the `SendError` stage 2's classifier builds from that reply. The mail is not kept.
- [x] The conformance case `tests/conformance/core/mail-an-answered-reply-throws-its-send-error.nvst:1`:
  `451 4.7.1` gives `TryLater` with five minutes, `550 5.1.1` gives `Rejected`, `lost: true` gives
  `Unknown`, and the send after them is captured as before.

### 6. a mail account keeps to its [mail.<name>.limits] in one server process

- [x] `MailEndpoint` (`crates/nvs-config/src/tree.rs:1064`) reads the `limits` table, and `judge`
  (`crates/nvs-config/src/mail.rs:481`) checks each key at boot: a known key, a whole number of at least
  1, and no limits table on a `capture = true` block (`crates/nvs-config/src/mail.rs:560`).
  `crates/nvs-config/src/default.toml:948` documents the table under § *Text an end user reads*.
- [x] A new module `crates/nvs-stdlib/src/mail/account.rs:1`: the account key, the 60-slice windows, the
  connection count and the per-process cap, in one table per process keyed by account. Its module doc
  says what it spends.
- [x] The send path (`crates/nvs-stdlib/src/mail/mod.rs:1355`, before `pool::deliver`, and the lease at
  `:1385`) takes the slots and a connection, waits within `acquire`, or throws `TryLater` with the
  wait. `crates/nvs-stdlib/src/mail/pool.rs:70` gives the connection back when a session closes.
- [x] The Rust tests the check `mail-limits` names, in a `mod mail_limits` in `account.rs`.

### 7. the limits and the pause are counted across servers in [cache.shared]

- [x] A store script beside `crates/nvs-stdlib/src/ratelimit.rs:498`'s `SCRIPT`, called from
  `account.rs`, that reads the pause, checks the limits and takes the slots in one call on the store's
  clock, and a connection lease that ends with the session or by itself.
- [x] `account.rs` uses the store when `[cache.shared]` is configured and its own table otherwise. The
  startup log says once which one each account with limits uses.
- [x] An unreachable store throws `TryLater` with one minute.
- [x] The Rust tests the check `mail-limits-shared` names, in a `mod mail_limits_shared`, against the
  store the existing `consume_is_gcra_over_the_shared_store` test uses
  (`crates/nvs-stdlib/src/ratelimit.rs:1024`).

### 8. a throttle reply pauses every send of the account, and it restarts slowly

- [x] Stage 2's classifier marks the replies that pause the account. The send path sets the pause in
  `account.rs`, in the process or in the store, and doubles it on a second throttle within one pause.
- [x] A send to a paused account throws `TryLater` with the time left and opens no connection.
- [x] The slow restart: the rate after a pause, the quarter added each quiet minute, and the configured
  limits as its ceiling.
- [x] The two log records, written with the log's own writer so they reach `[log] target` and the
  debug viewer.
- [x] Under `nvs test`, `Core\Test::answerMail('421 …')` pauses the account for that test only.
- [x] The Rust tests the check `mail-pause` names, in a `mod mail_pause`.

### 9. the examples, the feature proofs and the website

**Split:** the example folders and their `about.md` go to writing subagents, one per folder, once
stages 2 to 8 have landed. The session writes the website pages and `changes.json` itself.

- [x] `docs/examples/core/Mail/send/05-the-mail-server-asks-to-try-later.nvs:1` and its `.out`: a send
  that gets `451 4.7.1`, caught, printing `kind` and `retryAfter`. An example has no failing server,
  so it gets the reply the way the `Core\Test` examples get theirs, through `Core\Test::answerMail`.
  If no example can run under a test, the example is a `.nvst` case shown on the page instead. Record
  which one landed. `docs/examples/core/Mail/send/about.md` gets two or three sentences on `SendError`.
- [x] Examples for `Core\Queue\TryLater`, `Core\Queue\GiveUp`, `Core\Queue::status`'s new return,
  `Core\Test::answerMail` and `Core\Mail\SendError`, in the folders `bun nv proofs --owed --goal
  mail-try-later` names.
- [x] Examples for the `[mail.<name>.limits]` settings in `docs/examples/config/`, one folder per key
  as the other `[mail]` keys have, as `bun nv proofs --owed` names them.
- [x] Attacks: a job throws `TryLater` with an `after` of a year, and the build throws. A loop of 1,000
  sends on an account with `messages_per_minute = 30` sends 30 in any minute and throws `TryLater` for
  the rest. Benches: `Core\Queue::status` on a job with a full `errors` array, and a send's limit check
  with every limit key set, each with its growth.
- [x] A section in `website/src/content/docs/guides/how-to-use/sending-mail.mdx` on provider limits:
  what the limits table does, the pause, and example settings for Microsoft 365, Amazon SES and Google
  Workspace, each marked as a value to check against the account. Without `[cache.shared]`, it says
  each server counts alone.
- [x] `website/src/content/docs/guides/how-to-use/sending-mail.mdx:159`'s background section says what
  a `451` does in a queued job and shows `status` with `nextRunAt`. Its "Do and don't" line (`:212`)
  is reread. `website/src/content/docs/guides/testing/test-doubles.mdx:50` shows `answerMail`.
- [x] `website/src/data/changes.json` entries: new `Core\Mail\SendError`, changed `Core\Mail::send`,
  new `Core\Queue\TryLater`, new `Core\Queue\GiveUp`, changed `Core\Queue::status`, new
  `Core\Queue\JobStatus`, new `Core\Queue\AttemptError`, new `Core\Test::answerMail`, new
  `[mail.<name>.limits]`, changed `[mail.<name>.pool]` (the per-process cap). `bun nv site --check
  stale changes review` is green.
  - [x] the ten entries are written, and `--check changes` is green
  - [x] every text `bun nv site --review` lists is read by a `reader`, fixed and stamped (prose.md § *A newcomer reads it*)
  - [x] `--check stale` and `--check review` are green
- [x] `bun nv proofs --owed --goal mail-try-later` names nothing.
  - [x] every example, attack, about, intro and test it named is written
  - [x] after the last text edit, `bun nv relink --build` and `bun nv proofs --record-perf --goal mail-try-later --nvs target/release/nvs.exe`, then `bun nv proofs --gate --limit 0` is green

### 10. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.
  - [x] `looper verify` is green, after the reds of five goals were fixed
  - [ ] `bun nv close --goal mail-try-later` is green
  - [ ] `bun nv verify --doc` and `bun nv ci --check` are green

## Handoff

### State

Stages 1 to 9 are done. In stage 10, this goal is **the chain's full gate**, and `looper verify` is
**green** over after-response-output, class-values, contains-index, ignore-case and this goal.
That took four runs. What was fixed, all in one commit:

- The rendered `docs/rules/core-classes.md`, and rustfmt over `mail/` and `queue.rs`.
- Tests left behind by earlier goals. The `Str::replace`/`replaceAll` rows in `in_place.rs` and
  `allocation_policy.rs` now pass `ignoreCaseByLetter`. In `router.rs`, the fake's `shape` names a
  class value: since class-values, a static handler's receiver is the class. `contains-index`'s
  constant arrays needed new nvs-ir fixtures and snapshots, `install_in` in
  `crates/nvs-codegen/tests/arrays.rs`, and padding dropped in `function_keys.rs`.
  `nvs_array_constant` gained the panic-lint deny.
- This goal's rosters. `JobStatus` and `AttemptError` now have rows in `added_slot` (`RESERVED`),
  `NEEDS_NONE`, ext_world `REFUSED` and the tainted-answer roster, and `errorClass` has a reason
  sentence. The `STARTTLS` test now reads the `SendError`. `answerMail` is not an assertion, and
  the count in `test.rs` is now 16. Four new `.nvst` cases bring every member to three cases. The
  fmt corpus was reformatted, and three `.lspt` expectations were updated.
- `Core\Queue::State` is now `Core\Queue\State` (see Standing decisions, stage 10): 35 programs
  and every text changed, with a breaking `changes.json` entry. Every text is restamped, and
  `site --check stale review changes` was green before the close.

**The store script is still unrun here** (no Redis). The first CI run is the first real run of the
Lua script; if a `mail_limits_shared` case is red, the script is the suspect.

**The store script is still unrun here** (no Redis). The first CI run is the first real run of the
Lua script; if a `mail_limits_shared` case is red, the script is the suspect.

### Next

The verify is green, so do not run it again unless a fix below touches Rust. Then
`bun nv close --goal mail-try-later` was red in three checks, which are all that is left:

1. **owners**: `rule:core-classes/mail-account-limits` and `rule:core-classes/mail-send-error`
   are still `designed`. Set both to `shipped` and fill `guardedBy` with the acceptance tests
   (`bun nv owners --closes mail-try-later` checks this; stage 9 meant to do it).
2. **goal proofs**: perf is stale for every `Core\Queue` member and for `Core\Mail\Address`
   (`queue.rs` and `mail/mod.rs` moved). Run `bun nv relink --build`, then
   `bun nv proofs --record-perf --goal mail-try-later --nvs target/release/nvs.exe`.
3. **website**:
   - 14 pages owe questions: `bun nv site --questions --owed core` and `--owed types`, then
     `--questions --stamp <url>` with `MSYS2_ARG_CONV_EXCL='*'`. The pages are JobStatus and its
     six methods, `AttemptError::startedAt` and `retryAfter`, `Test::answerMail`, `SendError`,
     `SendError::Kind`, `TryLater` and `GiveUp`.
   - `site syntax` names `Core\Mail\SendError`, `SendError::Kind`, `Core\Queue\TryLater` and
     `GiveUp` as uncovered. Add them to the `covers:` list of the syntax page that covers the
     error tree, next to `Core\Db\DbError`, and add `Core\Mail\SendError::Kind` to
     `syntax/values/enums.mdx`.
   - `site prose`: the paragraph at `guides/how-to-use/sending-mail.mdx:235` has 7 sentences and
     the bound is 6. Split it, then re-review and restamp that page.

Then `bun nv verify --doc` and `bun nv ci --check` (each red fixed) before `DONE`.

### Backlog

These came over from `ignore-case`, which is retired. None of them blocks this goal's stages.

- Nightly 47642876237 ran on `d5a5f4ef98` again, because nothing has been pushed since, and the sweep
  names its 21 reds. They are the same as push run 47588567711's: every Miri shard
  (`json.rs` `kept`, `stream.rs` `Consumer`, `alloc.rs` `malloc_trim`) is fixed by `192f0c62ee`
  on HEAD, and the rest are the two items below. The one new name is `proofs / windows-x86_64
  (part 1/2)`: one hostile proof failed (905 ok), and the failed-log does not name the file.
  Read its full log if a run on HEAD shows it again; the PDF bound below is the first suspect.
- Every exception's help card (`nvs agent show 'Core\Db\DbError'`, `Core\Mail\SendError`,
  `Core\Queue\TryLater`) lists its properties with no description. Two readers found the
  `TryLater` and `GiveUp` cards teach nothing. That is the shape of every error card, so a goal
  that gives the exception tree descriptions owns it, not this one.
- Push run 47588567711 (`d5a5f4ef98`) has reds that HEAD does not fix yet. Its Miri reds are fixed by
  `192f0c62ee`. Still open:
  - `asan`: `cargo test -p nvs-runtime --lib` passes all 662 tests, then LeakSanitizer reports one
    direct leak of 56 bytes at exit. The frames are unsymbolized. Reproduce it with ASAN in WSL and
    symbolize it.
  - `zero_growth` (`crates/nvs-cli/tests/zero_growth.rs:371`, `:504`) and `cold_memory`
    (`cold_memory.rs:1061`, `:1101`) fail on Linux x86_64, aarch64 and macOS, a different set of
    kinds on each. The deltas are +1203 in one kind and -1203 in the next, plus ±24, -19 and +64 bytes.
    `every_request_kind_grows_nothing` passes alone in WSL on HEAD. One allocation that lands in a
    different window each run looks like a timed or first-use event. Read the playbook's timed-event
    bullet before bisecting.
- The sweep names nightly run 47514315830 (sha `9967a08c26`) again and again. Its six reds were fixed
  on HEAD before `ignore-case`'s stage 4: wasmtime 50.0.4 (`4dd94ddd91`), the LSP tests
  (`b366c0bc31`, `ac287f70b1`) and the PDF hostile bound (`8df7841423`). A newer nightly replaces it.
- Windows flake: `an_edit_during_a_parallel_index_requeues_the_entries_that_read_it`
  (`crates/nvs-lsp/tests/incremental.rs:2022`) filed a different index once, in nightly 47514315830.
  If it shows again, print both `indexed` lists whole.
- Windows: the hostile `Pdf-Document/fromHtml/01-html-nested-and-broken.nvs` got a 30 s bound in
  `8df7841423`. Its step 8 (100000 nested `div` elements) is still unexplained under load.
