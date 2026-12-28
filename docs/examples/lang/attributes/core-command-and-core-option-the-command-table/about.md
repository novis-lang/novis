`#[Core\Command]` makes a static method a command for the command line, and `#[Core\Option]` makes
one of its parameters an option. The compiler collects every command into one table and checks it.

A command needs a `name:`, the word that selects it, and the name is unique in the program. A
parameter without `#[Core\Option]` gets its value from its position after the command's name. A `bool`
option is a flag: it is `true` when the user writes it.

The words on the command line are text, so each parameter needs a type that text converts to. A
`tainted string` is text from outside your program, which your code must check before use. These
types are allowed:

- `tainted string`, `int`, `uint`, `decimal`, `bool`, an enum or `Core\Uuid`,
- a time value, written as ISO text such as `2026-03-14`,
- a class of your own that implements the interface `Parses`. Its `parse` method makes the object from
  the text.

The last parameter without `#[Core\Option]` may be an `array<tainted string>`. It gets all words that
are left. A word that does not convert is a usage error. The method returns `void` or the exit status as a `uint`.

`Core\Command::run()` calls the command that the first word names. `Core\Command::help` returns the
help page of one command, or the list of all commands. `Core\Attributes::get` reads the fields of a
command or an option.

The fourth example shows an option that does not compile. The fifth reads a date and a moment in
time from the command line.
