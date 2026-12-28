`key()` returns the `key` option that your program gave to `Core\Queue::push` for a job. If the push
had no `key`, `key()` returns `null`. `Core\Test::pushedJobs()` returns one `Core\Test\PushedJob` for
each job, and `key()` is one of its methods.

A key stops the same job from being added twice. When your program adds a second job with the same
key to the same queue, `push` adds nothing. It returns the id of the first job, so the list has one
job.

Use `key()` to check that your program builds the right key. Two different jobs need two different
keys. For example, a job sends each user a daily summary. With the key `digest` for every user, only
the first user gets a job. Put the user's id in the key, such as `digest-42` for user 42, and each user
gets one. If the key is different on every call, the same job can be added twice.

**The examples below** show a daily summary email with one key for each user, and a log job without a key.
The last one shows a payment form that is sent twice but adds one job.
