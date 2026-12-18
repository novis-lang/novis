`Core\Test::assertNotSame()` checks that two values are not the same. You pass the result first and the
other value second. Both must have the same type.

Two numbers, strings or arrays are the same when their values are the same. Two objects are the same
only when they are one object. Two objects with equal properties are not the same, so they pass. Use
`Core\Test::assertNotEquals` to compare them with their `compareTo` method.

When the two values are the same, the check throws a `Core\Test\Failure`. The message shows the value
once, because both are the same. The option `message` adds your own text in front of it.

Use it to test that a method returns a new object, or that two random values are different.

**The examples below** show checks that pass, the message of a failed check, and a test that a method
returns a new object.
