`Core\Test::assertNotContainsText()` checks that a string does not contain another string. The first
argument is the string to search in, and the second is the text that must not be there. Upper and
lower case are different. The check finds the same matches as `Core\Str::contains` without options.

When the text is there, the check throws a `Core\Test\Failure`. The message shows both strings and the
position of the first match. The first character has position 0. A string longer than 64 characters is
cut and ends with `…`. The option `message` adds your own text in front of it.

An empty text to look for always makes the check fail, because every string contains the empty string.

The string may be `tainted`, which means that it comes from outside your program. The text of a web
page is one example. A `secret` string, such as a password, does not compile, because a failure would
print it.

Use it to test that a page or a message does not show something, for example a file path.

**The examples below** show checks that pass, the messages of failed checks, and a test of an error
page.
