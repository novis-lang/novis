Decides whether a regular expression may use the backtracking engine. You set it in `nvs.toml` as
the key `backtracking` in the block `[regex]`.

Most patterns run on the linear engine, whose running time grows only with the length of the text.
The backtracking engine tries one possible match after another. On some input, it can take a very
long time.

Three kinds of patterns need the backtracking engine:

- Lookaround checks the text before or after a position, such as `(?<=a)`.
- A backreference matches the same text as an earlier group, such as `\1`.
- A possessive quantifier, such as `a*+`, matches as many characters as possible. It never tries a
  shorter match.

There are three values:

- `allow` runs these patterns on the backtracking engine. This is the default.
- `warn` does the same, and the compiler prints a warning for each one it finds.
- `deny` does not allow these patterns at all.

With `deny`, a program that has such a pattern directly in `Core\Regex::compile` does not compile. If
the program builds the pattern while it runs, the call that uses it throws a `RuntimeError`.

A program cannot change this setting.

The example catches this `RuntimeError`.
