The error a database throws when it does not accept a statement.

A key that is already taken, an empty required column and a deadlock all throw this one error. Its
`kind` property names the reason from one fixed list, so the same code handles PostgreSQL, MySQL and
SQLite. For a duplicate email address, your program can show the user a message. For a deadlock,
it can run the statement again. The `sql` property is the statement your program wrote.

A serialization failure means that two transactions changed the same rows at the same time. The
database stopped one of them. When a job of `Core\Queue` throws a deadlock or a serialization
failure, the job waits at least one second before it runs again.

**The server's own text** is in `serverMessage`, never in `message`. The server's text can contain
a value your program sent. When the statement may contain a `secret` value, such as a password,
`serverMessage` is `null`. `serverMessage` and `constraint` are a `tainted string`: text from
outside your program, which you check or escape before use.

**Good to know:** a mistake in the call itself is a `LogicError`. An example is a value the driver
cannot send.
