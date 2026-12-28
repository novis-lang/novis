Runs a command-line program. It reads the words the program was started with and calls the command
they name. The result is the exit status for your program.

You mark each command's method with `#[Core\Command]`. Novis builds a table of them while it
compiles your program, and `Core\Command::run` matches the command line against that table. The
first word chooses the command. The words after it fill that command's parameters, converted to the
types the parameters were declared at. When an option is written twice, the last value is used.

A parameter for text has the type `tainted string`, because the text comes from outside your program.
A list of the remaining words is an `array<tainted string>`. A plain `string` there does not compile.

The result is the number the command's method returned, or `0` for a method declared `void`. If the
command does not exist, or a word cannot be converted, the usage page is written to standard error.
The result is then `2`. Your program gives the result to `exit`.

**Good to know:** some mistakes are found before the program runs. For example, a parameter does not
compile if text cannot be converted to its type.
