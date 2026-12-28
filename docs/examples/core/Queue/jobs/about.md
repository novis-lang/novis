Lists the background jobs of one queue that are in one state. An admin page uses it to show the
jobs that wait, or the jobs that failed.

`jobs` returns an array of `Core\Queue\JobStatus`, newest job first. The array is empty when no job
matches. With `State::Dead`, it returns the jobs that failed and do not run again. `lastError()` of
such a job says why.

The limit must be from `1` to `1000`. Any other value throws a `LogicError`.

The `id()` of each job is equal (`==`) to the id that `Core\Queue::push` returned. You can pass it
to `cancel`, `delete`, `retry` or `status`.

`jobs` throws an `IOError` when the database cannot be reached or rejects the query.

**Good to know:** the list also contains the jobs that other code added to the queue. So `jobs` needs a
capability, which is a permission in `nvs.toml`. It is `queue.purge`, the same one that `delete`,
`purge` and `retry` need.

**The examples** list the waiting jobs, show why the failed jobs failed, and cancel every waiting
job a few at a time.
