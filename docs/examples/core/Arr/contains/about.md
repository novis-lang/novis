Checks whether an array contains a value.

The result is `true` as soon as one entry is the value you are looking for, and `false` when no
entry is. The empty array gives `false`.

The comparison is always exact. There is no second way to compare and no extra argument to pass. A
string is only found by an equal string, letter for letter, and `"1"` never finds the number `1`.
Numbers are the one thing compared across types: a whole number and the same number written with a
fraction are equal, so `1` finds `1.0`.

You can call `contains` again and again on the same list. The first search reads the entries one by
one. A second search of the same array builds an index: a table from each value to its entry. After
that, every search finds the value in one step, however long the list is. This works for an array of
8 or more entries whose values are not arrays.

When you add an entry at the end of the array, the index stays. Any other change deletes the index,
and the next two searches build it again. A list written in the code with fixed values has its index
when the program starts. A class constant list has it too.

**Good to know:** this looks at the values, never at the keys. Use `Core\Arr::hasKey` to test a key,
and `Core\Arr::keyOf` when you need the key of the entry that was found.
