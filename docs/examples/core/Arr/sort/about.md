Returns the values of an array in order, from the smallest to the largest.

The keys are renumbered from `0`, so the result is a plain list. Write `{ preserveKeys: true }` to keep
every value under its own key. Write `{ order: Core\Arr::Order::Desc }` for the largest value first. Values
that count as equal keep the order they were added in.

Two numbers are compared as numbers. Two strings are compared character by character, so `"10"` comes
before `"9"`. A number and a string have no order, so an array with both throws an error. Two objects
are compared with `compareTo`, so their class must implement `Comparable`. Objects of different
classes throw a `LogicError`. Write `{ by: ... }` with a function that returns the value to sort on. Write `{ comparator: ... }`
with a function of two values for any other order. If the function in `by` or `comparator` throws
an error, the sort stops and throws the same error.

**The examples below** show the values in order and the largest value first. They also show a sort by
a value you compute, and a table sorted with its keys kept.

related: Core\Arr::sortByKey, Core\Arr::reverse
