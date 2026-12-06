Tells you what has happened to a background job: its state, its attempts, and why it last failed.

You pass the id that `Core\Queue::push` returned, and `status` returns a `Core\Queue\JobStatus`.
Its `state()` is one of the five `Core\Queue::State` cases:

- `Pending`: the job waits for a worker (the part of the server that runs queued jobs).
- `Claimed`: a worker is running the job now.
- `Succeeded`: the job ran to the end without an error.
- `Dead`: the job failed and will not run again.
- `Cancelled`: `Core\Queue::cancel` stopped the job before it ran.

The other methods of `Core\Queue\JobStatus` give the attempts, the time of the next run and the
last error.

`status` reads the database each time you call it. A failed job is `Pending` until it runs again.
It is `Dead` after its last attempt, or at once after it throws `Core\Queue\GiveUp`.

**Good to know:** a job can run twice, for example when a worker stops before it saves the result.
Write each job so that a second run does no harm.

**The examples** on this page read a new job, show a cancelled job, and turn each state into a
message for the user.
