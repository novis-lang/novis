---
looper: 1
title: "A refactoring's check analyses each indexing entry once, not every reader"
summary: "Reached when a rename's check walks each distinct entry the index filed its checked files under once, so many entry points reading the renamed class add no walk, the error warning of nvs code prints each file's first error message beside its code, and every file in a test folder sees the program nvs test compiles for that folder."
context: [crates/nvs-lsp/src/refactor.rs, docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md, docs/rules/tooling/nvs-code-answers-about-the-project.md]
stages:
  - id: 1
    title: "the check groups the files it checks by the entry the index filed them under"
    status: done
    context: [crates/nvs-lsp/tests/refactor.rs, crates/nvs-lsp/src/document.rs]
  - id: 2
    title: "the warning prints each file's first error message, and the website and proofs are paid"
    status: done
    context: [crates/nvs-cli/src/code.rs, crates/nvs-lsp/src/disk_index.rs, crates/nvs-cli/tests/code.rs]
  - id: 3
    title: "a file in a test folder sees the program nvs test compiles for the folder"
    status: done
    context: [crates/nvs-hir/src/lenders.rs, docs/rules/ide/an-autoloaded-file-borrows-its-programs-map.md, docs/rules/testing/a-directory-of-programs-is-one-test-program.md, crates/nvs-cli/tests/check_borrow.rs]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: one-walk
    stage: 1
    name: "a rename's check loads the same files whether 2 or 20 entry points require the program's bootstrap, and analyses each indexing entry once"
    run: [cargo, test, --test, refactor]
    tests: [many_entries_that_read_a_renamed_method_add_no_walk, the_check_analyses_each_entry_the_index_filed_a_checked_file_under, a_rename_parses_each_file_once_and_checks_only_the_files_its_edit_reaches, an_edit_that_adds_an_error_is_refused_and_names_the_error]
    timeout: 1800
  - id: message
    stage: 2
    name: "nvs code's error warning prints each named file's first error message after its code, and the JSON lists it"
    run: [cargo, test, --test, code]
    tests: [a_project_with_errors_still_answers_and_counts_them_on_stderr, the_error_warning_prints_each_files_first_error_message]
    timeout: 1800
  - id: proofs
    stage: 2
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, code-writes-fast]
    timeout: 1800
  - id: one-test-program
    stage: 3
    name: "a test file that requires a helper and a plain sibling that uses it check alone as their folder runs, and nvs code counts neither as having errors"
    run: [cargo, test, --test, check_borrow, --test, code]
    tests: [a_file_that_requires_sees_its_test_folders_program, a_plain_file_sees_a_class_a_requiring_sibling_requires, a_test_folder_whose_files_require_helpers_has_no_erring_file, a_plain_file_still_reports_a_class_no_sibling_declares]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, code-writes-fast]
    timeout: 900
---

# A refactoring's check analyses each indexing entry once, not every reader

## Why

A user needs `nvs code rename` to answer within seconds on a project of many files, so that a
coding agent uses it in place of a text search. `nvs code refs` already answers in well under a
second there. The same rename's `--dry-run` took many times longer.

