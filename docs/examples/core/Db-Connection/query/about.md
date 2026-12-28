Runs one statement that reads rows, and returns all of them.

Use it for a `select`. It returns a `Core\Db\Rows` object. A `foreach` over that object reads one row
at a time. `all()` gives every row as an array, `count()` gives the number of rows, and `first()`
gives the first row or `null`.

The method first reads every row into memory. So you can run another statement inside the
loop. For a result too large for memory, use `Core\Db\Connection::queryEach`.

A value never goes into the text of the statement. Write a `?` or a `:name` for each value, and pass
the values as the second argument. A value that looks like SQL stays a value.

A value can be a `Core\Time\Instant`. It is sent in UTC, and SQLite stores it as text. The
`time_zone` of the connection must be UTC, or the call throws a `LogicError`.

**Good to know:** some dates and times in a database have no `Core\Time` value. Examples are
`0000-00-00` in MySQL and `24:00:00` in PostgreSQL. A result with such a value throws a
`RuntimeError`. Cast the column to text in the statement to read it.
