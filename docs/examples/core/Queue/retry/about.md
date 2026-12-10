Runs a dead job again. A job is dead when it used all its attempts, or when it threw
`Core\Queue\GiveUp`.

You pass the `Core\Queue\Id` that `Core\Queue::push` returned, or the `id()` of a job from
`Core\Queue::jobs`. `retry` moves the job back to the queue and returns `true`. The job keeps its
arguments, its errors, and the grants and limits it was pushed with. Its attempts start again at `0`.

`retry` returns `false` when no dead job has that id. For example, the job is still waiting, or an
earlier `retry` moved it. A made-up or changed id finds no job.

You need the `queue.purge` capability for the queue of the job. Without it, `retry` throws a
`RuntimeError`.

**Good to know:** a job pushed with a `key` gets its key back. If another waiting job has that key
now, the retried job runs without a key.

**The examples** on this page run one dead job again, run every dead job of a queue again, and add a
"Try again" button for a failed export.
