`Core\Path::matches(string $pattern, string $path): bool` compares a path with one pattern syntax,
the same on every platform, and never touches the disk. `Core\IO::walk`'s `skip` uses the same
syntax, through the same parser (`nvs_stdlib::path::pattern`).

**A pattern and a path are split into parts the way `Core\Path::split` splits a path.** `/` and `\`
are both separators on every platform, and a repeated or trailing separator is nothing. A root, a
drive or a network share at the start of the path never takes part in a match.

**Where a pattern is compared is the `.gitignore` rule.** A pattern with no separator is compared
with the last part of the path, its name, at any depth: `*.jpg` matches `a/b/c.jpg`. A pattern with
a separator is compared from the first part: `src/*.nvs` matches `src/a.nvs` and not
`lib/src/a.nvs`. A leading separator only anchors a one-part pattern: `/build` matches `build` and
not `a/build`. `**` alone is anchored too, and matches every path.

**The wildcards.**

- `*` matches any run of graphemes inside one part, the empty run included. `?` matches one
  grapheme, as `Core\Str` counts one. Neither treats a leading `.` specially.
- `**` as a whole part matches zero or more parts, so `src/**` matches `src` itself. `**` beside
  other text in a part throws.
- `[abc]`, `[a-z]` and `[!abc]` match one grapheme in or not in the set. A range's two ends are one
  code point each and compare code points, and a grapheme of more than one code point is never in a
  range. A `-` first or last is itself. `[]` and a range whose end comes before its start throw.
- `{a,b,c}` matches one of its alternatives, each of which may hold `*`, `?` and brackets. Braces do
  not nest and do not contain a separator, and an alternative may be empty.
- There is no escape character, because both separators are taken. A special character is written
  in brackets: `[*]`, `[?]`, `[[]`, `[{]`.

**The comparison is exact**: case-sensitive and with no Unicode normalization, on every platform.
`*.{jpg,JPG}` covers a camera's names.

**A pattern that does not parse throws `RuntimeError`**, the class `Core\Regex` throws for a
pattern that does not compile, and the message names the character the problem starts at.

**The match never backtracks.** Each part that is not `**` compiles to a program over graphemes, and
the match simulates every live position at once, on two levels: the pattern's parts against the
path's parts, and one part's program against one name's graphemes. Each pair of parts is run at most
once, and one run visits each instruction at most twice per grapheme. So the steps are bounded by
the pattern's length times the path's length, whatever the pattern is, and the test
`a_hostile_pattern_takes_steps_bounded_by_pattern_times_path` counts them.

**That product may still be seconds of work, so the match reads the request's deadline** once per
4,096 units of it, and `walk` once more per pattern it compares. A match that `cpu_time` or
`wall_time` stops ends the request, and its answer is never used
(`rule:http-server/time-is-bounded-inside-a-helper`).

**Both parameters are neutral** (`rule:core-api/qualifier-behaviour-is-declared`): the answer is a
`bool`, which carries no byte of either argument, so a tainted pattern is allowed.

- **What it spends:** the parsed pattern for one call, or for one walk under `skip`, and two vectors
  of one entry per instruction for one match. There is no compile cache: a pattern is parsed on each
  call to `matches`, and `skip` parses each of its patterns once per walk.

**Declined:**

- **Case-insensitive matching, now.** A `{ ignoreCase: true }` option can be added later without
  breaking anything, if programs need it.
- **Unicode normalization.** The comparison is exact, like the case.
- **A folder-only pattern with a trailing separator.** `matches` does not touch the disk, so it
  cannot know what is a folder.
- **An escape character.** Both separators are taken. Brackets cover every special character.
- **A pattern that follows the platform, as PHP's `fnmatch` does.** Its answer could not be pinned
  by one conformance case on every runner.
- **A backtracking matcher.** A pattern such as `*a*a*a*b` makes one take time exponential in the
  pattern.
- **A compile cache.** A pattern is short, its parse is linear, and a cache would be state that
  outlives the call.
