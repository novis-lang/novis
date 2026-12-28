`Core\Task::runAfterResponse()` runs a callable (a function you pass to it) after the response is
sent, so the visitor does not wait for it.

Use it for a receipt email, a webhook or an audit log. The call only adds the callable to a list.
The callables run when the request is finished, one at a time, in the order you added them. In a
command-line program, they run when the script ends.

The callables cannot change the response. On a server, the `echo` output of each callable goes to
the log as one record, with at most 64 KiB of the output. Under `nvs run`, it prints after the
script's own output.

Only the main code of the request or script can call `runAfterResponse`. Inside a task of
`Core\Task::all` or `Core\Task::map`, it throws a `RuntimeError`. It also throws one inside a
callable that `runAfterResponse` runs.

**Good to know:** the work is not saved anywhere. If the request ends with an uncaught error or
`exit`, the callables do not run. If the process stops, the work is lost. For work that must not be
lost, use a job queue.
