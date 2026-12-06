The error a queued job throws to run again later.

Throw it when the job cannot finish now, but the same job will work later without a change. A shop
API that is busy is an example. The queue then runs the job again. With the `after` option, you set
how long the queue waits first, such as `Core\Time\Duration::minutes(10)`. The error keeps this wait
in its `retryAfter` property. The first wait is at least `after`. After that, the wait doubles with each new
attempt. The wait stops growing at one hour. When `after` is longer than one hour, the wait stays at
`after`. Without `after`, the queue uses its normal wait. This is the wait the queue uses for any
other error that a job throws.

Each run still counts as one of the job's attempts. A job runs at most `maximumAttempts` times, and
`TryLater` does not change that limit.

`after` must be between 1 second and 1 day. Any other value throws a `RuntimeError` when the error
is created.

**Good to know:** outside a queued job, `TryLater` is an ordinary `RuntimeError`. In a request or a
command-line program, it changes nothing.
