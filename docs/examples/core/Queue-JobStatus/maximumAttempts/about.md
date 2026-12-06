Returns how many attempts one background job may use. After the last failed attempt, the job is
`Dead`: it will not run again.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `maximumAttempts()` is one of its methods. It
is a `uint`. The number comes from the `maximumAttempts` option of `Core\Queue::push`. A job pushed
without that option uses `max_attempts` from the `[queue]` block of `nvs.toml`, which is `5` when
the block does not set it.

When an attempt fails and `attempts()` is already equal to `maximumAttempts()`, the job stops. It moves
to the dead-letter table (the table of jobs that will not run again), and its state is `Dead`.
Subtract `attempts()` from `maximumAttempts()` to get the attempts that are left.

**The examples below** read the limit of two jobs, count the attempts that are left, and warn before
the last attempt.
