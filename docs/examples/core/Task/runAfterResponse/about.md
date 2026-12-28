`Core\Task::runAfterResponse()` runs a callable (a function you pass to it) after the response is
sent, so the visitor does not wait for it.

Use it for work the visitor does not need to see: a receipt email, a webhook, an audit log. The call
only adds the callable to a list. The callables run when the request is finished, one at a time, in
the order you added them. In a command-line program, they run when the script ends.

The callables cannot change the response, so their `echo` output goes somewhere else. Under
`nvs run`, it prints after the script's own output. On a server and in `Core\Test::request`, all
output of one callable goes to the log as one record. The record's `output` field has at most
64 KiB of the output. Its `output_bytes` field is the length of the whole output.

Only the main code of the request or script can call `runAfterResponse`. Inside a task of
`Core\Task::all` or `Core\Task::map`, it throws a `RuntimeError`. It also throws one inside a
callable that `runAfterResponse` runs.

**Good to know:** the work is not saved anywhere. If the request ends with an uncaught error or
`exit`, the callables do not run. If the process stops, the work is lost. For work that must not be
lost, use a job queue.
