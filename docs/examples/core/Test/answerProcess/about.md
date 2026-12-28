`Core\Test::answerProcess()` sets a fake result for a program that your code runs with
`Core\Process::run` or `Core\Process::spawn`. The result has `stdout`, `stderr` and `exitCode`.
The output is empty and the exit code is `0` when you do not give them.

After the first call, your code starts no real programs in this test. When your code runs a path
for which you set no result, the call throws a `LogicError`. So a test never runs a real program by mistake.

The path must match exactly. `git` and `/usr/bin/git` are two different paths. A second call with
the same path replaces the first result. Your code also needs the
permission in `nvs.toml` to run that program, even when the result is fake.

With `spawn`, `readStdout()` and `readStderr()` return the output of the result, and `wait()`
returns the exit code. Text sent with `writeStdin()` is not used.

You can call `answerProcess` in a test and in a command-line program. In server code, it throws a
`LogicError`. Server code is a request, a connection, a scheduled task or a queued job. There is one
exception: a request that a test sends with `Core\Test::request` may call it.

Code of a package can call it only under `nvs test`. A package here is code that has its own line in
the `[grants]` table of `package.toml`. That line says what the package may do.

**The examples below** show a fake result for `run` and a fake result for `spawn`. The last one tests
a method that runs a tool that can fail.
