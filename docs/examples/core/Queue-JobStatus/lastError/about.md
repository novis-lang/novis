Returns the error of the last failed attempt of a background job, or `null` when no attempt has
failed.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `lastError()` is one of its values. It
is a `?Core\Queue\AttemptError`. When an attempt throws an error, the worker saves the class of the
error, its message and the time the attempt started. `lastError()` returns the newest of these
errors, so a job that failed three times shows the third error.

The error stays after a later attempt succeeds, so a `Succeeded` job can still have one. A `Dead`
job keeps its errors too.

**Good to know:** the message may contain text from another server, such as a mail server's reply.
It is `tainted` (it may contain text from outside your program), so check it before you put it
into HTML.

**The examples below** show why a job failed, show that only the newest error is returned, and print
the reason on an admin page.
