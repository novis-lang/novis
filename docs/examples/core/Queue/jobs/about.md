Lists the background jobs of one queue that are in one state. An admin page uses it to show the
jobs that wait, or the jobs that failed.

`jobs` returns an array of `Core\Queue\JobStatus`, with the newest job first. The array is empty
when no job matches. `State::Dead` lists the jobs that failed for good, and `lastError()` says why
each one failed. A dead job is a job that failed on every attempt.

The limit must be from `1` to `1000`. Any other value throws a `LogicError`. For a long queue, call
`jobs` again after you handle each batch.

The `id()` of each job is the id that `Core\Queue::push` returned. You can pass it to `cancel`,
`delete`, `retry` or `status`.

**Good to know:** the list contains every job of the queue, also the jobs that other code added.
So `jobs` needs the `queue.purge` capability for the queue, as `Core\Queue::purge` does. A
capability is a permission that the server configuration gives your program.

**The examples** on this page list the waiting jobs, show why the failed jobs failed, and cancel
every waiting job a few at a time.
