The error a queued job throws to run again later.

Throw it when the job cannot finish now, but the same job will work later without a change. A shop
API that is busy is an example. The queue then runs the job again. With the `after` option, you set
how long the queue waits first, such as `Core\Time\Duration::minutes(10)`. The error keeps this wait
in its `retryAfter` property. The wait is never shorter than `after`. It doubles with each new
attempt, and it stops growing at one hour, or at `after` when that is longer. Without `after`, the
queue uses its normal wait. Each run still uses one of the job's attempts.

`after` must be between 1 second and 1 day. Any other value throws a `RuntimeError` when the error
is created.

**Good to know:** outside a queued job, `TryLater` is an ordinary `RuntimeError`. In a request or a
command-line program, it changes nothing.
