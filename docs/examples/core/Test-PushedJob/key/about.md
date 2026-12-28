`key()` returns the `key` option that your program gave to `Core\Queue::push` for a job. If the push
had no `key`, `key()` returns `null`. `Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for
each job, and `key()` is one of its methods.

A key stops the same job from being added twice. When your program adds a second job with the same
key to the same queue, `push` adds nothing. It returns the id of the first job, so the list has one
job.

Use `key()` to check that your program builds the right key. Two different jobs need two different
keys. With the key `digest` for every user, only the first user gets a job. With the key
`digest-42`, each user gets one. A key that changes on every call does not stop a second job.

**The examples below** show a daily digest with one key for each user, and a log job without a key.
The last one shows a payment form that is sent twice but adds one job.
