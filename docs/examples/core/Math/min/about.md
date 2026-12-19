`Core\Math::min` returns the smaller of two values. To find the smallest value
in an array, use `Core\Arr::min`.

It compares numbers, strings, `bool` values and `null`. The two values must be of the same type.
Strings are compared by their characters, so `"apple"` is smaller than `"pear"`. When the two
values are equal, the result is the first one. `NaN` (a value that means "not a number") is
smaller than every other `float`. If one value is `NaN`, the result is `NaN`.

Two objects are compared with `compareTo`, so their class must implement `Comparable`. Two objects of
different classes throw a `LogicError`.

When the two values cannot be compared, `Core\Math::min` throws a `RuntimeError`. An example is two
arrays. Another is a number and a string, when both variables have the type `mixed`.

**The examples below** show numbers and strings, then `NaN` and values that cannot be compared. The
last one shows a discount that must never be larger than the price.
