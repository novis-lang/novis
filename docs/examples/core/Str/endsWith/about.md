Checks whether a string ends with a piece of text.

`Core\Str::endsWith` returns `true` when the last characters of the string are exactly the text you
give it, and `false` otherwise. A text longer than the string is never at its end, so the result is
`false`.

The check is case-sensitive, so `"photo.JPG"` does not end with `".jpg"`. To ignore upper and lower
case, use the option `{ ignoreCase: true }`. With it, `ß` (the German sharp s) and `SS` are also
equal. The option `{ ignoreCaseByLetter: true }` compares each letter in lower case, one letter at a
time. With it, `ß` and `SS` are different. An empty text is at the end of every string, so the
result is `true`.

Novis counts characters the way a person reads them. The line ending `"\r\n"` is two bytes, but it
is one character. The text you check for must start where a character starts. So
`Core\Str::endsWith("line\r\n", "\n")` is `false`. Check for `"\r\n"`, or remove the line ending
with `Core\Str::trimEnd` first.

`Core\Str::beforeSuffix` does the check and returns the text before the suffix in one call. It
returns `null` when the string does not end with the text. `Core\Str::startsWith` does the same check
at the start of a string.

**The examples below** check a few endings, add a missing `/` to the end of a web address,
accept only uploads that are images, and check a file extension in any case.
