`Core\Test::assertGreaterThanOrEqual()` checks that a value is at least as large as a limit. The first
argument is the value to check, and the second is the limit. The check gives the same result as
`$actual >= $limit`, so two equal values pass.

Both arguments must have the same type. You can compare numbers, `bool` values and objects of a class
that implements `Comparable`. A call with two strings does not compile. The check always fails for
`NaN`, the `float` value that means "not a number".

When the value is too small, the check throws a `Core\Test\Failure`. The message shows both values.
For an object, it shows only the name of the class. The option `message` adds your own text in front
of it.

A `secret` value does not compile, because a failure would print it.

**The examples below** show a check of a minimum, the message of a failed check, and a test of a
version number.
