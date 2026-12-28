`#[Core\Command]` has two fields, `name` and `about`. A command with no `name` is `E0767`, and a
`name` that is not a string is `E0401`. `about` is optional. `#[Core\Option]` has three fields,
`short`, `long` and `about`, and each is optional. Any other field is `E0454`. You can write
`#[Command(...)]` and `#[Option(...)]` after `use Core\Command;` and `use Core\Option;`.

Two commands with one name are `E0768`. This is true when they are in two classes, and when one method
has two `#[Core\Command]` lines with the same name. Two lines with different names on one method give
one command two names, and `Core\Command::help(null)` lists both.

A method that is not `static` is `E0789`. A return type other than `void` or `uint` is `E0789` too,
and that includes `int`. A variadic parameter (`...`) is also `E0789`. To take all words that are left,
give the last parameter without `#[Core\Option]` the type `array<tainted string>`. An `inout` parameter, which changes the
variable of the caller, is `E0789` as well. `#[Core\Option]` on a parameter of a method with no
`#[Core\Command]` is `E0766`.

Each option has a long form. It is `--` and the `long` value, or `--` and the parameter's name when
there is no `long`. With `short: "v"`, the option can also be written `-v`. Two options of one command
that are written the same way are `E0745`. For example, one parameter has `long: "name"`, and a second
parameter is called `$name`. Both options are `--name`, so this is `E0745`. Case matters, so
`short: "v"` and `short: "V"` can be used in one command.

Text must be able to convert to the type of each parameter. Any other type is `E0746`, with or without
`#[Core\Option]`. A `?tainted string` parameter is `E0746` too. The words come from outside your
program, which is what `tainted` means. So a plain `string` or `array<string>` is also `E0746`. `nvs check --fix` adds the word `tainted` for you.

`Core\Command::run` fills the parameters from the words after the command's name. An option may come
before, between or after the positional words. An option with a value is written `--retries 7`. The
form `--retries=7` is not an option. A `bool` option is `true` when it is written and `false` when it
is not, even with the default value `true`. An option with a default value may be left out. An enum
parameter takes the name of a case, written exactly, so `Fast` works and `fast` does not.

Novis does not add a `--help` option to your commands, so `deploy --help` is a usage error. Print the
help page with `Core\Command::help`.

A time value is a `Core\Time\Date`, `TimeOfDay`, `Instant` or `DateTime`. A `DateTime` needs its time
zone, as in `2026-03-14T09:00:00+01:00[Europe/Vienna]`. For a class that implements `Parses`, its
`parse` method makes the object from the text.

`Core\Attributes::get<Core\Command>` returns the `name` and `about` of one command.
`Core\Attributes::get<Core\Option>` returns the fields of one option.
