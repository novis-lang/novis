`Core\Test::assertContainsText()` checks that a string contains another string. The first argument is
the string to search in, and the second is the text you look for. Upper and lower case are different.
The check finds the same matches as `Core\Str::contains` without options.

When the text is not there, the check throws a `Core\Test\Failure`. The message shows both strings. A
string longer than 64 characters is cut and ends with `…`. The option `message` adds your own text in
front of it.

An empty text to look for always makes the check fail. Every string contains the empty string, so
such a check would test nothing.

The string may be `tainted`, which means that it comes from outside your program. The text of a web
page is one example. A `secret` string, such as a password, does not compile, because a failure would
print it.

To check that an array contains a value, use `Core\Test::assertContains`.

**The examples below** show a check of a message, the messages of failed checks, and a test of a
welcome email.
