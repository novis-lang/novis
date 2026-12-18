`Core\Test::assertNoText()` checks that a string has no text that a person can see. The check passes
for `null`, for an empty string and for a string with only whitespace. Whitespace means spaces, tabs
and line breaks. Every Unicode space is whitespace, including the non-breaking space of HTML pages.

When the string has any other character, the check throws a `Core\Test\Failure`. The message shows the
string. A string longer than 64 characters is cut and ends with `…`. The option `message` adds your
own text in front of it.

The string may be `tainted`, which means that it comes from outside your program. The text of a web
page is one example. A `secret` string, such as a password, does not compile, because a failure would
print it.

Use it to test that something is empty on a page, for example the place for error messages. Use
`Core\Test::assertNull` when the value must be `null`.

**The examples below** show checks that pass, the message of a failed check, and a test of a form
without errors.
