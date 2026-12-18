`Core\Test::assertNotNull()` checks that a value is not `null`. The value may have any type. Every
value except `null` passes. The values `0`, `""`, `false` and an empty array pass too.

When the value is `null`, the check throws a `Core\Test\Failure`. The option `message` adds your own
text in front of the message, so you can say which value is missing.

The check does not change the type of your variable. A `?User` variable is still a `?User` after the
check. Use `?->` or an `if` to read its properties.

Use it to test code that returns `null` when it finds nothing, for example a search for a user.

**The examples below** show a check that passes, the message of a failed check, and a test of a
search that finds a user.
