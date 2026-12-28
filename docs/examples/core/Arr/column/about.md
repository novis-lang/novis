Takes one named value out of every row and returns those values as one array.

Rows are arrays: the rows a database query returned, the lines of a CSV file, a list of records.
`Core\Arr::column` gives you the value of the same key in each row, in the order of the rows. A
row that does not have that key is skipped.

You can also choose the keys of the result with the `indexBy` option. For example,
`Core\Arr::column($rows, 'name', { indexBy: 'id' })` gives each `name` under the `id` of its row. If
two rows have the same `id`, the result has the `name` of the last one. A row without an `id` gets
the next free whole number as its key.

**Good to know:** the largest whole number a key can have is `9223372036854775807`. If the result
already uses it, a later row without the `indexBy` value has no free number. The method then throws a
`LogicError`.

**The examples below** show one value from every row and a list where some rows do not have the key.
The last one builds a lookup table with `indexBy`.
