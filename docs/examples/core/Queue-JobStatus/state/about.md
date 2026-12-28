Returns the state of a background job, as one of the five `Core\Queue\State` cases.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `state()` is one of its methods. A job is
`Pending` while it waits, and `Claimed` while a worker runs it. A worker is the part of the server that
runs queued jobs. A job is `Succeeded` after it ran without an error. It is `Dead` after it failed and
does not run again, and `Cancelled` after `Core\Queue::cancel` removed it.

After a failed attempt, the job is `Pending` again. When its last attempt fails, it is `Dead`. It is
`Dead` at once when it throws `Core\Queue\GiveUp`, or a `Core\Mail\SendError` whose `kind` is not
`TryLater`.

The values of a `Core\Queue\JobStatus` are read once, when `status` is called. Call `status` again to
see a newer state.

**The examples below** follow one job from `Pending` to `Succeeded`. They show a failed job that
waits and then becomes `Dead`, and build a line for an admin page.
