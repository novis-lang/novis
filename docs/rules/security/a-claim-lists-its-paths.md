Every claim that `SECURITY.md` § *What counts as a vulnerability* makes has a list of the paths that
could break it, and a new path owes a row. `data/security-claims.json` is that list. A row has the
claim, the path, where it is, its state and its guards. `bun nv security-claims --check` fails when a
claim has no row, when a path has none, when a row names nothing, and when a guard does not exist. With
`--complete` it also fails on a path nobody has examined.

**A path is a row of a table the code reads, where there is one.** The check compares the two, so nobody
has to remember the register:

| Claim | Tables |
|---|---|
| Qualifier bypass | `parameters`: each `Core` parameter with a mark other than contagious |
| Request or isolate boundary escape | `shared-state`: the `core` and `process` rows of `data/shared-state.json` that something of a request can reach |
| Extension sandbox or capability escape | `capabilities`, `constructs`, `needs-none`, `extension-imports` |
| Memory unsafety | `unsafe`: each file whose shipped code has the word |
| Process-wide impact from one request | `limits`: each built-in default that bounds something |
| Unsafe protocol or platform defaults | `defaults`: every other built-in default |
| Supply chain | `workflows` and `vendor` |

A path in no table names its file or folder in `at`, and somebody writes that row by hand. The check
cannot find a missing one, so a change that opens a new way to a claim adds its row.

**A value that is only numbers, flags and empty locks owes no row of the claim.** It can contain no text,
no value and no key of a request. The check reads that from the type (`onlyNumbers`,
`tools/nv/cmd/shared-state.ts`), so a counter that becomes a list owes a row in the same change. The type
does not see a number that is itself somebody's data, such as a user's id. Its `has` in
`data/shared-state.json` says what each one counts, and a reviewer reads that. A bare `fn` counts as a flag,
because it captures nothing. A struct counts as numbers when each of its fields does. The check reads the
fields in the site's own file, because a name alone does not say which struct it is.

**A value that is set once from nothing a caller gave owes none either.** No request can put anything in it,
and nothing changes it later. The check reads both from the source (`settersOf`). The type has only names of
`FROZEN`, and each initializer uses nothing its function was given. Where one does, the value keeps its row,
and `set_by` in `data/shared-state.json` names every function that calls the setter. A new caller fails
`bun nv shared-state --check` until somebody has read it, so that check is the row's guard.

**A private value that gets nothing of a request names its users.** `used_by` in `data/shared-state.json`
has every function that names the value. A new one fails `bun nv shared-state --check` until somebody has
read it, so that check is the row's guard. A value that something of a request reaches has a test instead.

**The registry's four tables are held by a Rust test**, `crates/nvs-stdlib/tests/security_claims.rs`.
Functions and macros build many of the registry's members, so only code that links it knows them all. The
test prints each missing row as JSON. `bun nv security-claims --write` adds and drops the rows of the
other tables, and puts every row in order.

**A state is `unexamined` or `guarded`.** `guarded` means that somebody read the path, and that each
guard it names goes red when the path breaks the claim. The check proves only that the guard exists. A
guard is `test:<file>::<name>`, `case:<file>`, `fuzz:<target>` or `check:<nv command>`. A path with a
known hole stays `unexamined` until its fix has a test.

- **Memory:** nothing at run time. No shipped code reads the register.

**Declined:**
- **A date or a commit on each row.** `git log` has both, and a date in a file goes stale.
- **A row for each `unsafe` block.** A block moves with every edit of its file, and a file's callers are
  read together.
- **A parser for the registry's text.** It would miss the members that a macro builds, and pass.
- **A review report per release.** It says what was found, and not which paths were read.
