Returns how many times a worker has started one background job.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `attempts()` is one of its values. It
is a `uint`. A new job returns `0`. Each time a worker starts the job, the number goes up by one,
whether the attempt fails or succeeds. The number stays the same after the job is done, cancelled
or moved to the dead-letter table.

Compare it with `maxAttempts()` to see how many attempts are left.

**Good to know:** a job that succeeded with more than one attempt failed before. Its error is still
in `lastError()`.

**The examples below** read the attempts of a new job and a failed job, show that a finished job
keeps its number, and list the jobs that needed more than one attempt.
