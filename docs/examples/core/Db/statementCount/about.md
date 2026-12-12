Returns how many database statements the current request has run so far.

Each call to `query`, `execute` or `executeMany` counts as one statement. `executeMany` counts as one,
even when it writes many rows. A transaction also counts its `BEGIN` and its `COMMIT` or `ROLLBACK`.
So a transaction with two updates adds 4 to the count. A statement that throws an error is not
counted.

The count belongs to one request. Each request starts at `0`, and a request never sees the count of
another one. A `Core\Task` is a function that runs at the same time as the rest of the request. A statement that
a task runs is added to the count when that task ends. In a
command, the count covers the whole program. In a test, each test case starts at `0`.

The most common use is in a test. A page that shows a list should read it with one query, and not
with one query for each row. A test reads the count before and after the page runs, and fails when
the difference grows with the number of rows.

**Good to know:** reading the count runs no statement and does not change it.
