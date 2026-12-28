Counts the jobs of one queue that failed for good.

`Core\Queue::stats` returns a `Core\Queue\Stats`, and `deadLettered()` is one of its numbers. A job
that fails on its last attempt moves to the dead-letter table (a table of jobs that no worker runs
again). A job also moves there at once after it throws `Core\Queue\GiveUp`, or a
`Core\Mail\SendError` whose `kind` is not `TryLater`. `deadLettered()` counts the jobs of the queue in
that table. A queue with no failed jobs returns `0`.

A failed job stays in the dead-letter table until you delete it or run it again. `Core\Queue::purge`
with `State::Dead` deletes these jobs, and `Core\Queue::delete` deletes one job. `Core\Queue::retry`
moves one job back to the queue. Each of these calls lowers the number.

These jobs did not finish their work, so `deadLettered()` is a good number to alert on. The number of
attempts they used is `deadAttempts()`.

**The examples below** count the failed jobs and show that they stay until you delete them. The last
one sends an alert when more jobs failed since the last check.
