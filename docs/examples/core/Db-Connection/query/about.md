Runs one statement that reads rows, and returns all of them.

`Core\Db\Connection::query` is the method for a `select`. It returns a `Core\Db\Rows` object. A
`foreach` over that object reads one row at a time. `all()` gives every row as an array, `count()`
gives the number of rows, and `first()` gives the first row or `null`.

The method reads every row into memory before it returns. So the next statement can run while you
are still reading the rows. For a result too large for memory, use
`Core\Db\Connection::queryEach` instead.

A value never goes into the text of the statement. Write a `?` for each value, or a `:name` for
each, and pass the values as the second argument. A value that looks like SQL stays a
value.

A value can be a `Core\Time\Instant`. It is sent in UTC, with microseconds. SQLite stores it as
text, such as `2026-03-01 09:30:00.000000+00:00`. The `[db.<name>]` block in `nvs.toml` configures
the connection. If its `time_zone` is not UTC, a call with an `Instant` value throws a `LogicError`.
The message tells you to set `time_zone = "UTC"`.

**Good to know:** some dates and times in a database have no `Core\Time` value. Examples are
`0000-00-00` in MySQL and `24:00:00` in PostgreSQL. A result with such a value throws a
`RuntimeError`. Cast the column to text in the statement to read it.

The examples read rows one at a time, read a result without a loop, and build a report from
named values that include `Instant` values.
