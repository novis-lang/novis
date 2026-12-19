`Core\Test::assertEquals()` checks that a value is equal to the value you expect. The first argument
is the result of your code, and the second is the expected value. Both must have the same type.

Numbers, strings, `null` and arrays are equal when they are the same value. Two objects must have the
same class. Otherwise the check throws a `LogicError`. They are equal when their `compareTo` method
returns `0`, so the class must implement `Comparable`. A class without `compareTo` throws a
`RuntimeError`. Use `Core\Test::assertEqualsDeep` to compare the properties instead.

When the values are different, the check throws a `Core\Test\Failure`. The message shows both
values. The option `message` adds your own text in front of it.

A `secret` value, such as a password, does not compile, because a failure would print it. Write
`Core\Test::assertTrue($a == $b)` to compare two secrets.

**The examples below** show a check of a function's result, the message of a failed check, and a
test of a money object.
