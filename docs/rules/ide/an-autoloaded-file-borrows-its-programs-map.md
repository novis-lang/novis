A file a program autoloads or requires is analysed through that program's `autoload` map. It is its own
entry point like every open document, an autoloaded file may not write an `autoload` of its own
(`rule:programs/autoload`) and a required one usually does not, and so without a map lent to it every
`use` of an autoloaded class would be reported as unresolved in a program that builds clean.

The server surveys the tree `nvs.check.scope` selects before its first analysis: a file whose text holds
`autoload` or `require` is walked as a program, and one whose `require` chain declares anything is a
**lender**. A file belongs to a lender when the lender's `require` chain read it, when its path is under a root
one of the lender's *own* declarations names — wherever that root is, inside the workspace or not — or
when it lies under the directory of the lender's entry and is either in a **test folder** or
**plain**. A file is in a test folder unless it lies directly in a folder that holds an `nvs.toml` or
a `package.toml` (`nvs_hir::lenders::test_folder` finds none there). A plain file's code writes
neither `require` nor `autoload`. The lexer's tokens decide that, so the word in a comment or a
string, or a member of that name, never counts, and a file without either word is plain without
being lexed. The last is the editor's half of `rule:testing/a-directory-of-programs-is-one-test-program`:
a directory `nvs test` runs is one program, so every test file beside the file that requires the
bootstrap is analysed through the bootstrap's map, a test file that requires a helper included. A file
whose `require` chain declares `autoload` is a lender of its own and borrows nothing. When such a file is analysed, the lender's declarations are placed behind the file's own, each still
resolving against the directory of the file that wrote it, so a name lands on the file the real build
lands it on.

- **The file's own declarations win.** A prefix both declare is the file's.
- **A lender never borrows.** A file that declares `autoload` has a map of its own, and the server
  analyses it through exactly that one, as `nvs check` does. A bootstrap file is read by the walk of
  every test program that requires it, and without this it would borrow copies of its own declarations.
- **A borrowed declaration reports nothing**, a duplicate and a malformed glob included. Its position is
  in a file this walk never read, and the lender's own analysis is where it is reported.
- **One lender lends, never a union.** Two programs over one source tree may give one prefix different
  roots, and the union is a map neither of them runs with.
- **A lender that owns the file outranks one that only holds it.** A lender owns a file when its `require`
  chain read it or one of its own declarations names a root holding it. It only holds a file it reaches by the
  directory test. The first owner in entry-path order lends. When nothing owns the file, the nearest holder
  lends: the one whose entry's directory is deepest, and the first in entry-path order of two in one
  directory. A program at a project's root holds every plain file in the tree, and its map need not
  name their namespace at all, while a test directory's bootstrap is the program `nvs test` runs the
  directory's files with.
- **The lender's declaring files are dependencies of the borrowing analysis**, so an edit to one
  re-analyses and republishes every open document that borrowed from it. An edit to a file the lender
  read repeats its walk only when the edited text holds `require`, since only a `require` can change what
  the walk reads; an edit to any other file costs one search of its text for the two keywords. A file
  that stops holding `require` leaves the set of files the walk read stale until the lender's next
  walk, and the stale set lends a map only to a file no longer required.

Under `nvs.check.scope = open` only the open documents are surveyed, so a map is lent once the file that
declares it, or the entry that requires it, is open too.

**A file in a folder the survey skipped is searched for where it is.** The survey walks what
`rule:tooling/nvs-code-answers-about-the-project`'s project walk walks, so a program in a folder
`.gitignore` names is no lender. Opening a file in such a folder, under `workspace` scope, surveys the
highest skipped folder above it, and each folder skipped again inside that one
(`nvs_hir::lenders::around`), and adds the programs found there to the lenders. A folder of installed
modules that `.gitignore` names, each with its own program, is the case: without this, each class file
in it reported every name of its own program undeclared. Somebody who opens the file chose it, so the
search goes there, while the rest of the survey still reads no ignored folder. It costs one listing per
folder between the root and the opened file on each open, and one survey of a skipped folder the first
time a file in it is opened. The server keeps one path per file it surveyed this way until the next
whole survey.

