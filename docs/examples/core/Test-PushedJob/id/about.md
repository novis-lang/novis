`id()` returns the `Core\Queue\Id` of a job that your program added to the queue during a test. It
is the same id that `Core\Queue::push` returned to your program. `Core\Test::pushedJobs()` returns one
`Core\Test\PushedJob` for each job, and `id()` is one of its methods.

To compare two ids, call `toString()` on each id, and compare the two strings. Do not use `==` on
the ids themselves. Two ids of the same job are two separate objects, so `==` gives `false`.

When a push has a `key`, and an earlier job of the test has the same key, `push` returns the id of the
earlier job. The list has that job once, so `id()` returns the id that both calls returned.

Use `id()` to check that your program saves or sends the right id. A program often sends the id to
the client or saves it, so it can ask for the status of the job later.

**The examples below** show a request that sends the id of an export job to the client, an upload
that saves one id for each photo, and an id that is saved as text and read back.
