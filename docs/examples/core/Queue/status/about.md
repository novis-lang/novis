Tells you what has happened to a background job: its state, its attempts, and why it last failed.

You pass the id that `Core\Queue::push` returned, and `status` returns a `Core\Queue\JobStatus`.
Its `state()` is one of the five `Core\Queue\State` cases:

- `Pending`: the job waits for a worker (the part of the server that runs queued jobs).
- `Claimed`: a worker is running the job now.
- `Succeeded`: the job ran without an error.
- `Dead`: the job failed and will not run again.
- `Cancelled`: `Core\Queue::cancel` removed the job while it was `Pending`.

`status` reads the database each time you call it. After a failed attempt, the job is `Pending` again.
When its last attempt fails, the job is `Dead`. It is `Dead` at once when it
throws `Core\Queue\GiveUp`, or a `Core\Mail\SendError` whose `kind` is not `TryLater`.

**Good to know:** a job can run twice, for example when a worker stops before it saves the result.
Write each job so that a second run does no harm.

**The examples** read a new job, show a cancelled job, and turn each state into a
message for the user.
