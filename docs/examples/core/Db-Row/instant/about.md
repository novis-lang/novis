Reads one column of a row as a moment in time.

`Core\Db\Row::instant` takes the name of a column and returns a `Core\Time\Instant`. That is one
point in time, the same everywhere on Earth, such as the second an order was paid. It reads every timestamp column.

- `TIMESTAMPTZ` in PostgreSQL and `datetimeoffset` in SQL Server store their own time zone. The
  method uses that time zone.
- `DATETIME`, `TIMESTAMP` and `datetime2` store no time zone. The method reads the value in the
  `time_zone` that the connection's `[db.<name>]` block sets. Without that setting, the time zone
  is UTC.

In SQLite, a column declared `TIMESTAMPTZ` uses the offset written in the text, such as `+01:00`. A column declared
`DATETIME` reads in the connection's `time_zone`, like the other databases.

The result is `null` when the column has no value in this row, so the type you get back is
`?Core\Time\Instant`. Test it for `null` before you use it.

The method throws a `LogicError` when the row has no column with that name, and when the column is
not a timestamp. A column that holds a calendar day is read with `Core\Db\Row::date`, and a clock
reading with `Core\Db\Row::time`.
