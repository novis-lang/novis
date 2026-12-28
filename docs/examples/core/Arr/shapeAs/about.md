Converts an array to the type you write in the call. Use it for form and query values, which are
always text.

The type goes between angle brackets. It can be a shape (a list of fields and their types), such as
`{ name: string, age: int }`. It can also be a class with the attribute `#[Core\Json\Derive]`, which
lets Novis create the object from an array. A class that is the type of a field needs the attribute
too. Each field is converted to its type with `as`, and other keys are left out. Write `array<T>` to
read a whole list.

Text from a form or a query string is tainted, which means it comes from outside your program. If a
field of your type receives such text, give it the type `tainted string`.

A field can also be a time value or a `Core\Uuid`, read from text. A date or a time is written in
the ISO format, such as `2026-05-14`. A `Duration` is text such as `1h30m`. A `Zone` is the name of
a time zone, such as `Europe/Vienna`.

**Good to know:** a missing field, or a value that cannot be converted, throws a `ParseError`. Its
`issues` list has a `path` and a `tainted string` `message` for each failed field. A form can then
show every problem.

**The examples below** read a form, order lines, a search query and a date with a time.
