The state of a background job. `Core\Queue\JobStatus::state` returns one of five states, and every job
is in exactly one of them.

`Core\Queue\State` is declared in the `Core\Queue` namespace. `Core\Queue::purge` also takes it in its
`state` option.

`Pending` means the job waits for a worker. This includes a job whose start time is still in the
future, and a job that waits between two attempts. `Claimed` means a worker is running the job now.
`Succeeded` means the job ran to the end. `Dead` means the job used all its attempts. It is now in
the dead-letter table, with its data and the error of each attempt, and it stays there until a person
deletes it. `Cancelled` means the job was cancelled before a worker started it.

**Good to know:** there is no `Failed` state. A failed attempt does not end a job. The job goes back
to `Pending` and runs again. Only a job that used all its attempts is `Dead`, so `Dead` is the state
to watch.