`nvs check <file>` borrows by the same test, and searches only when it must. It checks the file first;
when the walk found no declaration of the file's own program, and the walk or the type phase after it
reported `E0303` or `E0306`, it walks the `.nvs` files under the project root — `--root <dir>`, else
the directory of the first `--config` file, else the working directory, narrowed to the nearest
directory at or above the file and below that root that holds an `nvs.toml` or a `package.toml`, and
skipping what the server skips, except the skipped folder above the file as the server does on open —
in path order,
stops at the first lender that owns the file, else takes the nearest that holds it, and checks the file
again with that lender's declarations behind its own. The type phase counts because it is where a
name written in a type, in `new` or before `::class` is reported: a class file that names a class of
its own namespace without a `use` reports nothing until then. A file that declares a
map, or names nothing undeclared, is checked once and searches nothing; a file no lender reaches keeps
the first check's diagnostics, and so does a file checked from a directory outside its project. When
the search ran and found no lender, the first `E0303` or `E0306` carries a note naming the folder it
searched, absolute, and `--root`, so a check run from the wrong folder says so. `E0303`
and `E0306` are the two diagnostics a borrowed map can change, so no other finding starts a search.
Neither does one for a name of one segment, such as `Countable`, or a name under `Core`: an
`autoload` prefix is at least one segment followed by `\`, so no map declares either, and a note
about a map would send the reader to the wrong fix.
The second check starts from a fresh source map holding the text the first check read, and its
diagnostics are the ones reported, in the same
text and `--json` formats; since a borrowed declaration reports nothing, every diagnostic is about a
file the check read for the checked file. `nvs_hir::lenders` is the one implementation of what a lender
is and whom it lends to, for the server and the command both, so the two cannot disagree.

The command borrows because of how it is used. A coding agent is told to run `nvs check` on the file it
just edited, and that file is most often a class file under an `autoload` root; without a lent map the
command it was told to trust reports `E0303` and `E0306` on a program that builds clean, and the false
error sends the agent to fix code that is correct. For such a file the command costs one read of each
`.nvs` file under the root, one name-resolution walk per file holding `autoload` or `require` up to the
lender, and a second check of the checked file; a program's entry point pays nothing new. The walks of
one search share one source map and one parse per file (`nvs_hir::lenders::Survey`), so a library every
program reaches is read and parsed once per search, not once per program, and a path is resolved only
when its program is walked. That holds the text and the statements of every file the search read until
the search ends; the server's survey shares one the same way. The project bound is why a check run
from the top of a checkout of many projects walks one of them: a project's programs load its class
files, and a program in another project that loads them by a relative root is the case it gives up,
which `--root` still reaches. `--root` and the note cost a check that succeeds nothing.

**A file in a test folder sees the program `nvs test` builds for it.** `nvs test <folder>` compiles
every file of the folder as one program, with every file their `require` chains read
(`rule:testing/a-directory-of-programs-is-one-test-program`), so a test file may use a helper class
another file of the folder declares, one a file the bootstrap requires declares, or one another test
file loads with `require`, and the run passes. When `nvs check` of a file that declares no map still
reports `E0303` or `E0306` for a name outside `Core`, one segment included, it gathers the other files
of the file's test folder, every file the lender's `require` chain read, and every file the `require`
chain of one of those reads (`nvs_hir::lenders::Lent`), and checks again. The test folder is the directory
of the lender's entry when that is below the project root and holds the file, otherwise the first
folder below the project root that holds the file; a file directly in the root has none, since the
root's own program holds it already. The walk loads one of those files only when a name it declares is
wanted and neither the file's own declarations nor the borrowed map declare it, so the map outranks a
sibling, and the loaded file is a root of its own that reports what any file the walk reached reports.
A file whose chain declares `autoload` gathers nothing, as it borrows nothing. The search for a lender
runs first when a name a map could declare is missing, and the siblings
are gathered only when a name is still missing after it, so a class file its lender resolves pays
nothing new. One definition serves the command and the server, the set `nvs test` compiles, so a file
that passes a folder run passes a one-file check. It costs one listing of the test folder, one read
and parse of each file in it and each file the lender read, and one `require`-chain walk of each of
those that writes `require`, through one shared parse, once per failing check, and a third check of
the file at most. The table it keeps is one path per declared name, O(files the folder's program
reads), for the length of one command. It reads only files the folder's program reads.

The server and `nvs code` see the same set by the same test. An analysis of a file that reports
such a name gathers the table, with the open buffers in front of the files, and analyses the file again
through it. The project root is the nearest folder with a manifest at or below the surveyed workspace,
as for the command. Only a file under the surveyed workspace gathers one: under `nvs.check.scope =
"open"`, or with no workspace, the server reads no file beyond the open documents and their graphs, and
a folder listing would break that. The table is kept for that file, so the next keystroke analyses once and gathers
nothing. Every file the table read is a dependency of the analysis, so an edit to one re-analyses and
republishes the file, and a change to a file the table read or to any file under its test folder frees
the table, and the next analysis gathers it again. An edit's preview gathers its own table and keeps
none, since it reads text that is not on disk. A file that reports no such name pays nothing. A file
that does pays one listing of the folder, one parse of each file in it, one chain walk of each that
writes `require` and a second analysis, once per change to a file of the folder. The kept table is one path per declared name and per file it
read, for each open or indexed file that needed one, freed with the survey.

`nvs agent hook` checks the edited file as `nvs check` does, in the payload's working directory, but
its root is the agent's project folder: `CLAUDE_PROJECT_DIR`, which Claude Code gives every hook,
else Cursor's first `workspace_roots` entry, else the working directory. That is the tree the
editor's server surveys, so the hook and the editor agree, and an agent whose shell sits in a
subfolder still has its class files lent their map.

**The lender's walk loads its `require` chain and nothing more.** The map is whole once the chain is
read, because a declaration in an autoloaded file, or in a file one of them requires, joins no map
(`rule:programs/autoload`). Each autoloaded file is under a root of the map, so the root test owns it.
A cold index then loads each file into one resolution: the program's own analysis, whose turn comes
first. The one file this leaves unowned is one only an autoloaded file requires, outside every root.
It borrows by the directory test when it is under the entry's directory and in a test folder or plain, and otherwise
analyses as its own entry point.

Nothing is configured for this. Where two lenders own one file, or hold it from one directory, the first
in entry-path order lends, and nothing says which. The survey costs one read of each file under the root at startup,
which the index makes anyway, and one name-resolution walk for each file that holds a keyword. Each
analysis then costs one `canonicalize` and a prefix test per lender. Nothing is on a request path of the
runtime.

**Memory:** one resolved map and a few short path lists per lender, held for the session. It grows with
the number of programs in the workspace, not with edits. `nvs check` holds the first lender's resolved
map for the length of one command.

**Declined:**
- **A setting naming the entry point.** It is exact, but a false error is the default until somebody
  finds the setting, and a workspace holding several applications needs a list of them.
- **Analysing the program's entry point and publishing for the open file out of that walk.** The cursor
  tables, the trivia and the syntax index would be the entry document's, and a class the entry point never
  names would not be reached at all.
- **Holding `E0306` back for a file with no map.** Hover, completion and go-to-definition would still lack
  the type, and a real misspelt import would be hidden with it.
- **Reporting the file's own `autoload` as an error when it borrows**, as the build does for an
  autoloaded file. A bootstrap file reached by `require` may sit under a root too, and the build gives it
  no error.
- **A lender's walk that loads every file the program reaches.** It owns a file that only an
  autoloaded file requires. But it resolves the whole program a second time per lender, beside the
  program's own analysis, and that doubled a cold index's loads.
- **The survey's resolution kept for the lender's own analysis.** It needs the survey to run the
  analysis's configuration: its roster, its lints and its extension classes. It holds one resolved
  program per lender until that analysis, for no load the chain walk does not also save.
- **Repeating a lender's walk on every edit to a file it read.** That set is every file of the
  `require` chain, so a body edit to any of them would repeat the walk.
- **The required file's own `require` as the link.** A test file requires nothing. The entry requires
  it, so the edge points away from the open document a walk starts at.
- **A test layout the editor already handles, recommended in place of the usual one.** An entry that
  requires each test file and then the bootstrap is the layout the testing reference describes, and a
  test file that uses a class is the ordinary case.
- **Deciding the search after the name-resolution walk alone.** It saves one type phase for a file
  that borrows, and a same-namespace class named only in a type, in `new` or before `::class` kept a
  false `E0303`, the error this search exists to remove.
- **The first holder in entry-path order.** A program at the root sorts before `tests/bootstrap.nvs`,
  and its map lacks every root the bootstrap adds, so a test file that builds clean reported `E0306`.
- **Surveying by parsing every file.** The keyword search excludes almost every file for the cost of a
  read the index makes anyway.
- **`nvs check` surveying before its first walk.** It costs a tree read on every check of every file,
  the programs that need nothing included.
- **`nvs check` or the hook searching upwards from the checked file for a lender.** In a workspace of
  modules with no marker per module, the lender sits in a sibling folder (`public/`) or in another
  module, so the walk reads everything above the file on every real typo, with nothing to stop it. A
  shared framework tree is also reached by a program outside its own directories, and the server, which
  surveys the workspace, would then disagree with the command. The note and `--root` say where to look.
- **Every plain file of the project lent to a plain file.** A name only one test folder declares would
  resolve in a file of another folder, which `nvs test` on that folder rejects.
- **Only the file's own directory lent.** A test in `tests/unit/` that uses a helper in `tests/` passes
  `nvs test tests` and would still fail the check.
- **A setting naming the test folders.** A false error stays the default until somebody finds it.
- **Holding `E0303` back for a plain file.** Hover, completion and go-to-definition would still lack the
  type, and a real misspelt name would be hidden with it.
- **The server gathering the table on every analysis of a plain file.** Every class file under an
  `autoload` root is plain, so a cold index would parse each folder once per file in it.
- **Kept tables shared by every file of one folder.** It saves one gather per file, but the file's own
  path is left out of its table, so a shared one would need that rule carried by every reader of it.
- **Plain decided by a text search for the two words.** A test file whose comment says `require` was a
  program of its own, and every class its bootstrap maps was reported as unresolved.
- **A file that writes `require` in a test folder as a program of its own.** `nvs test` compiles it
  with every other file of the folder, so it and the files it requires belong to the folder's program,
  and a one-file check reported errors the folder run never had.
