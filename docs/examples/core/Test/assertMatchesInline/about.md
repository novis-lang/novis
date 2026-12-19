`Core\Test::assertMatchesInline()` checks a value against a text you write in the test. This text is
called a snapshot. The check turns the value into text with `Core\Debug::render`, and then compares
the two texts. They must be equal character by character.

This is useful for a value with many parts, such as an array or an object. You write the whole
expected result once, and you see it in the test.

When the texts are different, the check throws a `Core\Test\Failure`. The message shows the text of
the value and the snapshot. To get the text the first time, write the empty snapshot `""`. The check
fails, and you can copy the text from the message. A `secret` property is shown as `[redacted]`, so
its value is never in a snapshot.

A `secret` value that is not a property of an object does not compile, because a failure would print
it. An array that contains a secret does not compile either.

**The examples below** show a check of simple values, the message of a failed check, and a test of
an object with a `secret` property.
