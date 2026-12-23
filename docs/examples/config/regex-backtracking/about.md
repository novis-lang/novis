Decides whether a regular expression may use the backtracking engine. You set it in `nvs.toml` as
the key `backtracking` in the block `[regex]`.

Novis has two engines that run patterns. Most patterns run on the linear engine. Its time grows only
with the length of the text. The backtracking engine tries one possible match after another. On some
input, it can take a very long time.

Three kinds of patterns need the backtracking engine:

- Lookaround checks the text before or after a position, such as `(?<=a)`.
- A backreference matches the same text as an earlier group, such as `\1`.
- A possessive quantifier, such as `a*+`, matches as many characters as possible. It never tries a
  shorter match.

There are three values:

- `allow` runs these patterns on the backtracking engine. This is the default.
- `warn` does the same, and the compiler prints a warning for each such pattern it finds.
- `deny` does not allow these patterns at all.

With `deny`, a pattern written directly in `Core\Regex::compile` does not compile. A pattern built
while the program runs throws a `RuntimeError` at the call that uses it. All other patterns run as
usual with every value.

A program cannot change this setting. `Core\Config::set('regex.backtracking', 'allow')` does not
compile. When the name of the setting is in a variable, `set` changes nothing and returns `false`.

The example runs a simple pattern, then catches the error from a pattern with lookaround.
