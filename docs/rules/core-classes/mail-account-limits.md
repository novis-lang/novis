A mail account keeps to the provider's limits that the operator wrote in `[mail.<name>.limits]`, and a
throttle reply about the sender pauses every send of the account, which then restarts slowly. The
account is `host` + `user`, or `host` + `from` for a block with no sign-in, so two blocks on one
mailbox share one count and one pause. A program never sees or sets any of it.

**The keys.** `messages_per_` and `recipients_per_`, each with `second`, `minute`, `hour` or `day`,
and `connections`. Every key is an optional positive integer, checked at boot as an `E0601` settings
error. No provider's numbers are compiled in; the website gives example settings for a few providers,
as values to check against the account.

**Each limit counts the last whole window, in 60 slices.** "10,000 a day" is never more than 10,000 in
any 24 hours. A slice is counted whole until it leaves the window, so the count can admit late but
never over. A recipients limit counts each address of `to`, `cc` and `bcc` before `MAIL FROM`, and a
send whose recipients alone are over a limit throws a `RuntimeError` at once, because no wait helps
it. The window `(now - length, now]` touches the current slice and the 60 before it, so a limit keeps
61 counters. What it spends: 61 counters per limit per account, set by the configuration, never by
traffic.

**When a limit is full**, the send waits if the next free slot comes within the pool's `acquire` (5
seconds by default). Otherwise it throws `Core\Mail\SendError` (`rule:core-classes/mail-send-error`)
with kind `TryLater`, code `0` and `retryAfter` set to the time until the slot. Its message names the
limit, such as "the account of block `office` reached `messages_per_minute = 30`". A full daily limit
gives a wait of at most a day.

**A connection counts while it is open**, including the 30 seconds a kept session waits for the next
send. With no `connections` written, an account keeps at most 4 connections per server process,
across all its cores, on top of `[mail.<name>.pool] max` per core. A send that gets no connection
within `acquire` throws `TryLater` with 30 seconds. Another core frees the connection, and a core
cannot wake a task on another core, so a send that waits for one polls. It checks after 50 ms twice,
then waits as long as it has waited, up to one second. A connection that frees in the first 100 ms is
taken within 50 ms, and a send that has waited a second costs one store round trip a second, not
twenty.

**A core past the connection count keeps no session.** With more serving cores than the account's
`connections`, a core closes its session when the send ends, so an idle session on one core never
holds the place a send on another core waits for. With at most as many cores as connections, every
core keeps its session. What it spends: one TLS handshake per send on such a server, paid so that a
send waits for a connection only while every connection is sending. An operator who wants kept
sessions on every core raises `connections`, and `default.toml` says so. A process that serves
nothing, such as `nvs run`, keeps its sessions.

**Which replies pause the account.** A `421` at the greeting or to any command; a throttle reply to
`EHLO`, `AUTH`, `MAIL FROM` or `DATA` or after the final `.`; and a refused connection. A throttle
reply is a `451`, or any 4xx whose enhanced status is `4.7.x`: RFC 5321's `451` is the reply a
provider sends to a sender over its rate, and RFC 3463's class `X.7.X` is security or policy. Every
other 4xx, such as `450` for a busy mailbox or `452` for a full one, is a `TryLater` for that message
alone and pauses nothing. A reply `Core\Test::answerMail` gives pauses by the same test. The pause is the
error's `retryAfter`, five minutes. A second throttle before the pause and one more of its length are
over doubles it, up to one hour, so the first sends after a pause can still double it. A pause is
never made shorter. A 4xx to `STARTTLS` other than `421` pauses nothing, because it is about TLS.
A 4xx to one `RCPT TO` is about that recipient and pauses nothing, and a reply this list does not name
pauses nothing. During a pause, `send` throws `TryLater` at once, with `retryAfter` the time left, and
opens no connection.

