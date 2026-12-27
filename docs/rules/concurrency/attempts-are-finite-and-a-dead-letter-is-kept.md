A job's attempts are finite with nothing configured, because an unbounded retry is an unbounded wait
wearing a different name. Between attempts the delay grows exponentially, is jittered so a fleet does
not retry in lockstep, and is capped.

A job that exhausts its attempts **moves** to the dead-letter table, carrying its payload, the errors
of its newest 100 failed attempts and its timing. They are there because the jobs row accumulates them:
an `errors` array on the job itself gains one entry — when the attempt started, the class thrown and
its message, capped — as each attempt fails, and the move copies the array rather than writing the
last failure alone. The array keeps the newest 100 entries and each is capped, so it is bounded by
construction. The attempts alone do not bound it: `maximumAttempts` may be any `uint`, and
`Core\Queue::retry` starts the attempts again and keeps the array. Each failure writes the whole array
again in a worker, which has no memory limit. Without the bound, one job that always fails takes more
memory and time at each attempt. 100 is twenty times the default of `[queue] max_attempts`, so an
ordinary job loses no error. The cap exists because a thrown message is arbitrary text under the program's control,
and without it a job row would be a place to store a megabyte; it counts characters and cuts on a
character boundary, because half a code point is not text a reader can parse. Before the cut, every
control character, U+2028, U+2029 and `Bidi_Control` character becomes U+FFFD, so a stored message
printed by `nvs queue`, a log reader or a dashboard is one line that reads in its own order, and the
cap counts what is stored. The worker's warning line escapes the same characters. A `secret` cannot
be in the message unless the program revealed it, because a `Throwable` message refuses one at
compile time (`rule:security/secret-sinks-refuse`), so the message is not redacted. The message is
the program's text, so `Core\Queue\AttemptError::message` returns it `tainted`. The runtime never
deletes it. `stats` reports the dead-letter depth
beside the pending and claimed counts, because an unwatched dead-letter table is the classic way a
queue silently loses work and a depth nobody reads is the same as no record at all.

**An attempt that never reports is an attempt used.** A job that ends the whole process, or that runs
past `[queue] visibility`, writes no failure, and its row is claimed again. The claim counts the
attempt before the script runs. So a worker that claims a job with every attempt used does not run
it. It moves the job to the dead-letter table with an entry that says the last attempt ended without a
result, and the row's `attempts` is the maximum there, because that last claim started nothing.
Without it, a job that ends the process would end it again after each `visibility`, with no end.

An attempt ceiling of zero is refused at the call rather than accepted: it asks for a job dead-lettered
by the enqueue that created it, and attempts are finite, not optional.

**An error can carry a retry hint, and the queue reads it.** The hint belongs to the error, not to
mail. Four `Core` classes give one: `Core\Db\DbError`, below, and `Core\Mail\SendError` (`rule:core-classes/mail-send-error`),
and the two a job's own failure throws, `Core\Queue\TryLater` and `Core\Queue\GiveUp`, both
`RuntimeError`s and sealed like every `Core` class:
`throw new Core\Queue\TryLater('the shop API is busy', {after: Core\Time\Duration::minutes(10)})` and
`throw new Core\Queue\GiveUp('the account is gone')`. They are sealed, so the class name is the
whole test. A program's own class with a `retryAfter` gives no hint, because reading a property by
name on an arbitrary layout costs a lookup on every failed job. `after` is optional, and without it
the job keeps the ladder below. It is between one second and one day, and a
value outside throws a `RuntimeError` where the error is built, because an unbounded wait is the
unbounded retry under another name. The worker holds every hint it reads to the same bounds,
because a `SendError` and a row written by hand are not checked where they are built. A `TryLater`
still uses an attempt: a job that is always told to wait must end. Thrown outside a queued job, both are ordinary errors, and the
uncaught message says they change the retry only in a queued job. The hint crosses the isolate as
data, never as the object (`rule:security/isolate-shares-nothing`): the child reads the thrown class
and its `retryAfter` and sends `After(ms)` or `GiveUp`, and a `SendError` of kind `Rejected` or
`Unknown` crosses as `GiveUp`.

**A deadlock waits at least one second.** A `Core\Db\DbError` whose `kind` is `Deadlock` or
`SerializationFailure` gives a hint of one second, read from its `kind` slot. The other transaction
needs a moment to finish, and a retry at once mostly meets it again. The formula below applies, so
`push`'s `backoff` makes the wait longer and never shorter. Every other kind gives no hint. SQLite's
busy refusal is a `Deadlock` too, so a job that meets another writer waits the same way.

- **After a hint of `retryAfter`**, with attempt `n` (1 for the first failure), `base = max(retryAfter,
  backoff)` and the wait is `min(base × 2^(n-1), max(1 hour, retryAfter))`. The jitter is added on
  top, up to a quarter of that wait, so the wait is never shorter than `retryAfter`, and it stops
  growing at one hour unless the hint itself is longer.
- **After a give-up**, the job moves to the dead-letter table at once, whatever attempts are left.
- **An error with no hint** keeps the ladder above, with its five-minute cap, unchanged.

Each `errors` entry records the hint beside the class and the message: `retryAfter` in milliseconds,
or `giveUp: true`, so a reader of a dead job sees why it waited or why it stopped.
`Core\Queue::status` returns the last entry as a `Core\Queue\AttemptError` beside the job's state, its
attempts and its next run, all read by one statement over both tables.

**Memory:** a failing job's row grows by one capped entry per failed attempt, at most 100 × (the
message cap plus the start time, the class and the hint field), and the dead-letter row carries the
same array. The hint is one fixed-size field per entry, so the entry stays bounded. Both
are released when the row is deleted or purged, so the cost is O(in-flight work), never O(jobs run).

**Declined:**
- **A third table of attempts.** It is a second write per failure on the table the claim already
  contends over, a second thing `purge` has to delete, and a join to answer a question whose only
  reader is a person looking at one dead job.
- **A `nvs.toml` setting for the wait after a hint.** `push`'s `backoff` makes it longer, and a job's
  own `Core\Queue\TryLater` gives any other wait. The same holds for the second a deadlock waits.
- **An interface any class implements to give a hint.** The queue reads the classes of `Core`
  alone, for the lookup cost above, and a job that wants another wait throws `Core\Queue\TryLater`.
- **A setting for the number of kept errors.** Few readers need more than 100 errors of one job, and
  a larger number would only bring the growth back.
- **Keeping only the last error.** It makes the common failure, a job that failed differently on each
  attempt, unreadable from the row.
