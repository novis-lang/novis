`script()` returns the path of the script that a job runs. In a test, `Core\Test::pushedJobs()`
returns one `Core\Test\PushedJob` for each job, and `script()` is one of its methods.

The path is always absolute. If your program gave `Core\Queue::push` a relative path, such as
`'jobs/send-welcome.nvs'`, the path starts from the folder of the file with the `push` call. The
script file does not need to exist in a test, because no job runs.

`Core\Path::fileName` gives the last part of the path, such as `send-welcome.nvs`. Most tests
compare only that part. To compare the whole path, build it with `Core\Path::join` and
`Core\Path::thisDirectory()`.

Use `script()` to check that your program starts the right work. To test what the script itself
does, run it with `Core\Test::run`.

**The examples below** show a thumbnail job after an upload, an export that picks a script for each
file format, and a request that adds two jobs in a fixed order.
