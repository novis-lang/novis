Gives the name of the error class that the last failed attempt of a job threw.

`Core\Queue::status` returns a `Core\Queue\JobStatus`. Its `lastError()` returns a
`Core\Queue\AttemptError` for the last attempt that failed, and `errorClass()` gives the full class
name, such as `Core\Mail\SendError`. A job that has not failed yet has no error, so `lastError()`
returns `null`.

The worker saves the error when an attempt fails. The job keeps it while it waits for the next try.
It also keeps it after it moves to the dead-letter table (the table of jobs that no worker runs
again). Use the class name to decide what to do. A `Core\Mail\SendError` often passes by itself,
and a `TypeError` needs a fix in your code.

**Good to know:** if the saved error cannot be read, `lastError()` returns `null`. It does not throw
an error.

**The examples below** read the class of one failed job, show that a new job has no error, and count
failed jobs by the class of their error.
