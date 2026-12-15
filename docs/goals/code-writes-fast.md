---
looper: 1
title: "A refactoring's check analyses each indexing entry once, not every reader"
summary: "Reached when a rename's check walks each distinct entry the index filed its checked files under once, so many entry points reading the renamed class add no walk, and the error warning of nvs code prints each file's first error message beside its code."
context: [crates/nvs-lsp/src/refactor.rs, docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md, docs/rules/tooling/nvs-code-answers-about-the-project.md]
stages:
  - id: 1
    title: "the check groups the files it checks by the entry the index filed them under"
    status: open
    context: [crates/nvs-lsp/tests/refactor.rs, crates/nvs-lsp/src/document.rs]
  - id: 2
    title: "the warning prints each file's first error message, and the website and proofs are paid"
    status: open
    context: [crates/nvs-cli/src/code.rs, crates/nvs-lsp/src/disk_index.rs, crates/nvs-cli/tests/code.rs]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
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
  - id: close
    stage: 3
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

## Standing decisions

**The check analyses each indexing entry once.** Every file the index holds records the entry point
whose analysis indexed it (`Indexed::entry`, `crates/nvs-lsp/src/index.rs:667`), and its
`error_counts` (`index.rs:642`) come from that analysis. A pass of `checked_creating` takes the set of
files it checks (the changed files first, then the files `reached` adds), maps each to its
`Indexed::entry`, and analyses each distinct entry once with `analyse_with`, passing the whole set as
`checks`. It never loops over the readers. The counts before and after an edit then come from the
same analysis of each file, so an error that only another program's walk shows neither refuses an
edit nor lets one through. A file the index does not hold, such as a created file or a file at the
path a move gives it, is its own entry and borrows through `Reads::lender_for`
(`crates/nvs-lsp/src/document.rs:1214`), as an open document does. An entry already analysed in an
earlier pass is not analysed again. A new pass analyses only the entries of the files it added.
**Safe fallback** if one entry's walk does not reach a checked file: that file is analysed as its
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

**Cost.** Tooling only, nothing at runtime. Per refactoring: one walk per distinct indexing entry of
the files it checks, in place of one per reader. Memory falls with the walks.

**Website.** One `website/src/data/changes.json` entry of kind `changed`, `breaking: false`, for the
`nvs code` feature (the id `// covers: tools:cli/nvs-code` names), in plain words: a rename, a move and
the other write commands check their edit faster in a project with many scripts, and the warning
about files with errors now shows each error's message. `nvs code`'s help text changes only if it
describes the warning's columns.

**Lanes.** Stage 1 touches `crates/nvs-lsp/src/refactor.rs`, its tests and the ide rule. Stage 2
touches `index.rs`'s `FirstError`, `disk_index.rs`, `crates/nvs-cli/src/code.rs` and its tests. The
two are disjoint and may run as two writing subagents side by side. The session builds once both end.

## Stages

### 1. the check groups the files it checks by the entry the index filed them under

**Does:** § *The check analyses each indexing entry once* and § *The fallback*.

- [ ] `crates/nvs-lsp/src/refactor.rs:253`: replace the loop over `readers` with the loop over the
  distinct `Indexed::entry` of the pass's files, per § *The check analyses each indexing entry once*.
  `SymbolIndex` gets the `pub(crate)` lookup of a file's entry it needs, beside `error_count`
  (`crates/nvs-lsp/src/index.rs:2851`). `rule:ide/a-refactoring-checks-its-edit-before-it-writes`.
- [ ] `crates/nvs-lsp/src/refactor.rs:178`: `readers` is used only for the fallback set, per § *The
  fallback*. The module doc (`refactor.rs:1`) says what the check now analyses and what it spends.
  Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [ ] `crates/nvs-lsp/tests/refactor.rs:150`: the rewrite and rename of § *`Checked::analysed`*.
  `crates/nvs-lsp/tests/refactor.rs:196`: the new test `many_entries_that_read_a_renamed_method_add_no_walk`
  of § *The proof is a count*. Then `cargo test --test refactor` once.
- [ ] `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:7`: the text and the two
  Declined bullets of § *The rule homes*.

### 2. the warning prints each file's first error message, and the website and proofs are paid

**Does:** § *The warning prints the message* and § *Website*.

- [ ] `crates/nvs-lsp/src/index.rs:434`: `FirstError::message`, filled at `index.rs:4703`.
  `crates/nvs-lsp/src/disk_index.rs:1058` writes and reads it, and `disk_index.rs:106` sets `FORMAT`
  to 13.
- [ ] `crates/nvs-cli/src/code.rs:677`: `Erring` keeps the message, `shown` prints it after the code,
  and `json` (`code.rs:688`) lists it. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [ ] `crates/nvs-cli/tests/code.rs:606`: `a_project_with_errors_still_answers_and_counts_them_on_stderr`
  checks the message after the code. A new test beside it,
  `the_error_warning_prints_each_files_first_error_message`, has a test file with an unresolved `use`
  and checks that its warning line ends with the unresolved name, and that `--json` lists the message
  under `filesWithErrors`. Then `cargo test --test code error` once.
- [ ] `docs/rules/tooling/nvs-code-answers-about-the-project.md:1`: the warning sentence of § *The
  rule homes*.
- [ ] `website/src/data/changes.json:1`: the entry of § *Website*.
- [ ] `bun nv proofs --owed --goal code-writes-fast` names nothing.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Written on 2026-12-15. Nothing is built. The repro numbers in § *Why* are from the release `nvs` at
`e9d8fa2af`.

### Next

Stage 1, all four items, in order: `crates/nvs-lsp/src/refactor.rs:253` first, then
`crates/nvs-lsp/tests/refactor.rs:150` and `refactor.rs:196`, then
`docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:7`. Stage 2's files are disjoint
(§ *Lanes*), so a session with room may hand stage 2 to a writing subagent in parallel.
`the_check_analyses_the_changed_files_and_their_readers_only` is expected to go red until it is
rewritten.

### Backlog
