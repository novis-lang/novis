`Core\Test::sentCli()` returns every command your program ran after the first
`Core\Test::answerProcess` call. `answerProcess` sets a fake result for a command, so a test does not
start the real program. The list is in the order the commands ran. Each item is a
`Core\Test\SentCommand`.

A `SentCommand` has two methods. `path()` returns the path of the program, as your code wrote it.
`argv()` returns the arguments as a list of strings. The path is not in that list.

If you gave no fake result for a command, running it throws a `LogicError`. That command is in the
list too. So a test can see every command the code tried to run. Reading the list does not clear
it. Before the first `answerProcess` call, the list is empty.

Code of a package can call `sentCli` only under `nvs test`. Otherwise it throws a `LogicError`. A
package here is code that has its own line in the `[grants]` table of `package.toml`. That line says
what the package may do.

**The examples below** show how to read the commands, and what the list has when a command has no
fake result. The last one tests a deploy method that must stop after a failed step.
