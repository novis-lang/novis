Returns the error of the last failed attempt of a background job, or `null` when no attempt has
failed.

`Core\Queue::status` returns a `Core\Queue\JobStatus`, and `lastError()` is one of its methods. It
is a `?Core\Queue\AttemptError`. A worker is the part of the server that runs queued jobs. When an
attempt throws an error, the worker saves the class of the error, its message and the start time.
`lastError()` returns the newest of these errors, so a job that failed three times shows the third
error.

The error stays after a later attempt succeeds, so a `Succeeded` job can still have one.
`Succeeded` means an attempt finished without an error. A `Dead` job keeps its errors too.
`Dead` means the job used all its attempts and will not run again.

**Good to know:** the message may contain text from another server, such as a mail server's reply.
It is `tainted` (it may contain text from outside your program), so check it before you put it
into HTML.

**The examples below** show why a job failed and that only the newest error is returned. The last
one prints the reason on an admin page.
