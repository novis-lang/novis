`Core\Test::answerProcess()` gives a fake result to the programs your code runs with
`Core\Process::run` and `Core\Process::spawn`. The result has `stdout`, `stderr` and `exitCode`.
The output is empty and the exit code is `0` when you do not give them.

After the first call, your code starts no real programs in this test. A command whose path has no result
throws a `LogicError`. So a test never runs a real program by mistake.

The path must match exactly. `git` and `/usr/bin/git` are two different paths. A second call with
the same path replaces the first result. The configuration still decides which programs your code
may run.

With `spawn`, `readStdout()` and `readStderr()` return the output of the result, and `wait()`
returns the exit code. Text sent with `writeStdin()` is not used.

In server code, `answerProcess` throws a `LogicError`.

Code of a package can call it only under `nvs test`. A package is code that a line of `[grants]` limits.

**The examples below** show a fake result for `run`, a fake result for `spawn`, and a test of a
method for a tool that can fail.
