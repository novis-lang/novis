---
looper: 1
title: "mail limits and queue errors hold on every core and store nothing unsafe"
summary: "Reached when an idle kept mail session holds no connection place another core waits for, only a throttle reply pauses an account, a send with no limits configured pays nothing for them, a job's stored error is redacted and free of control characters, and the 0.0.6 usage files are deleted."
context: [crates/nvs-stdlib/src/mail/mod.rs, crates/nvs-stdlib/src/mail/account.rs, crates/nvs-stdlib/src/mail/smtp.rs, crates/nvs-stdlib/src/queue.rs, docs/rules/core-classes/mail-account-limits.md]
stages:
  - id: 1
    title: "an idle kept session holds no place another core waits for, only a throttle reply pauses an account, and a send with no limits pays nothing"
    status: done
    context: [crates/nvs-stdlib/src/mail/pool.rs, crates/nvs-stdlib/src/mail/shared.rs, docs/rules/core-classes/mail-send-error.md]
  - id: 2
    title: "a reply and an address carry no control character, and a limit holds under sends from several cores"
    status: done
    context: [crates/nvs-stdlib/src/mail/compose.rs, crates/nvs-stdlib/src/mail/tests/mail_pause.rs]
  - id: 3
    title: "a job's stored error is safe to print, and the 0.0.6 usage files are deleted"
    status: open
    context: [crates/nvs-cli/src/worker.rs, crates/nvs-cli/src/update_check.rs, crates/nvs-config/src/data.rs, docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: places
    stage: 1
    name: "with more serving cores than connections, a core that has sent holds no place; a 450 or 452 reply pauses nothing and a 421, a 451 or a 4.7.x reply pauses the account; a send with no limits makes no store round trip"
    run: [cargo, test, --lib]
    tests: [a_core_past_the_connection_count_closes_its_session_after_the_send, a_mailbox_reply_pauses_no_account, a_throttle_reply_pauses_the_account, a_send_with_no_limits_makes_no_store_round_trip, a_waiter_doubles_its_wait_up_to_a_second]
    timeout: 1800
  - id: clean-text
    stage: 2
    name: "a reply's text in an error has no control character, an address with a line separator or a direction control is refused, and a per-minute limit holds when eight threads send at once"
    run: [cargo, test, --lib]
    tests: [a_reply_with_control_bytes_is_stored_without_them, an_address_with_a_line_separator_or_a_direction_control_is_refused, a_limit_holds_under_sends_from_several_cores]
    timeout: 1800
  - id: tainted-headers
    stage: 2
    name: "a tainted line break in cc, bcc and replyTo throws before anything is sent"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/mail-a-line-break-in-any-address-field-throws.nvst]
    timeout: 1800
  - id: job-errors
    stage: 3
    name: "a job's stored message has no control character, the worker's line for it is one line, the message is tainted, and a retry hint is held between one second and one day"
    run: [cargo, test, --test, queue_sqlite]
    tests: [a_stored_job_error_has_no_control_character, a_retry_hint_is_held_between_a_second_and_a_day]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, mail-queue-hardening]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, mail-queue-hardening]
    timeout: 900
---

# mail limits and queue errors hold on every core and store nothing unsafe

## Why

0.0.7 added limits per mail account, a pause when the server asks for one, and retry hints the queue
reads (`rule:core-classes/mail-account-limits`, `rule:core-classes/mail-send-error`,
`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`). The review read that code. None of
the findings was run.

Mail:

- **An idle session holds a place.** A core keeps its SMTP session for 30 s after a send (`IDLE_TIME`,
  `crates/nvs-stdlib/src/mail/pool.rs:38`, `Kept` at `:43`), and the kept session holds one of the
  account's connection places. An account has 4 per process (`MAIL_CONNECTIONS`,
  `crates/nvs-config/src/defaults.rs:262`, `connect` at `crates/nvs-stdlib/src/mail/account.rs:444`).
  On a server with more than four serving cores, the fifth core waits (`connection_for`,
  `crates/nvs-stdlib/src/mail/mod.rs:1754`) and throws `TryLater` while four cores hold sessions they
  are not using.
- **Any 4xx pauses the account.** A 4xx reply to MAIL FROM, DATA or the final dot calls `throttled`
  (`crates/nvs-stdlib/src/mail/smtp.rs:811`, `:824`, `:845`, defined at `:852`), and the account is
  paused (`mod.rs:1458`, `next_pause` at `account.rs:136`). A 450 or 452 is about one mailbox. One
  recipient with a full mailbox pauses mail to everybody.