**The slow restart.** A throttle sets the account's rate to half the sends it made in the minute
before it, at least one a minute. Each minute without a throttle raises the rate by a quarter,
rounded up. The climb ends at the smallest `messages_per_second` or `messages_per_minute` the block
writes, as a count a minute. With neither written, it ends at the sends of the minute before the
throttle, and the account sends with no rate again. A limit by the hour or the day keeps counting in
its own window, so it is not a ceiling of the climb. The rate is kept with the pause. To set it, every
send that takes its slots counts the account's messages of the last minute: 61 more counters per
account, and in the store one more window in the same script call.

**No limits, no cost.** A send of a block with no key under `[mail.<name>.limits]`, on an account
with no pause this process recorded, takes no slot. It makes no store round trip and takes no lock
for limits. Each pause the process records, in its table or in the store, flags the account until five
minutes after the pause ends, and a send of a flagged account takes its slots as any other. With no
account flagged, the check is one atomic load. What it costs: such an account counts no messages
before its first throttle, so its first pause ends with no slow restart. Its sends count from that
throttle on, so a second throttle in the doubling window restarts it slowly. A pause another server
recorded in the store reaches such a send only after a throttle of its own. A throttle reply to such a
send opens the store once to record the pause.

**A pause is logged**: one `warning` record when the account pauses, naming the block, the reply and
the end time, and one `info` record when the first send after the pause is taken. The operator sees
both in the log and the debug viewer without writing code.

**Across the deployment.** With `[cache.shared]` configured
(`rule:config/cache-shared-is-the-grant-over-the-configured-store`), the limits, the connection count,
the pause and the rate are kept in that store, the one `Core\RateLimit::consume` counts in. Every
account is one hash under one key, so one script call per send reads the pause, checks every limit
and takes the slots, on the store's clock, the way `rule:core-classes/ratelimit-gcra`'s script runs.
The windows count as they do in a process: 61 counters, early but never over. Taking a connection is a
second call of the same script, made only when a session is opened. A connection is a lease that ends
when the session closes, or by itself after the pool's `lifetime` plus the block's `timeout`, so a
crashed process frees its connections. A session closed inside the runtime's pool cannot wait on the
store, so its lease ends with the core's next store call, or by itself. Only a `connections` the
operator wrote is counted in the store: the default of 4 stays a cap per server process, because a
fleet nobody configured must not share 4 connections. The keys are the SHA-256 of the application and
the account, never the user name or the host. The count is the operator's, never the program's, so a
send asks no `cache.shared` grant, as `[queue] connection` asks none. An unreachable store throws
`TryLater` with one minute (`rule:core-classes/ratelimit-unreachable-store-throws`): a limit that
quietly stops limiting is worse than a delay. Without `[cache.shared]`, each server process counts
alone. `default.toml` says so, and the server writes one `info` record per block with limits at
start, naming where its account is counted. What it spends: one store round trip per send of a block
with limits where `[cache.shared]` is configured, one more per connection opened, and in the store one
hash per account, which expires once its longest window, its pause and its leases are over.

**Under `nvs test`**, the pause and the counts belong to the test and end with it. Captured mail
counts nothing, because it opens no connection. A throttle reply that `Core\Test::answerMail` gives
pauses the account for the rest of the test, and doubles like a real one.

**Declined:**
- **Provider numbers in the binary.** A provider changes them per account and per tier, and a wrong
  built-in number is a limit nobody wrote.
- **A token bucket or `Core\RateLimit`'s GCRA for the windows.** After a full burst, either admits up
  to twice the limit within one window, and a provider counts the whole window.
- **A pause on a recipient's 4xx.** It is about one mailbox, such as a full one, and pausing the
  account for it stops mail to everybody else.
- **A pause on every 4xx to `MAIL FROM`, `DATA` or the message.** A full or busy mailbox answers
  `450` or `452`, and pausing the account for it stops mail to everybody else for five minutes.
- **Kept sessions on every core, woken across cores when a place frees.** A core cannot wake a task
  on another core, and with the store a place frees on another server. Closing the session past the
  connection count needs neither.
- **Counting across servers through the database.** It adds a write to the database on every send and
  ties mail to `[queue] connection`. The shared store already counts `Core\RateLimit` and has a clock.
