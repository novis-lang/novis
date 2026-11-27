Checks whether a path matches a pattern such as `*.jpg`. It never looks at the disk.

A part of a path is a folder or file name between two `/`. A pattern with no `/` is compared
with the last part of the path, in any folder. So `*.jpg` matches `photos/2026/lake.jpg`. A pattern
with a `/` is compared with the whole path, from its start. A `/` at the start of the pattern does
the same. So `/build` matches the path `build` and not `src/build`. `/` and `\` are both separators
on every platform.

- `*` matches any text inside one part, and `?` matches one character.
- `**` alone between two `/` matches any number of folders, or none.
- `[a-z]` matches one character in the set, and `[!a-z]` one character outside it.
- `{jpg,png}` matches one of the words in the braces.

To match a special character such as `*`, write it in brackets: `[*]`. The comparison is
case-sensitive on every platform. A pattern that is not valid throws a `RuntimeError` that names the
position of the problem.

**The examples below** match a file name, match a folder with `**`, and match sets with brackets
and braces.