- **A send with no limits pays for them.** Every send calls `limits_of` and `take_slots`
  (`mod.rs:1428`, `:1441`), and with a shared store that is one store round trip per send
  (`crates/nvs-stdlib/src/mail/shared.rs:23`), whether or not the account has a limit.
- **A waiter polls every 50 ms.** `CONNECTION_POLL` (`mod.rs:1681`) is 50 ms, and each poll is a store
  round trip (`Slots::connect`, `mod.rs:1660`).
- **Reply text is kept as the server sent it.** The error holds the reply line (`smtp.rs:375`, `:378`,
  read at `:438`), control bytes included. The text reaches logs and the queue's stored error.
- **An address may hold a line separator.** `NOT_IN_AN_ADDRESS`
  (`crates/nvs-stdlib/src/mail/compose.rs:24`, checked at `:64`) refuses ASCII control characters. It
  does not refuse U+2028, U+2029 or the Unicode direction controls, which change how an address is
  shown.

Queue:

- **A job's error is stored and printed raw.** `attempt_errors` (`crates/nvs-stdlib/src/queue.rs:1291`)
  stores the message cut at 1024 bytes (`capped`, `queue.rs:1332`), and the worker prints it with
  `eprintln!` (`crates/nvs-cli/src/worker.rs:1670`). No redaction runs on it: `redact_inline`
  (`crates/nvs-config/src/secret.rs:707`) is called for `nvs config dump` alone. A message with an
  escape sequence or a line break writes into the operator's terminal and log.
- **The message is documented as tainted** (`queue.rs:3376`, `:5997`), and no case proves it.

Leftovers:

- 0.0.6 wrote `<data folder>/telemetry/consent` and `counters`. 0.0.7 removed all usage tracking, and
  no code reads or deletes the folder. It stays on every machine that ran 0.0.6.

## Standing decisions

The three rules' Declined lists are read before stage 1 starts
(`docs/rules/core-classes/mail-account-limits.md:78`, `docs/rules/core-classes/mail-send-error.md:38`,
`docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md:53`). A decision below that
one of them already declines is dropped, and `### Backlog` says so.

**A core past the connection count keeps no session.** When the server has more serving cores than
the account has `connections`, a core closes its session when the send ends. With at most as many
cores as connections, every core keeps its session as today. The cost is one TLS handshake per send
on such a server. It is paid so that a send waits for a connection only when all of them are sending.
An operator who wants kept sessions on every core raises `connections`, and the comment in
`default.toml` says so.

**Only a throttle reply pauses the account.** `throttled` is true for 421, for 451, and for any 4xx
whose enhanced status code is `4.7.x`. Every other 4xx is a `TryLater` for that message alone, with
no pause. This follows RFC 5321 and RFC 3463, and the session reads both for the codes instead of
trusting this list.

**No limits, no cost.** A send on an account with no key under `[mail.<name>.limits]` and no pause
recorded makes no store round trip and takes no lock for limits. The process keeps one flag per
account that says a pause exists, set where a pause is recorded. The proof is a count of store calls
in `a_send_with_no_limits_makes_no_store_round_trip`.

**An unlimited account's first pause has no slow restart.** Decided in stage 1. A send with no
limits counts no messages, so the minute before a first throttle reads as none and the climb after
it ends at once. Each pause flags the account until five minutes after it ends
(`Accounts::flag`, `account.rs`), and a flagged account counts every send, so a second throttle
restarts slowly. A pause another server recorded in `[cache.shared]` reaches an unlimited send only
after a throttle of its own. Counting the minute lock-free was declined: it is a second counter
beside the table's, for an account whose operator wrote no limit. The rule states both costs.

**A waiter backs off.** The wait doubles from 50 ms to 1 s. A place that frees inside the first
100 ms is still taken within 50 ms. A waiter that has waited a second costs one store round trip per
second, where it cost twenty.

**Reply text is cleaned where it is kept.** Every control character in a reply line becomes U+FFFD
before the line is stored in an error. The reference card of `Core\Mail\SendError` says that part of
the message is text the mail server wrote.

**An address refuses the three kinds.** U+2028, U+2029 and every character of the Unicode class
`Bidi_Control` are refused in an address, with the error a control character gets today.

