`argv()` returns the arguments of one command that your program ran in a test. You get the command
from `Core\Test::sentCli()`. It lists the commands that ran after the first
`Core\Test::answerProcess` call.

The result is a list of strings, in the order your code passed them to `Core\Process::run` or
`Core\Process::spawn`. The path of the program is not in the list. A command with no arguments
returns an empty list. Each argument is one item, even when it has spaces in it.

**The examples below** show how to read the arguments, a command with no arguments, and a test that
checks a folder name with spaces is passed as one argument.
