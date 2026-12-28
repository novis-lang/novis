`#[Core\Command]` makes a static method a command for the command line, and `#[Core\Option]` makes
one of its parameters an option. The compiler checks every command.

A command needs a `name:`, the word that selects it. Each name is unique in the program. A
parameter without `#[Core\Option]` gets its value from its position after the command's name. A `bool`
option is a flag: it is `true` when the user writes it.

The words on the command line are text, so each parameter needs a type that text converts to:

- `tainted string` (text from outside that your code must check before use),
- `int`, `uint`, `decimal`, `bool`, an enum or `Core\Uuid`,
- a set of allowed values such as `'a'|'b'`,
- a time value in ISO form, such as `2026-03-14`,
- your own class that implements `Parses`.

A word that does not convert is a usage error. The last parameter without `#[Core\Option]` may be an
`array<tainted string>`. It gets all remaining words. The method returns `void`, or the exit status
as a `uint`.

`Core\Command::run()` calls the command that the first word names. `Core\Command::help` returns the
help text.
