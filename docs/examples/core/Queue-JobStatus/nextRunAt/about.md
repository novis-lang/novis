Returns the earliest time a worker (the part of the server that runs queued jobs) may start a
waiting background job.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `nextRunAt()` is one of its methods. It
is a `?Core\Time\Instant`. For a new job it is the time of `push`, or the `runAt` option when you
gave one. After a failed attempt, it is the time of the next try.

While the job is `Pending` (waiting to run), the result is a time. For a job that is running, done,
`Dead` or cancelled, the result is `null`. A worker may start the job later than this time, when
every worker is busy.

**The examples below** read the time of a job planned for later and of the next try after a failure.
The last one tells a user how long a job waits.
