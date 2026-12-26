`Core\Test::sentCli()` returns every command your program ran after the first
`Core\Test::answerProcess` call. The list is in the order the commands ran, and the first command
comes first. Each item is a `Core\Test\SentCommand`.

A `SentCommand` has two methods. `path()` returns the path of the program, as your code wrote it.
`argv()` returns the arguments as a list of strings. The path is not in that list.

A command that threw a `LogicError` because it had no result is in the list too. So a test can see
every command the code tried to run. Reading the list does not clear it. Before the first
`answerProcess` call, the list is empty.

Code of a package can call `sentCli` only under `nvs test`. Otherwise it throws a `LogicError`. A
package is code that a line of `[grants]` limits.

**The examples below** show how to read the commands, a command that had no result, and a test of a
deploy method that must stop after a failed step.
