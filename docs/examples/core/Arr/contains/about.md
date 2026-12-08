Checks whether an array contains a value.

The result is `true` when one entry is the value, and `false` when no entry is. The empty array
gives `false`.

A string is only found by an equal string, so `"1"` never finds the number `1`. A number finds the
same number of another type, so `1` finds `1.0`.

The first search reads the entries one by one. The second search of the same array builds an index.
An index is a table that gives the position of each value. After that, each search takes one step.
This works for an array of 8 or more entries that contains no arrays. Adding an entry at the end
keeps the index, and any other change deletes it.

Each time a change deletes the index, the array needs more searches before it gets a new index.
First it needs 2, then 4, then 8, and at most 64. An array that contains a `float` larger than 2^53 gets no index. The
result is the same with or without an index.

**Good to know:** this looks at the values, never at the keys. Use `Core\Arr::hasKey` to test a
key.
