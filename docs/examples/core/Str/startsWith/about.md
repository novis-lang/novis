Checks whether a string starts with a piece of text.

`Core\Str::startsWith` returns `true` when the first characters of the string are exactly the text
you give it, and `false` otherwise. An empty text is at the start of every string, so the result is
`true`.

The check is case-sensitive, so `"HTTPS://example.com"` does not start with `"https://"`. The
option `{ ignoreCase: true }` ignores upper and lower case. With it, `ß` (the German sharp s) and
`SS` are equal. `{ ignoreCaseByLetter: true }` compares the strings as `Core\Str::lower` returns
them, so `ß` and `SS` are different.

`"e\u{301}"` is one character, "é". A match never ends inside a character, so
`Core\Str::startsWith("e\u{301}tude", "e")` is `false`.

`Core\Str::afterPrefix` checks the same, and also returns the rest of the string.
`Core\Str::endsWith` does the same check at the end of a string.

**The examples below** check a few beginnings, sort commands from plain text in a chat message,
send each request path to the right part of a web application, and find a command word in any case.
