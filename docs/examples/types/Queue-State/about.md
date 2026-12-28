The state of a background job. `Core\Queue\JobStatus::state` returns one of five states, and every job
is in exactly one of them. You also pass a state to `Core\Queue::jobs`, and to `Core\Queue::purge` in its
`state` option.

`Pending` means the job waits for a worker (the part of the server that runs queued jobs). This
includes a job whose start time is still in the future, and a job that waits between two attempts.
`Claimed` means a worker is running the job now. `Succeeded` means the job ran without an error.
`Cancelled` means `Core\Queue::cancel` removed the job while it was `Pending`.

`Dead` means the job failed and does not run again. This happens when its last attempt fails. It happens
at once when it throws `Core\Queue\GiveUp`, or a `Core\Mail\SendError` whose `kind` is not `TryLater`. The
job is now in the dead-letter table, with its data and its newest 100 errors. It stays there until
you delete it or call `Core\Queue::retry`.

**Good to know:** there is no `Failed` state. After a failed attempt, the job goes back to `Pending`
and runs again, or it is `Dead`. So `Dead` is the state to watch.
