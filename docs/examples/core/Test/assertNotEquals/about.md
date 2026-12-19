`Core\Test::assertNotEquals()` checks that two values are not equal. The first argument is the value to
check, and the second is the value it must not be equal to. Both must have the same type.

Numbers, strings, `null` and arrays are equal when they are the same value. Two objects must have the
same class. Otherwise the check throws a `LogicError`. They are equal when their `compareTo` method
returns `0`, so the class must implement `Comparable`. A class without `compareTo` throws a
`RuntimeError`.

To check that two variables do not contain the same object, use `Core\Test::assertNotSame`.

When the two values are equal, the check throws a `Core\Test\Failure`. The message shows the value
once. For an object, it shows the name of the class. The option `message` adds your own text in front
of it.

A `secret` value, such as a password, does not compile, because a failure would print it. Write
`Core\Test::assertTrue($a != $b)` to check that two secrets are different.

**The examples below** show checks that pass, the message of a failed check, and a test of a price
with a discount.
