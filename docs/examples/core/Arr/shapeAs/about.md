Converts an array, such as the values of a form, to the type you write in the call.

The type goes between angle brackets. It can be a shape (a list of fields and their types), such as
`{ name: string, age: int }`. It can also be a class with the attribute `#[Core\Json\Derive]`. If a
field has one of your classes as its type, that class needs the attribute too. Each field is
converted with `as`, and other keys are left out. To read a list, write a type such as
`array<Order>`.

Text from a form or a query string is tainted, which means it comes from outside your program. A
field for such text needs the type `tainted string`.

A field can also be a time value or a `Core\Uuid`, read from text such as `2026-05-14`.

**Good to know:** a missing field, or a value that cannot be converted, throws a `ParseError`. Its
`issues` list has a `path` and a `message` for each failed field. A form can show every problem.

**The examples below** read a form, order lines, a search query and a date with a time.
