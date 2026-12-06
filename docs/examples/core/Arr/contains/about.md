Checks whether an array contains a value.

The result is `true` when one entry is the value, and `false` when no entry is. The empty array
gives `false`.

A string is only found by an equal string, and `"1"` never finds the number `1`. A number finds
the same number of another type, so `1` finds `1.0`.

The first search reads the entries one by one. The second search of the same array builds an
index. An index is a table that gives the position of each value. After that, every search finds
the value in one step, however long the array is. This works for an array of 8 or more entries
that contains no arrays. When you add an entry at the end, the index stays. When you set, remove
or sort entries, the index is deleted. An array in a class constant has its index when the program
starts.

**Good to know:** this looks at the values, never at the keys. Use `Core\Arr::hasKey` to test a
key, and `Core\Arr::keyOf` to get the key of the entry that was found.
