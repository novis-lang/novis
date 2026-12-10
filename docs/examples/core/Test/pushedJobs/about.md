`Core\Test::pushedJobs()` returns every job your program added to the queue during the current
test. Under `nvs test`, `Core\Queue::push` writes nothing to the database, and no worker runs the
job.

`push` still checks its arguments and the `[queue]` block in `nvs.toml`, and throws the same errors
as in production. The list includes the jobs of the test, of its `Core\Test::request` requests and
of its `Core\Test::run` runs, in the order pushed. Each test starts with an empty list.

A push with a `key` works as it does with a database. If an earlier job of the test has the same
key, `push` returns the id of that job, and the list has the job once.

Each item is a `Core\Test\PushedJob`, with methods such as `script()`, `arguments()` and `id()`. To
test what a job does, run its script with `Core\Test::run`. Outside `nvs test`, the list is empty.

The examples below show a welcome job, a receipt job that a request adds, and a report job with a
key.
