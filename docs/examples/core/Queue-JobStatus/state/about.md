Returns the state of a background job, as one of the five `Core\Queue\State` cases.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `state()` is one of its methods. A job is
`Pending` while it waits, `Claimed` while a worker runs it, and `Succeeded` after it ran. A job is
`Dead` after it failed for good, and `Cancelled` after `Core\Queue::cancel` stopped it. A
worker is the part of the server that runs queued jobs.

A job that fails goes back to `Pending` until its attempts run out. A job that throws
`Core\Queue\GiveUp` is `Dead` at once. The
values of a `Core\Queue\JobStatus` are read once, when `status` is called. Call `status` again to
see a newer state.

**The examples below** follow one job from `Pending` to `Succeeded`. They show a failed job that
waits and then becomes `Dead`, and build a line for an admin page.
