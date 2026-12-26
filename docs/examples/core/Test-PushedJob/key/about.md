`key()` returns the `key` option that your program gave to `Core\Queue::push` for a job. If the push
had no `key`, `key()` returns `null`. `Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for
each job, and `key()` is one of its methods.

A key stops the same job from being added twice. If an earlier job of the test in the same queue has the same key,
`push` adds no job and returns the id of the earlier job. So the list has the job once. This works in
a test the same way it works with a real queue.

Use `key()` to check that your program builds the right key. A key that is too short joins jobs that
should be separate. A key that changes on every call adds the same job twice.

**The examples below** show a daily digest with one key for each user, a log job without a key, and
a payment form that is sent twice but adds one job.
