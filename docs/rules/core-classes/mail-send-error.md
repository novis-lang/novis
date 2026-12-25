Every failure of `Core\Mail::send` that a mail server or the network causes is one class,
`Core\Mail\SendError`, which extends `IOError`, so every `catch (IOError $e)` written before it still
catches it. Its properties, in this order, are `kind`, a `Core\Mail\SendError::Kind` a program
branches on (`TryLater`, `Rejected` or `Unknown`); `retryAfter`, a `?Core\Time\Duration` that is five
minutes for `TryLater` and `null` for the other two; `code`, the reply code, or `0` where no reply
came; `status`, the enhanced status such as `4.7.1`, or `null` where the server sent none; and
`rejected`, an `array<tainted string>` of the recipient addresses the server refused. The enum lives in the
class (`rule:enums/an-enum-lives-in-the-class-that-uses-it`), and the properties are registered the
way `Core\Db\DbError`'s are (`rule:core-classes/db-error`).

**The kind answers one question: would the same send work later with nothing changed?**

| Kind | What gives it |
|---|---|
| `TryLater` | any 4xx reply before the message is accepted: a `421` greeting, a `454` to `AUTH`, a 4xx to `MAIL FROM` or `DATA`, and a 4xx after the final `.`; a recipient list whose refusals are all 4xx; a connection that is refused, times out or closes before the final `.` is written; a token server that cannot be reached, times out or replies 5xx; a full account limit or a paused account (`rule:core-classes/mail-account-limits`) |
| `Rejected` | any 5xx reply; a recipient list with at least one 5xx refusal, because the whole message fails each time (`rule:core-classes/mail-transport` declines sending to part of a list); a certificate that does not verify; a server with no `STARTTLS` where the block needs it; no `AUTH` mechanism the block can use; a message over the server's `SIZE`; a token server that replies 4xx |
| `Unknown` | the connection closes or times out after the final `.` and before the reply, so the message may have been delivered |

Where a path cannot be told apart, it is `TryLater` while nothing after `DATA` was written, and
`Unknown` after. `retryAfter` is five minutes for every `TryLater` the server or the network gives; a
full limit sets it to the time until the slot frees, a paused account to the time until the pause
ends, and a connection not given within `acquire` to 30 seconds.

**An uncaught `SendError` names the fix in its message**: what the server said, with its code and
status; that nothing was sent, or, for `Unknown`, that the message may have been; and, for `TryLater`,
that a queued job tries again after the wait. A queued job reads `retryAfter` and `kind` without any
code (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`): `TryLater` waits at least
`retryAfter`, and `Rejected` and `Unknown` dead-letter the job at once.

**The server's text is cleaned where it is read.** Every reply line has each control character,
U+2028, U+2029 and each `Bidi_Control` character replaced by U+FFFD before anything reads it, so the
message of a `SendError` can be written to a log or a terminal as it is. The card says that part of
the message is text the server wrote. The cost is one pass over each reply line, which is at most 4
KiB.

**What stays a `RuntimeError`.** A settings error and an argument error `send` throws today, such as
a block that does not exist, a recipients list over its limit or a malformed address, is not a
`SendError`. It is a bug in the program or the configuration, never a server's answer, and a retry
cannot fix it.

What it spends: a `SendError` is built only on a failure, and its `rejected` array is as long as the
refused recipients. A send that succeeds does no new work.

**Declined:**
- **A retry inside `send`.** The wait a throttle needs is minutes, which a request cannot hold, and a
  retry after the final `.` can deliver the message twice. The pool's one replacement of a session
  the server closed stays the only retry inside the call.
- **An option on `send` that turns a retry on.** It is the same retry with the same two faults, made
  optional. `Core\Queue` retries, and it can wait minutes.
- **A `[mail]` setting for the five minutes.** `push`'s `backoff` gives a longer wait, and a job's own
  `Core\Queue\TryLater` gives any other.
- **A warning on a `send` outside a queued job.** Sending from a request is right for most programs.
