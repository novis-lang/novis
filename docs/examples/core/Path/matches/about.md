Checks whether a path matches a pattern with wildcards, such as `*.jpg`. It returns `true` or
`false`, and it never looks at the disk.

A pattern with no `/` is compared with the file name, at any depth. So `*.jpg` matches
`photos/2026/lake.jpg`. A pattern with a `/` is compared from the start of the path. `/` and `\`
are both separators on every platform.

- `*` matches any text inside one folder or file name, and `?` matches one character.
- `**` as a whole part matches zero or more folders.
- `[a-z]` matches one character in the set, and `[!a-z]` one character outside it.
- `{jpg,png}` matches one of the words in the braces.

To match a special character such as `*`, write it in brackets: `[*]`. The comparison is
case-sensitive on every platform. A pattern that is not valid throws a `RuntimeError` that names the
position of the problem. `Core\IO::walk` uses the same patterns in its `skip` option.

**The examples below** match a file name, match a folder with `**`, and match sets with brackets
and braces.
