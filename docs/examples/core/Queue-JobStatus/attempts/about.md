Returns how many times a worker (the part of the server that runs queued jobs) has started one
background job.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `attempts()` is one of its methods. It
is a `uint`. A new job returns `0`. Each time a worker starts the job, the number goes up by one,
whether the attempt fails or succeeds. The number stays the same after the job is done or cancelled.
It also stays the same in the dead-letter table (the table of jobs that will not run again).

`maximumAttempts()` minus `attempts()` is the number of attempts left.

**Good to know:** a job can succeed after one or more failed attempts. Then `attempts()` is more
than `1`, and `lastError()` still returns the error of the last failed attempt.

**The examples below** read the attempts of a new job and a failed job. They show that a finished
job keeps its number, and list the jobs that needed more than one attempt.
