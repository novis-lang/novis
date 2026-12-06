Gives the wait that the error of the last failed attempt asked for before the next try.

`Core\Queue::status($id)->lastError()` returns a `Core\Queue\AttemptError`, or `null` when no
attempt has failed yet. `retryAfter()` returns a `Core\Time\Duration`, such as five minutes. When
the error gave no wait, the result is `null`.

Only some errors give a wait. A `Core\Mail\SendError` gives one when the mail server replied "try
again later". A `Core\Queue\TryLater` gives the wait you passed to it. Other errors give none.

A worker (the part of the server that runs queued jobs) never starts the next try before this wait
has passed. It may wait longer. The worker uses this wait or the job's `backoff`, whichever is
longer, and doubles it after each failed attempt. The time of the next try is `nextRunAt()` on the
job's status.

**The examples below** read the wait a mail server asked for and show an error without a wait. The
last one tells a user when the next try starts.