**A job's message is cleaned before it is stored.** `capped` replaces every control character with
U+FFFD before it cuts. The worker's line goes through `shown`
(`crates/nvs-cli/src/reload_cmd.rs:327`), which already escapes server text, moved to a place both
files reach. The session first checks whether a secret can be in the message. If the compiler
refuses a value marked secret inside the text of an error, the message cannot hold one unless the
program revealed it. Then a conformance case pins that and nothing else is added. If a secret can
reach the message, the message goes through the redaction the log uses.

**`TryLater` uses an attempt, and that is documented.** `next_after` (`worker.rs:1750`) dead-letters
an exhausted job before it reads a hint, so a `TryLater` counts against `maximumAttempts`. That stays:
a job that is always told to wait must end. The `about.md` of `Core\Queue\TryLater` says it in one
sentence. `retry_after_hint` (`queue.rs:1393`) holds a hint between one second and one day, as
`TryLater`'s own `after` is held (`queue.rs:6655`).

**The 0.0.6 files are deleted by the update check.** The update check runs from the command line
about once a day (`crates/nvs-cli/src/update_check.rs:8`). When it runs, it deletes
`<data folder>/telemetry` if the folder exists (`Folder::locate`, `crates/nvs-config/src/data.rs:105`).
The cost is one `stat` per update check, and nothing on a request. A request path never deletes
files. The changelog entry names the folder, so somebody who turned the update check off can delete
it by hand.

**Website.** `website/src/data/changes.json` entries: `fixed` `Core\Mail::send` (a full mailbox no
longer pauses the account), `fixed` `[mail.<name>.limits]` (a server with many cores), `changed`
`Core\Mail\SendError` (the message has no control characters), `fixed` `Core\Queue` (a job's error
text is safe to print), and one for the deleted folder under the update check's feature.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stages 1 and 2 own the mail folder and run in order. Stage 3 owns `queue.rs`, `worker.rs`
and the update check, shares no file with them, and may run as a side goal.
`case-options-and-retry-hints` edits `worker.rs`' `next_after` after this goal.

## Stages

### 1. an idle kept session holds no place another core waits for, only a throttle reply pauses an account, and a send with no limits pays nothing

- [x] `crates/nvs-stdlib/src/mail/pool.rs:38`: the rule of § *A core past the connection count keeps
  no session*, with its test. `rule:core-classes/mail-account-limits`.
- [x] `crates/nvs-stdlib/src/mail/smtp.rs:852`: `throttled` as § *Only a throttle reply pauses the
  account* says, with the two tests on a scripted server. `rule:core-classes/mail-send-error`.
- [x] `crates/nvs-stdlib/src/mail/mod.rs:1428`: the flag and the early return of § *No limits, no
  cost*, with the counting test and the cost in the doc comment at `shared.rs:23`.
- [x] `crates/nvs-stdlib/src/mail/mod.rs:1681`: the doubling wait, with its test on a paused clock.
- [x] `crates/nvs-config/src/default.toml:1014` and `:1041`: the comments of the pool's `max` and of
  `connections` each name the other key and say which one bounds what.
- [x] `docs/rules/core-classes/mail-account-limits.md:1`: the rule states the four decisions and what
  each costs.

### 2. a reply and an address carry no control character, and a limit holds under sends from several cores

- [x] `crates/nvs-stdlib/src/mail/smtp.rs:375`: the reply line is cleaned, with its test.
- [x] `crates/nvs-stdlib/src/mail/compose.rs:24`: the three kinds are refused, with its test.
- [x] `crates/nvs-stdlib/src/mail/tests/mail_pause.rs:290`: `a_limit_holds_under_sends_from_several_cores`,
  eight threads against a per-minute limit on one scripted server. It counts accepted messages and
  waits on the threads' ends.
- [x] `tests/conformance/core/mail-a-line-break-in-any-address-field-throws.nvst:1`: a tainted line
  break in `cc`, `bcc` and `replyTo`. The attacks under `tests/hostile/core/Test-SentMail/` stay as
  they are.
- [x] The reference card and `docs/examples/types/Mail-SendError/about.md`: one sentence that part of
  the message comes from the mail server. Written to AGENTS.md § *Text an end user reads*.

### 3. a job's stored error is safe to print, and the 0.0.6 usage files are deleted

- [x] `crates/nvs-stdlib/src/queue.rs:1332`: `capped` cleans before it cuts, with
  `a_stored_job_error_has_no_control_character` in `crates/nvs-stdlib/tests/queue_sqlite.rs`.
- [x] `crates/nvs-cli/src/worker.rs:1670`: the line goes through `shown`.
- [x] The secret check of § *A job's message is cleaned before it is stored*, and its conformance
  case under `tests/conformance/core/`.
