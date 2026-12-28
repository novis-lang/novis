The state of a background job. `Core\Queue\JobStatus::state` returns one of five states, and every job
is in exactly one of them.

`Core\Queue\State` is declared in the `Core\Queue` namespace. `Core\Queue::purge` also takes it in its
`state` option.

`Pending` means the job waits for a worker. This includes a job whose start time is still in the
future, and a job that waits between two attempts. `Claimed` means a worker is running the job now.
`Succeeded` means the job ran to the end. `Cancelled` means the job was cancelled before a worker
started it.

`Dead` means the job failed and does not run again. This happens after its last attempt, or at once
after it throws `Core\Queue\GiveUp` or a `Core\Mail\SendError` whose `kind` is not `TryLater`. The
job is now in the dead-letter table, with its data and its newest 100 errors. It stays there until
you delete it or call `Core\Queue::retry`.

**Good to know:** there is no `Failed` state. After a failed attempt, the job goes back to `Pending`
and runs again, or it is `Dead`. So `Dead` is the state to watch.
