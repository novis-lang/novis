Lists the background jobs of one queue that are in one state. An admin page uses it to show the
jobs that wait, or the jobs that failed.

`jobs` returns an array of `Core\Queue\JobStatus`, newest job first. The array is empty when no job
matches. `State::Dead` lists the jobs that failed on every attempt, and `lastError()` says why.

The limit must be from `1` to `1000`. Any other value throws a `LogicError`.

The `id()` of each job is equal (`==`) to the id that `Core\Queue::push` returned. You can pass it
to `cancel`, `delete`, `retry` or `status`.

`jobs` throws an `IOError` when it cannot read one row of the queue's database table. This happens
only when somebody changed the table by hand.

**Good to know:** the list contains every job of the queue, including jobs that other code added.
So `jobs` needs the `queue.purge` capability for the queue. A capability is a permission that the
server configuration gives your program.

**The examples** list the waiting jobs, show why the failed jobs failed, and cancel every waiting
job a few at a time.
