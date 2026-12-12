Runs one statement that reads rows, and returns every row as an object of the class you name.

`Core\Db\Connection::queryAs` works like `Core\Db\Connection::query`. You write the class in
angle brackets, as in `queryAs<Person>`, and each row becomes a `Person`.

`#[Db\Derive]` on a class fills each property from the column with the same name. A class can also
write its own `fromRow` method to combine several columns into one property.

A `tainted` value came from outside the program. A value in a database may come from
a visitor. So a text column fills only a `tainted string` property, and a binary column only a
`tainted bytes` property. A tainted value cannot go into a query or a page until you check it.

A `Core\Time\Instant` property reads every timestamp column. A column with no time zone, such as
`DATETIME` in SQLite, is read in the `time_zone` of the `[db.<name>]` block. The default is UTC.

A PostgreSQL array column with `NULL` elements needs an `array<?T>` property. Any value
that does not fit its property throws an error that names the column.

The examples read rows into a class, build one with `fromRow`, and pass typed rows to the rest
of a program.
