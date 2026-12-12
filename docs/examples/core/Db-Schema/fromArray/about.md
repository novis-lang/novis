Reads a schema out of the array that describes it.

`Core\Db\Schema::fromArray` takes an array and returns a `Core\Db\Schema`. You can compare it with a
database, or change a database to match it.

The array has one key, `tables`: a list of tables. Each table needs `name` and `columns`. It can
also have `primary_key`, `unique` and `indexes`. Each column needs `name` and `type`. It can also
have `null`, `default` and `identity`. The database fills an `identity` column with the next number.
A time type may give its digits of a second, from 0 to 6: `datetime(3)` keeps milliseconds. Without
a number, the database default is used.

Every rule is checked here, so the schema works on all five databases. A wrong array throws a
`LogicError` that names the problem: an unknown column type, a time precision above 6, or a key that
is not allowed.

The schema you get back is normalized: every key you left out is filled in, and the tables are in
name order.

**The examples below** write the tables a program needs, catch the error a wrong array throws, and
bring a database up to a schema that arrived as JSON.
