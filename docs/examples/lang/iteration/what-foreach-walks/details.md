The key of an `array<int>` is a `string`, also when the array was written as a list. `var $k` is a
`string`, and `int $k` is the error `E0723`. Convert the key in the loop body if you need a number.
The key is a `tainted string` when the keys can come from outside the program. Your code must check
such text before it uses it. An `array<Suit, int>` has the cases of the enum `Suit` as its keys and
`int` values, so its key is a case of `Suit`.

A written value type is checked against the element type. `string $v` over an `array<int>` is the
error `E0401`. This is the same over an `Iterable<int>` and an `Iterator<int>`.

A loop over any other value is the error `E0443`. Examples are an `int`, a `string`, a `?array<int>`
and an object whose class implements none of these interfaces: `Iterable`, `Iterator`,
`KeyedIterable` and `KeyedIterator`. Check a nullable array for `null` before the loop.

An `Iterator` does not start again. A second loop over the same iterator starts where the first one
stopped. After a complete loop, the second loop gets no values. After a `break`, the second loop gets
the values that are left.
