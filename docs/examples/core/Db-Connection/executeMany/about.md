Runs one statement once for every set of values, and says how many rows the whole batch wrote.

`Core\Db\Connection::executeMany` is the method for writing a group of rows with a single call. The
first argument is the statement, written once. The second is an array of arrays: one inner array per
run, each holding that run's values in the form `Core\Db\Connection::execute` takes. The result is a
whole number, the sum of what every run changed. An empty second argument writes nothing and the
result is `0`. A `Core\Time\Instant` in a set is sent as UTC, with microseconds.

Every set must bind the same number of values, because there is only one statement. So an `inList`
value must have the same length in every set. Sets that need another length go in another call.
The result has no id of a new row, and no rows. A batch has many runs, so no single run's id or rows can be returned.

A batch is not a transaction. Each run is separate, so a failure in the middle leaves the
earlier writes in place. Wrap the call in `Core\Db\Connection::runTransaction` when you need all of it
or none of it.

The examples write three rows, give each row its own new value, and import a list of records.
