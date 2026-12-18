`Core\Test::assertFalse()` checks that a value is `false`. The value must be a `bool`. A call with a
number, a string or `null` does not compile. Write a comparison instead, for example `$count > 0`.

When the value is `false`, the check passes and nothing happens. When the value is `true`, the check
throws a `Core\Test\Failure`. The message only says that the value is `true`. The option `message`
adds your own text at the start, so you can say what you expected.

Use it to test that something is not allowed, for example that a locked account cannot sign in.

**The examples below** show checks that pass, the message of a failed check, and a test of a
sign-in rule.
