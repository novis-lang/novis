Runs a dead job again. A dead job is a job that failed on every attempt, or that threw
`Core\Queue\GiveUp`. A `Core\Mail\SendError` whose `kind` is not `TryLater` also makes a job dead.

You pass the `Core\Queue\Id` that `Core\Queue::push` returned, or the `id()` of a job from
`Core\Queue::jobs`. `retry` moves the job back to the queue and returns `true`. The job keeps its
arguments, its errors, and the grants and limits it was pushed with. Its attempts start again at `0`.

`retry` returns `false` when no dead job has that id. For example, the job is still waiting, or an
earlier `retry` moved it. `retry` also returns `false` for an id that `push` never returned.

You need the `queue.purge` capability for the queue of the job. Without it, `retry` throws a
`RuntimeError`.

**Good to know:** if the job was pushed with a `key`, it has that key again after `retry`. If
another waiting job has the same key now, the retried job runs without a key.

**The examples** run one dead job again and run every dead job of a queue again. The last one adds a
"Try again" button for a failed export.