- [x] `tests/conformance/core/queue-an-attempt-error-s-message-is-tainted.nvst:1`: the message of
  `AttemptError` cannot be printed as markup without an escape.
- [x] `crates/nvs-stdlib/src/queue.rs:1393`: the hint's bounds, with its test.
  `docs/examples/types/Queue-TryLater/about.md`: the sentence about attempts.
  `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`.
- [x] `crates/nvs-cli/src/update_check.rs:8`: the delete of § *The 0.0.6 files are deleted by the
  update check*, with a test on a temporary data folder.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*. The pages of `Core\Mail::send`,
  the mail limits and `Core\Queue` are reread and stamped with `bun nv site --stamp`.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal mail-queue-hardening`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 3's items are done except the last, `proofs --owed`. Four commits:

- `capped` (`queue.rs`) replaces each character `nvs_stdlib::printable::unprintable` names with
  U+FFFD, then cuts. The predicate moved from `mail::compose` to `crates/nvs-stdlib/src/printable.rs`
  so `str.rs` stays unchanged: in `str.rs` it staled 76 `Core\Str` perf figures.
- `reload_cmd::shown` is `pub(crate)`, escapes the same set, and the worker's warning line uses it.
- The secret check: the compiler already refuses a `secret` as any `Throwable` message (E0422), so
  nothing is redacted. `queue-a-secret-in-a-job-s-error-message-does-not-compile.nvst` pins it for
  `TryLater` and `GiveUp`, and `queue-an-attempt-error-s-message-is-tainted.nvst` the tainted
  result. Both passed under `nvs test --cases`.
- `retry_after_hint` clamps the hint to 1 s..1 day (`HINT_MIN_MS`, `HINT_MAX_MS`). The TryLater
  about.md already said a `TryLater` uses an attempt. The rule states both and the cleaning.
- `nvs update-check` deletes `<data>/telemetry` when it is a real folder (`delete_old_usage`), and
  the rule `update-check-states-the-whole-picture` says so.
- `changes.json` has five entries; `site --check changes` and `stale` are green.
- The two new queue tests and `the_update_check_deletes_the_0_0_6_usage_folder` passed by name.

`bun nv proofs --record-perf --goal mail-queue-hardening` was started for the mail and queue
members' stale figures; its output is `.agent-tmp/perf.log`. If its ledger change is uncommitted,
check the log, commit `data/perf/`, and delete the log.

### Next

1. `bun nv proofs --owed --goal mail-queue-hardening`: perf if the run above did not finish.
2. `bun nv site --review` names four unreviewed texts: `help:Core\Mail::send`,
   `website/src/content/docs/guides/how-to-use/sending-mail.mdx`, and the about.md of
   `Core\Queue\AttemptError::message` and `tools:cli/nvs-update-check`. A newcomer review of the
   first two found many terms the page uses without a definition (`tainted`, capability, SMTP,
   `[cache.shared]`, worker) and hard sentences in the limits section (`sending-mail.mdx:232-262`).
   Fix each finding, then `bun nv site --review --stamp <key>`.
3. Then stage 4.

Tests that may go red: a test matching the reload command's escaped output for a bidi character
(none found), and `crates/nvs-cli/tests/update_check.rs` if a data folder there has `telemetry`.

### Backlog

- The review read the pause kept in the process table as written and never read
  (`mod.rs:1489`). On the second read it is read: `Accounts::take` reads `entry.pause` at
  `account.rs:351`, reached from `Slots::take` at `mod.rs:1634`. No item. A test that a pause holds
  with no shared store configured would pin it.
- The review read the update check's doc comment and its help as disagreeing on the exit status. On
  the second read both say the status is 0 (`update_check.rs:8`, `:40`). The module doc at
  `crates/nvs-cli/src/main.rs:86` was not compared.
- `Core\Queue`'s `AttemptError` has no `about.md` of its own. `bun nv proofs --owed` decides whether
  it owes one.
- `nvs_host::worker::serving_cores_expected` counts serving cores only. A queue worker core that
  sends mail is not counted, so a server with worker placements can still hold more kept sessions
  than `connections`. No item: the decision names serving cores.
- A send on a thread with no runtime host (`nvs_runtime::host::with_current` is `None`) does not
  wait for a connection or a limit slot: `connection_for` and `take_slots` in `mail/mod.rs` throw
  `TryLater` at once. A serving core has a host. Whether every `nvs run` and CLI path has one was
  not checked. Found by stage 2's eight-thread test.
