Checks whether a string starts with a piece of text.

`Core\Str::startsWith` returns `true` when the first characters of the string are exactly the text
you give it, and `false` otherwise. A text longer than the string is never at its start, so the
result is `false`.

The check is case-sensitive, so `"HTTPS://example.com"` does not start with `"https://"`. To ignore
upper and lower case, use the option `{ ignoreCase: true }`. With it, `ß` (the German sharp s)
and `SS` are also equal. The option `{ ignoreCaseByLetter: true }` compares each letter in lower
case, one letter at a time. With it, `ß` and `SS` are different. An empty text is at the start of
every string, so the result is `true`.

Novis counts characters the way a person reads them. In a string, `\u{301}` is a combining accent.
It is a separate code, and it adds an accent to the letter before it. So `"e\u{301}"` is two codes,
but a person reads it as one character, "é". The text you check for must end where a character
ends. So `Core\Str::startsWith("e\u{301}tude", "e")` is `false`.

`Core\Str::afterPrefix` does the check and returns the rest of the string in one call. It returns
`null` when the string does not start with the text. `Core\Str::endsWith` does the same check at the
end of a string.

**The examples below** check a few beginnings, sort commands from plain text in a chat message,
send each request path to the right part of a web application, and find a command word in any case.
