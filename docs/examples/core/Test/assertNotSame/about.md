`Core\Test::assertNotSame()` checks that two values are not the same. The first argument is the value
to check, and the second is the value it must not be. Both must have the same type.

Two numbers, strings or arrays are the same when their values are the same. An object is the same only
as itself. Two objects with equal properties are not the same, so they pass. Use
`Core\Test::assertNotEquals` to compare them with their `compareTo` method.

When the two values are the same, the check throws a `Core\Test\Failure`. The message shows the value
once, because both are the same. The option `message` adds your own text in front of it.

A `secret` value, such as a password, does not compile, because a failure would print it. Write
`Core\Test::assertTrue($a != $b)` to check that two secrets are different.

Use it to test that a method returns a new object, or that two random values are different.

**The examples below** show checks that pass, the message of a failed check, and a test that a method
returns a new object.
