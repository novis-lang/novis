`Core\Test::assertCalled()` checks that your code called a method on a test double. A test double is
an object that replaces a real one in a test. You create it with `Core\Test::double` or
`Core\Test::partial`. It records every call, and this check reads the calls after your code has run.

You write the method as `Mailer::send`. The compiler checks this name, so a renamed method breaks the
test at compile time. The option `times` gives the exact number of calls. Without it, one call or
more passes. The option `with` gives the arguments that one of the calls must have.

When the check fails, it throws a `Core\Test\Failure`. The message lists every call the double got.
An object that is not a double throws a `LogicError`.

A parameter can have a `secret` type, such as `secret string` for a password. The message shows
`«redacted»` for the argument of such a parameter. A `secret` value in the option `with` does not
compile, because a failure would print it.

**The examples below** show a check that an email was sent and a check of the number of calls. The
last one tests that a checkout charges the customer once.
