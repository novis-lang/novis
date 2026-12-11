Runs one statement that reads rows, and returns every row as an object of the class you name.

`Core\Db\Connection::queryAs` runs the statement as `Core\Db\Connection::query` does. You
write the class in angle brackets, as in `queryAs<Person>`, and each row is built into a `Person`.
The result is a `Core\Db\Rows` object, as for `query`.

`#[Db\Derive]` on a class fills each property from the column with the same name. A class can also
write its own `fromRow` method. That method builds the object, and it can combine several columns
into one property.

A text column fills only a `tainted string` property, and a binary column only a `tainted bytes`
property. A value in a database may come from a visitor. `tainted` keeps it out of a query or a page
until you check it. A plain `string` property does not compile.

A PostgreSQL array column with `NULL` elements needs an `array<?T>` property. Any value
that does not fit its property throws an error that names the column.

The examples read rows into a class, build a class from a row with `fromRow`, and pass typed rows
from one method to the rest of a program.
