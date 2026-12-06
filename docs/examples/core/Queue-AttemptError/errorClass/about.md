Gives the name of the error class that the last failed attempt of a job threw.

`Core\Queue::status` returns a `Core\Queue\JobStatus`. Its `lastError()` returns a
`Core\Queue\AttemptError` for the last attempt that failed, and `errorClass()` gives the full class
name, such as `Core\Mail\SendError`. A job that has not failed yet has no error, so `lastError()`
returns `null`.

A worker (the part of the server that runs queued jobs) saves the error when an attempt fails. The
job keeps the error while it waits for the next try. The job also keeps the error after the queue
moves it to the dead-letter table (the table of jobs that will not run again).

Use the class name to decide what to do. After a `Core\Mail\SendError`, the same send often works
on a later attempt. A `TypeError` needs a fix in your code.

**Good to know:** if the saved error cannot be read, `lastError()` returns `null`. It does not throw
an error.

**The examples below** read the class of one failed job and show that a new job has no error. The
last one counts failed jobs by the class of their error.
