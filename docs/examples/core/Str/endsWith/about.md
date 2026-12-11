Checks whether a string ends with a piece of text.

`Core\Str::endsWith` returns `true` when the last characters of the string are exactly the text you
give it, and `false` otherwise. An empty text is at the end of every string, so the result is
`true`.

The check is case-sensitive, so `"photo.JPG"` does not end with `".jpg"`. The option
`{ ignoreCase: true }` ignores upper and lower case. With it, `ß` (the German sharp s) and `SS` are
equal. `{ ignoreCaseByLetter: true }` compares the strings as `Core\Str::lower` returns them, so
`ß` and `SS` are different.

The line ending `"\r\n"` is one character. A match never starts inside a character, so `Core\Str::endsWith("line\r\n", "\n")` is `false`. Check for `"\r\n"`, or remove
the line ending with `Core\Str::trimEnd` first.

`Core\Str::beforeSuffix` checks the same, and also returns the text before the suffix.
`Core\Str::startsWith` does the same check at the start of a string.

**The examples below** check a few endings, add a missing `/` to the end of a web address,
accept only uploads that are images, and check a file extension in any case.
