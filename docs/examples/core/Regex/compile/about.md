Compiles a regular expression and returns a `Core\Regex\Pattern` that you can use many times.

Every `Core\Regex` method takes a pattern as a string or as a `Pattern`. You set
options with `compile`. There are four, and all are `false` by default:

- `caseInsensitive` makes letters match in upper and lower case.
- `multiline` makes `^` and `$` match at the start and end of every line.
- `dotAll` makes `.` match a newline too.
- `ungreedy` makes `*` and `+` match as little as possible.

Write only the pattern, without `/` around it: `^\d+$` and not `/^\d+$/i`.

**Good to know:** an invalid pattern throws a `RuntimeError` at the call of `compile`. A program that
puts text from a request into a pattern does not compile. Pass such text through `Core\Regex::quote`
first. It escapes the special characters.

Lookaround such as `(?<=a)`, a backreference such as `\1` and a possessive quantifier such as `a*+`
can be slow on some input. The setting `[regex] backtracking` in `nvs.toml` can forbid these
patterns. Its page explains each kind of pattern and the error you get.
