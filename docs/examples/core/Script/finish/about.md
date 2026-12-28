`Core\Script::finish()` ends the script at once, from any place in the code. The call does not return,
and no code after it runs. The exit status is `0`, because a script that finished did not fail.

Before the script ends, every `finally` block between the call and the top of the script runs, so files and
connections are closed. `finish()` is not an error, so no `catch` block runs, not even a `catch` for
`Throwable`. If a `finally` block throws an error on the way, the script
still ends, and the error is written to the log. After the `finally` blocks, the functions added with
`Core\Script::onExit()` run. Each one receives a `Core\Script\ExitReport`, which says how the script
ended. Here its reason is `Finish`.

On a server, the response that the handler already set is sent. Work added with
`Core\Task::runAfterResponse` still runs.

**The examples below** show a job that stops when there is nothing to do. Then they show the
`finally` blocks that run before the script ends. The last one answers a request at once while the
site is under maintenance.
