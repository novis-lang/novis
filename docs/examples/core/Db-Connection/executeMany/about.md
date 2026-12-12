Runs one statement once for every set of values, and says how many rows the whole batch wrote.

The first argument is the statement, written once. The second is an array of arrays: one inner
array per run, with that run's values as `Core\Db\Connection::execute` takes them. The result is the
sum of what every run changed. An empty second argument writes nothing and returns `0`. A
`Core\Time\Instant` is sent as UTC, with microseconds.

Every set must bind the same number of values, so an `inList` value has the same length in every
set. The result has no id of a new row, and no rows, because no single run owns them.

A batch is not a transaction. Each run is separate, so a failure in the middle leaves the earlier
writes in place. Wrap the call in `Core\Db\Connection::runTransaction` when you need all of it or
none of it.

The examples write three rows, give each row its own new value, and import a list of records.
