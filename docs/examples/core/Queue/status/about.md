Tells you what has happened to a background job: its state, its attempts, and why it last failed.

You pass the id that `Core\Queue::push` returned, and `status` returns a `Core\Queue\JobStatus`.
Its `state()` is one of the five `Core\Queue::State` cases: waiting, running, done, failed or
cancelled. `attempts()` and `maxAttempts()` give the attempts used and allowed. `nextRunAt()` is when
a waiting job runs next, and `failedAt()` is when a failed job stopped. `lastError()` returns the
error of the last failed attempt, or `null`.

`status` reads the database each time you call it. A job that failed once is retried, and stays
`Pending` until it runs again. It becomes `Dead` when it has used all its attempts, or at once when
it throws `Core\Queue\GiveUp`.

**Good to know:** `Succeeded` means the job ran, but a job can run more than once. If `delete`
removed the job, `status` throws an error for it.

**The examples below** read a new job, show a cancelled job, and turn each state into a message for
the user.
