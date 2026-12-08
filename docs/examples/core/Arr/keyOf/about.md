Finds the key of the first entry that has a value.

The key is returned as a `string`, also when the array is a list. In a list the keys are the
positions, so the first entry gives `"0"`. When no entry has the value, the result is `null`. The
result is never `false`, so you cannot confuse "not found" with the key `"0"`.

Only the first entry is found. When two entries have the same value, the one that was put in first
is the one you get.

The value is compared exactly, the same way `Core\Arr::contains` compares it. The first search reads
the entries one by one. From the second search of the same unchanged array, the value is found in
one step, as with `Core\Arr::contains`. The page of `Core\Arr::contains` says when an array has no
index. With or without an index, you get the same key. Use `Core\Arr::contains` when you only want to
know whether the value is there at all.
