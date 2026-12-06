Tells you what has happened to a background job: its state, its attempts, and why it last failed.

You pass the id that `Core\Queue::push` returned, and `status` returns a `Core\Queue\JobStatus`.
Its `state()` is one of the five `Core\Queue::State` cases:

- `Pending`: the job waits for a worker (the part of the server that runs queued jobs).
- `Claimed`: a worker is running the job now.
- `Succeeded`: the job ran to the end without an error.
- `Dead`: the job failed and will not run again.
- `Cancelled`: `Core\Queue::cancel` cancelled the job while it was waiting. No worker will run it.

`attempts()` and `maxAttempts()` give the attempts used and allowed. `nextRunAt()` is when a
`Pending` job runs next, and `failedAt()` is when a `Dead` job stopped. `lastError()` returns the
error of the last failed attempt, or `null`.

`status` reads the database each time you call it. A job that failed once is tried again, and stays
`Pending` until it runs again. It becomes `Dead` when it has used all its attempts, or at once when
it throws `Core\Queue\GiveUp`.

**Good to know:** a job can run twice. For example, a worker can stop after the work and before it
saves the result. Another worker then runs the job again. So `Succeeded` says that one run ended
without an error. Write each job so that a second run does no harm. If `delete` removed the job,
`status` throws an error for it.

**The examples** on this page read a new job, show a cancelled job, and turn each state into a
message for the user.
