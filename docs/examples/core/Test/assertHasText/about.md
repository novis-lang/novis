`Core\Test::assertHasText()` checks that a string has text that a person can see. The string needs at
least one character that is not whitespace. Whitespace means spaces, tabs and line breaks. Every
Unicode space is whitespace, including the non-breaking space of HTML pages.

The value may be `null`. The check fails for `null`, for an empty string and for a string with only
whitespace. It throws a `Core\Test\Failure`, and the message says which of the three it found. The
option `message` adds your own text in front of it.

The string may be `tainted`, which means that it comes from outside your program. The text of a web
page is one example. A `secret` string, such as a password, does not compile, because a failure could
print it.

Use it when the exact text does not matter, for example to test that a page has a heading. Use
`Core\Test::assertContainsText` to check for a certain word.

**The examples below** show checks that pass, the messages of failed checks, and a test of the
headings of several pages.
