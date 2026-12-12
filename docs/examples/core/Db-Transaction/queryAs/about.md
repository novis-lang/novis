Runs one statement inside a transaction, and returns every row as an object of the class you name.

`Core\Db\Transaction::queryAs` runs the statement as `Core\Db\Transaction::query` does, and a
`Core\Time\Instant` value is sent as UTC. You write the class in angle brackets, as in
`queryAs<Note>`, and each row is built into a `Note`. The result is a `Core\Db\Rows` object, as for
`query`.

A class with the `#[Db\Derive]` attribute gets one property for each column with the same name. A
class can also have a `fromRow` method that builds the object from the row. Use it to read several
columns into one property.

A text column can only fill a `tainted string` property. A binary column can only fill a `tainted
bytes` property. `tainted` means the value came from outside the program. This is the same as for
`Core\Db\Connection::queryAs`.

The objects can contain data that the transaction wrote. If the transaction is rolled back, that
data no longer exists in the database. The objects you already built still exist.

The examples read what the transaction wrote as objects, build each object from several columns, and
claim a batch of jobs.
