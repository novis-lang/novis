Returns the earliest time a worker may start a waiting background job.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `nextRunAt()` is one of its values. It
is a `?Core\Time\Instant`. For a new job it is the time of `push`, or the `runAt` option when you
gave one. After a failed attempt, it is the time of the next try.

The result is a time only while the job is `Pending`. For a job that is running, done, `Dead` or
cancelled, the result is `null`. A worker may start the job later than this time, when every worker
is busy.

**The examples below** read the time of a job planned for later, show the time of the next try
after a failure, and tell a user how long a job waits.