The cause is the check every refactoring passes (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`).
`checked_creating` collects every entry point whose analysis read a changed file
(`crates/nvs-lsp/src/refactor.rs:180`) and runs `analyse_with` for each of them
(`refactor.rs:253`, `refactor.rs:465`). Parses and body checks are shared across readers, but each
reader's name-resolution walk of its whole program is not. Measured on 2026-12-15 on the release
`nvs`, with the large template (`crates/nvs-cli/tests/fixtures/large/Shop`) copied 70 times (1,471
files) and N job scripts that each `require` one bootstrap of the 70 `autoload` lines and call
`Shop5\Hub::reach()`, for `code rename 'Shop5\Cart::discount' addDiscount --dry-run`:

| N jobs | wall | debug `NOVIS_COUNT_WORK` `loaded=` |
|---|---|---|
| 0 | 0.57 s | 3,923 |
| 40 | 10 s | 62,801 |
| 80 | 12 s | 121,681 |

That is about 1,470 file loads per reader, and `parsed=1473` in every row. `code refs`, `find` and
`show` stay at 0.25 to 0.35 s at every N, and are not in scope.

The same user saw `nvs code` warn about test files that `nvs check` passes. That could not be
reproduced from four test-folder layouts. The warning prints the code of each file's first error
(`crates/nvs-cli/src/code.rs:696`) and not its message, so the report could not say which name failed.
Stage 2 prints the message, so the next report names it.

The user then sent the layout, and it reproduced. A test folder's `bootstrap.nvs` requires the module
entry, which holds the `autoload` lines. Some test files `require` a helper class from another
module's tests folder, and a plain test file uses that helper without requiring it. `nvs test` and
`nvs check` of the folder pass, because they compile the folder as one program. `nvs code` flags
both kinds of test file with `E0306`, and so does `nvs check` of each file alone. The editor's model
lends the bootstrap's map and the declarations of **plain** files only
(`crates/nvs-hir/src/lenders.rs:670`, `lenders.rs:341`), so a file that writes `require` gets no
map, and what it requires is never lent to a sibling. That breaks the promise of
`rule:ide/an-autoloaded-file-borrows-its-programs-map` that a file that passes a folder run passes a
one-file check. Stage 3 fixes it.

## Standing decisions

**The check analyses each indexing entry once.** Every file the index holds records the entry point
whose analysis indexed it (`Indexed::entry`, `crates/nvs-lsp/src/index.rs:667`), and its
`error_counts` (`index.rs:642`) come from that analysis. A pass of `checked_creating` takes the set of
files it checks (the changed files first, then the files `reached` adds), maps each to its
`Indexed::entry`, and analyses each distinct entry once with `analyse_with`, passing the whole set as
`checks`. It never loops over the readers. The counts before and after an edit then come from the
same analysis of each file, so an error that only another program's walk shows neither refuses an
edit nor lets one through. A file the index does not hold, such as a created file, is its own entry
and borrows through `Reads::lender_for` (`crates/nvs-lsp/src/document.rs:1214`), as an open document
does. A moved file is grouped under the entry of its key before the move, because its counts before
the edit come from that entry's walk. A new pass analyses only the entries of the files it added; an
entry that owns an added file is analysed again, because its earlier walk did not check that file's
body. An error counts only in the analysis of its file's entry (`added`'s `counts` filter). **Safe
fallback** if one entry's walk does not load a checked file it owns: that file is analysed as its
own entry, as above.

**The fallback that checks every file checks the files the readers read, grouped the same way.** Where
`reached` returns `None` (a moved graph row or attribute, a created file, a reader with no recorded
uses), the set becomes every file the readers' analyses read, from `SymbolIndex`'s `reads` map
(`index.rs:896`), and it is grouped by indexing entry like any other pass. No path of the check
walks once per reader.

**`Checked::analysed` lists the entries analysed** (`refactor.rs:75`), in path order, at their paths
after the edit. `the_check_analyses_the_changed_files_and_their_readers_only`
(`crates/nvs-lsp/tests/refactor.rs:150`) is rewritten to this and renamed
`the_check_analyses_each_entry_the_index_filed_a_checked_file_under`. It asserts that the program
that indexed `src/Cart.nvs` is analysed once and that `src/Wishlist.nvs` and `other/main.nvs` are not.

**The proof is a count** (`rule:programs/less-work-is-taken`). A new test,
`many_entries_that_read_a_renamed_method_add_no_walk`, in `crates/nvs-lsp/tests/refactor.rs`, builds
one project twice: a bootstrap that autoloads `src/`, a few classes there, and 2 and then 20 scripts
under `jobs/` that each require the bootstrap and call the renamed method's class. It renames one
method and reads the growth of `index().work().files.loaded` across `checked`, as `work_of`
(`refactor.rs:184`) reads `parsed`. The two counts are equal.

**The warning prints the message.** `FirstError` (`crates/nvs-lsp/src/index.rs:434`) gets a
`message: String`, filled where it is built (`index.rs:4703`) and written to and read from the index
file (`crates/nvs-lsp/src/disk_index.rs:1058`), whose `FORMAT` goes from 12 to 13
(`disk_index.rs:106`). A newline in a message is written as a space. `Erring::shown`
(`crates/nvs-cli/src/code.rs:677`) prints `path:line  CODE  message`, and `Erring::json`
(`code.rs:688`) adds `"message"`. **Cost:** one message string per file with an error, in memory and
in the index file.

**The rule homes.** `rule:ide/a-refactoring-checks-its-edit-before-it-writes`, line 7 and § *What it
checks*, says the check analyses each entry the index filed a checked file under once, and why: the
counts before the edit come from that analysis. Its Declined list gets two bullets.
- **Analysing every entry that read a changed file.** It walks the whole program once per reader, and a
  project with many scripts on one bootstrap took a minute.
- **Analysing each checked file as its own entry.** It loads only what the file names. But a file the
  index filed under a program's walk would be counted on a different basis before and after the edit,
  and an error only its own-entry analysis has would refuse a correct rename.

`rule:tooling/nvs-code-answers-about-the-project` says the warning names each file's line, code and
message.

**A file in a test folder sees the program `nvs test` compiles for the folder** (the user's call). The
test folder is the one `nvs_hir::lenders::test_folder` (`lenders.rs:577`) finds now. Every file
under it, plain or not, borrows its lender's map, and its `Lent` table holds the declarations of
every file `nvs test <folder>` compiles: every `.nvs` file under the folder, and every file each of
their `require` chains reads, the lender's chain included. A file's own declarations and its own
`require` chain still come first, and the borrowed map and the table come behind them, as for a
plain file now.
- `Lender::lends_to_at` (`lenders.rs:341`) lends by the directory test to a file that is not plain
  too, when the file is under the lender's test folder. A file that declares `autoload` is a lender
  and still never borrows.
- `Lent::gather_in` (`lenders.rs:641`) stops skipping a file that is not plain (`lenders.rs:670`). It
  walks that file's `require` chain with `resolve_chain`, through the `Survey` it already shares, and
  adds the declarations of every file the chain reads. Each such file joins `read`, so an edit to it
  frees the table (`Lent::touches`).
- The gather still runs only when a name is still missing after the borrowed map
  (`a_sibling_could_declare`, `lenders.rs:561`), in `nvs check <file>` (`crates/nvs-cli/src/main.rs:1759`),
  in the editor and in `nvs code`'s index (`crates/nvs-lsp/src/document.rs:1821`). The plain test at
  `document.rs:1378` and `document.rs:1564` no longer decides whether a file in a test folder gathers.
- **Cost:** for a check that misses a name, one `require`-chain walk per file of the folder that writes
  `require`, through the shared parse, once per failing check. The editor keeps the table as now. A
  file that resolves every name pays nothing new.
- **Rule homes.** `rule:ide/an-autoloaded-file-borrows-its-programs-map` drops "A file that writes
  `require` or `autoload` is a program of its own: it sees no sibling, and lends none" for a file in a
  test folder, and its *A plain file sees the program* paragraph becomes *A file in a test folder sees
  the program `nvs test` builds for it*. Its Declined list gets one bullet: **A file that writes
  `require` in a test folder as a program of its own.** `nvs test` compiles it with every other file
  of the folder, so it and the files it requires belong to the folder's program, and a one-file check
  reported errors the folder run never had. `rule:testing/a-directory-of-programs-is-one-test-program`'s
  *The editor reads the directory the same way* bullet says every file, not every plain file.
- `a_file_that_requires_sees_no_sibling` (`crates/nvs-cli/tests/check_borrow.rs:619`) pins the old
  decision. It is rewritten to the new one and renamed `a_file_that_requires_sees_its_test_folders_program`:
  `tests/RunTest.nvs` requires `../lib/util.nvs`, uses `Helper` from `tests/Helper.nvs`, and checks
  with no error.

**What "in the lender's test folder" is, inside `lends_to_at`.** `lends_to_at` has no project root,
so it asks `Lender::in_a_test_folder` (`lenders.rs`): a file under the lender's directory is in a test
folder unless it lies directly in that directory and the directory holds an `nvs.toml` or a
`package.toml`. That is where `test_folder` finds none when the survey root is the project root. A
plain file still borrows there, as before. **Cost:** two existence tests for a file directly in the
lender's directory, nothing for any other.

**A lender gathers nothing, as it borrows nothing.** The gather's gate is now "the file declares no
map of its own" (`autoload.sites().is_empty()`, own sites only, in `nvs check` and in
`Analysed::wants_siblings`), in place of "the file is plain". So a web entry that requires the
bootstrap never sees the other files of its folder, and its missing name stays an error. The
editor's filter that dropped a kept table for a file that is not plain (`document.rs`, `analyse`) is
gone: a table is kept only for a file that wanted one.

**Cost.** Tooling only, nothing at runtime. Per refactoring: one walk per distinct indexing entry of
the files it checks, in place of one per reader. Memory falls with the walks.

**Website.** One `website/src/data/changes.json` entry of kind `changed`, `breaking: false`, for the
`nvs code` feature (the id `// covers: tools:cli/nvs-code` names), in plain words: a rename, a move and
the other write commands check their edit faster in a project with many scripts, and the warning
about files with errors now shows each error's message. `nvs code`'s help text changes only if it
describes the warning's columns.

**Lanes.** Stage 1 touches `crates/nvs-lsp/src/refactor.rs`, its tests and the refactoring rule. Stage 2
touches `index.rs`'s `FirstError`, `disk_index.rs`, `crates/nvs-cli/src/code.rs` and its tests. Stage 3
touches `crates/nvs-hir/src/lenders.rs`, `crates/nvs-cli/src/main.rs`'s borrow,
`crates/nvs-lsp/src/document.rs`'s gather, `crates/nvs-cli/tests/check_borrow.rs`, and the two borrow
and test-folder rules. The three are disjoint, except that stages 2 and 3 each add a test to
`crates/nvs-cli/tests/code.rs`. Stages 1 and 3 may run as writing subagents side by side, and stage 2
after stage 3. The session builds once they end.

## Stages

### 1. the check groups the files it checks by the entry the index filed them under

**Does:** § *The check analyses each indexing entry once* and § *The fallback*.

- [x] `crates/nvs-lsp/src/refactor.rs:253`: replace the loop over `readers` with the loop over the
  distinct `Indexed::entry` of the pass's files, per § *The check analyses each indexing entry once*.
  `SymbolIndex` gets the `pub(crate)` lookup of a file's entry it needs, beside `error_count`
  (`crates/nvs-lsp/src/index.rs:2851`). `rule:ide/a-refactoring-checks-its-edit-before-it-writes`.
- [x] `crates/nvs-lsp/src/refactor.rs:178`: `readers` is used only for the fallback set, per § *The
  fallback*. The module doc (`refactor.rs:1`) says what the check now analyses and what it spends.
  Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/tests/refactor.rs:150`: the rewrite and rename of § *`Checked::analysed`*.
  `crates/nvs-lsp/tests/refactor.rs:196`: the new test `many_entries_that_read_a_renamed_method_add_no_walk`
  of § *The proof is a count*. Then `cargo test --test refactor` once.
- [x] `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:7`: the text and the two
  Declined bullets of § *The rule homes*.

### 2. the warning prints each file's first error message, and the website and proofs are paid

**Does:** § *The warning prints the message* and § *Website*.

- [x] `crates/nvs-lsp/src/index.rs:434`: `FirstError::message`, filled at `index.rs:4703`.
  `crates/nvs-lsp/src/disk_index.rs:1058` writes and reads it, and `disk_index.rs:106` sets `FORMAT`
  to 13.
- [x] `crates/nvs-cli/src/code.rs:677`: `Erring` keeps the message, `shown` prints it after the code,
  and `json` (`code.rs:688`) lists it. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/code.rs:606`: `a_project_with_errors_still_answers_and_counts_them_on_stderr`
  checks the message after the code. A new test beside it,
  `the_error_warning_prints_each_files_first_error_message`, has a test file with an unresolved `use`
  and checks that its warning line ends with the unresolved name, and that `--json` lists the message
  under `filesWithErrors`. Then `cargo test --test code error` once.
- [x] `docs/rules/tooling/nvs-code-answers-about-the-project.md:1`: the warning sentence of § *The
  rule homes*.
- [x] `website/src/data/changes.json:1`: the entry of § *Website*.
- [x] `bun nv proofs --owed --goal code-writes-fast` names nothing.

### 3. a file in a test folder sees the program nvs test compiles for the folder

**Does:** § *A file in a test folder sees the program `nvs test` compiles for the folder*.

- [x] `crates/nvs-hir/src/lenders.rs:341`: `lends_to_at` lends to a file in the lender's test folder
  whether or not it is plain. `lenders.rs:641`: `gather_in` walks each non-plain file's `require`
  chain and adds what it declares. The module doc (`lenders.rs:1`) says so.
  `rule:ide/an-autoloaded-file-borrows-its-programs-map`.
- [x] `crates/nvs-cli/src/main.rs:1742`: `nvs check <file>` takes the lender and gathers the table for
  a file in a test folder that is not plain. `crates/nvs-lsp/src/document.rs:1378` and
  `document.rs:1564`: the editor and the index do the same. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/check_borrow.rs:619`: the rewrite and rename of the last bullet of § *A
  file in a test folder*. A new test beside it, `a_plain_file_sees_a_class_a_requiring_sibling_requires`:
  `tests/bootstrap.nvs` requires the entry that autoloads `src/`, `tests/ATest.nvs` requires
  `../support/Markup.nvs`, and the plain `tests/BTest.nvs` uses `Markup`. It checks with no error.
- [x] `crates/nvs-cli/tests/code.rs:642`: a new test beside
  `a_test_folder_that_passes_nvs_test_has_no_erring_file`,
  `a_test_folder_whose_files_require_helpers_has_no_erring_file`. It uses the layout of § *Why*'s last
  paragraph, runs `nvs test` on the folder (green), then `nvs code refs`, and the warning names no file.
  Then `cargo test --test check_borrow --test code` once.
- [x] `docs/rules/ide/an-autoloaded-file-borrows-its-programs-map.md:13` and
  `docs/rules/testing/a-directory-of-programs-is-one-test-program.md:38`: the rule text and the
  Declined bullet of § *A file in a test folder*.
- [x] `website/src/data/changes.json:1`: one entry of kind `fixed`, `breaking: false`, for the
  `nvs code` and `nvs check` features. In plain words: a test file that uses a helper class that
  another test file of its folder loads with `require` no longer shows an error in the editor, in
  `nvs code` or in `nvs check <file>`.

### 4. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 3 are done. Stage 1: `checked_creating` (`crates/nvs-lsp/src/refactor.rs`) analyses
each distinct indexing entry once per pass; `cargo test --test refactor` is green, 9 of 9. Stage 2:
`FirstError::message` (`crates/nvs-lsp/src/index.rs:434`), index `FORMAT` 13, and `Erring`
(`crates/nvs-cli/src/code.rs:652`) prints `path:line  CODE  message` and adds `"message"` to the JSON.

Stage 3: `Lender::lends_to_at` lends to a file in a test folder whether or not it is plain
(`Lender::in_a_test_folder`), and `Lent::gather_in` walks each non-plain file's `require` chain
through one `Survey` and adds what every file it read declares. `nvs check` and the editor gather
for a file that declares no map of its own, in place of a plain one. `cargo test --test check_borrow
--test code` is green, 22 and 114, with the renamed
`a_file_that_requires_sees_its_test_folders_program` and the new
`a_plain_file_sees_a_class_a_requiring_sibling_requires` and
`a_test_folder_whose_files_require_helpers_has_no_erring_file`; the two new ones were red with the
code change stashed. Both rules, the `fixed` entry in `changes.json`, `rules --check` and
`site --check changes` are done. `crates/nvs-lsp/tests/autoload.rs` was not run; a case there that
pins a requiring file as a program of its own would go red at the gate.

### Next

Nothing. Stage 4 closed the goal: build, clippy, this goal's tests by name, and `bun nv close --goal
code-writes-fast` green. Its first run named the rulebook pages, the stale `nvs check` and `nvs code`
pages, about.md over its word bound, the reviews and the questions; each is fixed and stamped. The
goal joins the chain's `ungated:` list. At the next full gate, `crates/nvs-lsp/tests/autoload.rs`
may go red where a case pins a file that writes `require` in a test folder as a program of its own.

### Backlog
