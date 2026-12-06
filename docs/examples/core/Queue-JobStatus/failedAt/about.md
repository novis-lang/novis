Returns the time a background job stopped for good, after it used all its attempts.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `failedAt()` is one of its values. It is
a `?Core\Time\Instant`. When the last attempt of a job fails, the worker moves the job to the
dead-letter table and saves the time. The state of the job is then `Dead`.

The result is a time only while the job is `Dead`. For every other state, the result is `null`. A
dead job stays in the dead-letter table until `Core\Queue::delete` or `Core\Queue::purge` deletes
it, so you can still read the time days later.

**The examples below** read the time a job failed, show how long ago that was, and build a short
report of the failed jobs.
