Runs one statement once for every set of values inside a transaction, and says how many rows the
whole batch wrote.

The first argument is the statement, written once. The second is an array of arrays: one inner
array per run, with that run's values as `Core\Db\Transaction::execute` takes them. The result is
the sum of what every run changed. An empty second argument writes nothing and returns `0`. A
`Core\Time\Instant` is sent as UTC, with microseconds.

Every set must bind the same number of values, so an `inList` value has the same length in every
set.

The difference from `Core\Db\Connection::executeMany` is what happens when a run in the middle
fails. On the connection, the runs before it stay in the database. Here, if your function does not
catch the error, the transaction is rolled back. The whole batch is removed, and so is everything
else the transaction wrote.

The examples write three rows, show a batch that is removed again, and import a list of records
under a row that describes the import.
