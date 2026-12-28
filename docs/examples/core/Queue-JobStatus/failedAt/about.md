Returns the time a background job became `Dead`. A `Dead` job failed and does not run again, unless
you call `Core\Queue::retry`.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `failedAt()` is one of its methods. It is
a `?Core\Time\Instant`. A worker is the part of the server that runs queued jobs. When the last
attempt of a job fails, the worker moves the job to the dead-letter table and saves the time. The
dead-letter table contains the `Dead` jobs.

While the job is `Dead`, the result is a time. In every other state, the result is `null`. A
dead job stays in the dead-letter table until `Core\Queue::delete` or `Core\Queue::purge` deletes
it, or until `retry` moves it back to the queue. So you can still read the time days later.

**The examples below** read the time a job failed and show how long ago that was. The last one
builds a short report of the failed jobs.
