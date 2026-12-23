Compiles a regular expression and returns a `Core\Regex\Pattern` that you can use many times.

Every `Core\Regex` method takes a pattern as a string or as a `Pattern`. Use `compile` when you need
an option. There are four, and all are `false` by default:

- `caseInsensitive` makes letters match in upper and lower case.
- `multiline` makes `^` and `$` match at the start and end of every line.
- `dotAll` makes `.` match a newline too.
- `ungreedy` makes `*` and `+` match as little as possible.

Write only the pattern, without `/` around it: `^\d+$` and not `/^\d+$/i`.

**Good to know:** `compile` checks the pattern at once. An invalid pattern throws a `RuntimeError` at
that line, not later when you use it. A pattern with text from a request or another outside source is
a compile error. Pass such text through `Core\Regex::quote` first, and the pattern compiles.

Three kinds of patterns need the backtracking engine, which can be slow on some input:

- Lookaround checks the text before or after a position, such as `(?<=a)`.
- A backreference matches the same text as an earlier group, such as `\1`.
- A possessive quantifier, such as `a*+`, matches as many characters as possible. It never tries a
  shorter match.

`[regex] backtracking = "deny"` in `nvs.toml` does not allow these patterns. A pattern written
directly in the call then does not compile. A pattern built while the program runs throws a
`RuntimeError` at `compile`.
