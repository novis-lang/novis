Runs a dead job again. A dead job is a job that failed on every attempt. A job is also dead when it
threw `Core\Queue\GiveUp`, or a `Core\Mail\SendError` whose `kind` is not `TryLater`.

You pass the `Core\Queue\Id` that `Core\Queue::push` returned, or the `id()` of a job from
`Core\Queue::jobs`. `retry` moves the job back to the queue and returns `true`. A worker (the part of
the server that runs queued jobs) then runs it. The job keeps its arguments, errors, permissions and
limits. Its attempts start again at `0`.

`retry` returns `false` when no dead job has that id, for example because the job is still waiting.

You need the capability `queue.purge` for the queue of the job. A capability is a permission in
`nvs.toml`. Without it, `retry` throws a `RuntimeError`.

**Good to know:** the `key` option of `push` stops a second waiting job with the same key. If another
waiting job has the key of the dead job now, the dead job runs again without a key.

**The examples** run one dead job again, run every dead job of a queue again, and add a "Try again"
button.
