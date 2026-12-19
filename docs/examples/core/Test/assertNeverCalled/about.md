`Core\Test::assertNeverCalled()` checks that your code did not call a method on a test double. A test
double is an object that replaces a real one in a test, and it records every call. This check is the
opposite of `Core\Test::assertCalled`.

You write the method as `Mailer::send`, and the compiler checks the name. One call to the method is
enough to fail. The check then throws a `Core\Test\Failure`. The message gives the number of calls
and the arguments of the first one. An object that is not a double throws a `LogicError`.

A parameter can have a `secret` type, such as `secret string` for a password. The message shows
`«redacted»` for the argument of such a parameter.

Use it for code that must not do something. For example, a test run of a cleanup must not delete
files, and a failed payment must not send a confirmation.

**The examples below** show a dry run, the message of a failed check, and an order that must not
send an email.
