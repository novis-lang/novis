`Core\Test::answerProcess()` sets a fake result for a program that your code runs with
`Core\Process::run` or `Core\Process::spawn`. The result has `stdout`, `stderr` and `exitCode`. The
defaults are an empty output and the exit code `0`.

After the first call, your code starts no real programs. When your code runs a path for which you
set no result, the call throws a `LogicError`.

The path must match exactly. `git` and `/usr/bin/git` are two different paths. A second call with
the same path replaces the first result. Your code still needs the permission in `nvs.toml` to run
that program.

With `spawn`, `readStdout()` and `readStderr()` return the output of the result, and `wait()`
returns the exit code. Text sent with `writeStdin()` is not used.

You can call `answerProcess` in a test and in a command-line program. In server code, it throws a
`LogicError`, except in a request that a test sends with `Core\Test::request`. A package (a
namespace with its own line in `[grants]` of `package.toml`) can call it only under `nvs test`.

**The examples below** fake a result for `run` and for `spawn`, and test a tool that can fail.
