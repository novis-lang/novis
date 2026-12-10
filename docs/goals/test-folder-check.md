---
looper: 1
title: "a one-file check, the editor and nvs code see the program nvs test builds for the file's test folder"
summary: "Reached when nvs check of one plain file, the language server and nvs code resolve a class declared in another plain file of the same test folder or in a file the folder's bootstrap requires, exactly the program nvs test compiles for that folder, a file a one-file check reaches reports exactly what a check of that file alone reports, and nothing reports an error a folder run does not."
context: [crates/nvs-hir/src/lenders.rs, crates/nvs-cli/src/main.rs, docs/rules/ide/an-autoloaded-file-borrows-its-programs-map.md, docs/rules/testing/a-directory-of-programs-is-one-test-program.md, crates/nvs-cli/tests/check_borrow.rs]
stages:
  - id: 1
    title: "nvs check of one plain file sees the program nvs test builds for its test folder"
    status: done
  - id: 2
    title: "the language server and nvs code see the same set, and the website says what was fixed"
    status: open
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/index.rs, crates/nvs-cli/src/code.rs, crates/nvs-lsp/tests/autoload.rs]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: check-one-file
    stage: 1
    name: "nvs check of a plain test file resolves a class another plain file of its folder declares, with and without a bootstrap file, and a class a file the bootstrap requires declares, still reports a class the program does not declare, and a file the check reaches reports what a check of it alone reports"
    run: [cargo, test, --test, check_borrow]
    tests: [a_plain_file_sees_a_class_of_a_plain_sibling, a_plain_file_under_a_bootstrap_sees_a_class_of_a_plain_sibling, a_plain_file_sees_a_class_its_bootstrap_requires, a_plain_file_still_reports_a_class_no_sibling_declares, a_file_that_requires_sees_no_sibling, a_reached_file_reports_what_its_own_check_reports]
    timeout: 1800
  - id: editor
    stage: 2
    name: "the language server publishes no error for a plain test file that uses a sibling's class, and nvs code counts no such file as having errors"
    run: [cargo, test, --test, autoload]
    tests: [a_plain_test_file_resolves_a_sibling_class]
    timeout: 1800
  - id: code-count
    stage: 2
    name: "nvs code over a project whose test folder passes nvs test warns about no erring file"
    run: [cargo, test, --test, code]
    tests: [a_test_folder_that_passes_nvs_test_has_no_erring_file]
    timeout: 1800
  - id: proofs
    stage: 2
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, test-folder-check]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, test-folder-check]
    timeout: 900
---

# a one-file check, the editor and nvs code see the program nvs test builds for the file's test folder

## Why

`nvs test <folder>` compiles a folder as one program: its entry requires every `.nvs` file under the
folder that no other file there requires (`rule:testing/a-directory-of-programs-is-one-test-program`).
So a test file may use a helper class declared in another plain file of the folder, and the run
passes.

A check of that one file does not see the helper. `nvs check tests/HelperTest.nvs` compiles the file as
its own entry (`crates/nvs-cli/src/main.rs:1749`). When it reports `E0303` or `E0306`, it looks for a
lender, a program whose `require` chain declares `autoload` (`main.rs:1490`, `crates/nvs-hir/src/lenders.rs:439`),
and borrows that lender's `autoload` map only. A plain helper beside the test is no `autoload` site, so
nothing lends it, with or without a bootstrap file in the folder. The language server borrows the same
way (`rule:ide/an-autoloaded-file-borrows-its-programs-map`, `crates/nvs-lsp/src/server.rs:3885`), and
`nvs code` counts every such file as having errors (`Index::erring_files`,
`crates/nvs-lsp/src/index.rs:3301`; the warning at `crates/nvs-cli/src/code.rs:672`).

The smallest case: a project with an empty `nvs.toml`, `tests/Helper.nvs` declaring `class Helper` with
a static method, and `tests/HelperTest.nvs` with a `#[Test]` that calls it. `nvs test tests` passes.
`nvs check tests/HelperTest.nvs` reports `` error[E0303]: `Helper` is not declared ``. An editor hook
that checks each saved file, and the editor itself, show that false error on every such test file.

The same gap has two more shapes. A helper class in a file the folder's bootstrap reaches by `require`,
not by `autoload`, is in the program `nvs test` compiles, and a one-file check reports its `use` as
`E0306`: a lender lends its `autoload` map only, never the declarations its walk read. And a one-file check
of a test file has been seen to report `E0401` and `E0406` inside another file the check reaches, an
autoloaded class, when a check of that file alone reports nothing. That one is not reproduced yet. A likely
cause, not checked: the reached file is resolved through the test file's lender, while alone it borrows a
different lender's map, so one of its names lands on another class.

## Standing decisions

**A plain file sees the declarations of the other plain files of its test folder.** A plain file is the
one `lenders::is_plain` (`lenders.rs:376`) names: its code writes neither `require` nor `autoload`. Its
test folder is the folder `nvs test` would be given for it:

- the directory of the lender that holds it by the directory test, when one does (the folder of the
  bootstrap-requiring file, `rule:ide/an-autoloaded-file-borrows-its-programs-map`);
- otherwise, the first folder below the project root (`lenders::project_root`, `lenders.rs:470`) that
  holds the file;
- a plain file directly in the project root has no test folder beyond the root program, which holds it
  already, and gains nothing.

**It also sees the declarations of every file the lender's walk read.** A bootstrap's `require` chain is
part of the program `nvs test` compiles, so a class declared in a required file is lent beside the
`autoload` map. The lender's walk already reads those files (`rule:ide/an-autoloaded-file-borrows-its-programs-map`
names the set), so this keeps no new walk; it lends declarations the walk has in hand.

**A file a one-file check reaches reports exactly what a check of that file alone reports.** Each reached
file is resolved through its own lender's map, never through the map of the file being checked, and a
reached file's own errors are reported only as its own check would report them. Stage 1 reproduces the
seen case first.

The analysis of the file places those declarations behind the file's own and behind the borrowed map,
each resolving against the directory of the file that wrote it, as borrowed declarations already do. A
borrowed declaration reports nothing, as the rule's bullet says. A file that writes `require` or
`autoload` is a program of its own, sees no sibling, and lends nothing new.

- **Simplicity.** One definition serves `nvs check`, the language server and `nvs code`. It is the set
  `nvs test` compiles, so a file that passes a folder run passes a one-file check.
- **Memory.** The sibling declarations of one folder per borrowing analysis, O(files in the folder),
  the same order as the map a lender lends today. Nothing grows with traffic or edits.
- **Speed.** The survey that finds lenders (`lenders::sources`, `lenders.rs:530`) already lists the
  folder's files and knows which are plain, so no new walk of the tree. The siblings' declarations are
  read once per analysis and kept as the lender's are; an edit to a sibling re-analyses the files that
  borrowed from it, as an edit to a lender's declaring file does.
- **Security.** None: a check reads only files of the project it already reads.

**Declined:**

- **Every plain file of the project.** A name only one test folder declares would resolve in a file of
  another folder, which `nvs test` on that folder rejects.
- **Only the file's own directory.** A test in `tests/unit/` using a helper in `tests/` passes
  `nvs test tests` and would still fail the check.
- **A setting naming the test folders.** A false error stays the default until somebody finds it, which
  the borrow rule's own Declined list already rejects for the entry point.
- **Holding `E0303` back for a plain file.** Hover, completion and go-to-definition would still lack the
  type, and a real misspelt name would be hidden with it.

**The rules.** Stage 1 adds a paragraph to `rule:ide/an-autoloaded-file-borrows-its-programs-map` (the
`nvs check` half) and a sentence to `rule:testing/a-directory-of-programs-is-one-test-program`; stage 2
adds the editor's half. Each states the trade-offs above and the Declined list.

**Website.** `website/src/data/changes.json` gets one `fixed` entry, `breaking: false`, with the feature
id `bun nv proofs --owed --goal test-folder-check` prints for it. Its text says what a user saw and what
happens now, as AGENTS.md § *Text an end user reads* says, for example "`nvs check` of one test file
finds a class from another file in the same test folder." Any page that says what `nvs check` of one
file reads is reread and stamped.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 2 edits `crates/nvs-lsp/src/server.rs` and `index.rs`, which
`editor-server-hardening` also edits, so this goal runs after it on the chain.

## Stages

### 1. nvs check of one plain file sees the program nvs test builds for its test folder

- [x] `crates/nvs-cli/tests/check_borrow.rs:1`: the six tests of the `check-one-file` check, written
  first with the cases from § *Why*, and run once by name. Their result before the fix goes in
  `### State`. For `a_reached_file_reports_what_its_own_check_reports`, first build the layout: a
  bootstrap with an `autoload` map, an autoloaded class whose name also resolves under a second lender,
  and a test file that uses it. If no layout reproduces the seen errors, write what was tried in
  `### State` and keep the test as the guard.
  - [x] the six tests written and run once by name
  - [x] the result before the fix recorded in `### State`
- [x] `crates/nvs-hir/src/lenders.rs:439`: the test folder of a plain file, the plain files under it and
  the declarations the lender's walk read, beside `first_lender`, with their docs.
  - [x] `test_folder`, `Lent` and `a_sibling_could_declare` in `lenders.rs`
  - [x] `autoload::declared_names`, and the walk's probe loads a file of `Lent` behind the map
- [x] `crates/nvs-cli/src/main.rs:1490`: the one-file check places the siblings' declarations behind
  the borrowed map, and a borrowed declaration reports nothing.
  - [x] the lender search, then the sibling gathering, each at most once per check
  - [x] the searched-folder note kept for a check no lender reaches
- [x] `docs/rules/ide/an-autoloaded-file-borrows-its-programs-map.md:1` and
  `docs/rules/testing/a-directory-of-programs-is-one-test-program.md:1`: the `nvs check` half, then
  `bun nv rules --render`.

### 2. the language server and nvs code see the same set, and the website says what was fixed

- [ ] `crates/nvs-lsp/tests/autoload.rs:1`: `a_plain_test_file_resolves_a_sibling_class`, written
  first and run once by name.
- [ ] `crates/nvs-lsp/src/server.rs:3885`: the workspace's borrowing analysis adds the same siblings
  through the `lenders.rs` function of stage 1, and an edit to a sibling re-analyses the files that
  borrowed from it.
- [ ] `crates/nvs-cli/tests/code.rs:1`: `a_test_folder_that_passes_nvs_test_has_no_erring_file`.
- [ ] `docs/rules/ide/an-autoloaded-file-borrows-its-programs-map.md:1`: the editor's half.
- [ ] `website/src/data/changes.json:1`: the entry of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal test-folder-check`, and every proof it names is written.

### 3. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. Its check passes: `cargo test --test check_borrow` runs all 21 cases green.

- **Before the fix**, three of the six new tests failed with the errors of § *Why*:
  `a_plain_file_sees_a_class_of_a_plain_sibling` and
  `a_plain_file_under_a_bootstrap_sees_a_class_of_a_plain_sibling` (`E0303` `Helper`), and
  `a_plain_file_sees_a_class_its_bootstrap_requires` (`E0306` `Support\Fixture`). The other three
  passed.
- **The reached-file case did not reproduce.** The layout tried: `index.nvs` maps `Shop` to `src/`, and
  `admin/index.nvs` maps `Shop` to `admin/src/`, whose `Item` lacks the `price()` that `src/Cart.nvs`
  calls. `tests/bootstrap.nvs` requires `index.nvs`, and `tests/CartTest.nvs` uses `Shop\Cart`. A check
  of `CartTest.nvs` reports nothing in `Cart.nvs`, as a check of `Cart.nvs` alone does. The test stays
  as the guard.
- **How it works.** `nvs_hir::lenders::Lent` maps each name a plain sibling, or a plain file the
  lender's walk read, declares to its path. `resolve_program_linted` takes it as a new `lent` argument
  after `borrowed`. The walk's probe loads a `Lent` file as a root only after the `autoload` map misses.
  `front_end_in` (`main.rs`, the search block after `Phase::Check`) gathers it once, only for a plain
  file still reporting a non-`Core` `E0303` or `E0306`. The editor passes `Lent::default()` for now
  (`crates/nvs-lsp/src/document.rs:1650`).
- The rules have the `nvs check` half and its Declined list.

### Next

- Stage 2's first item: `crates/nvs-lsp/tests/autoload.rs`, `a_plain_test_file_resolves_a_sibling_class`,
  written first.
- Then the server: `crates/nvs-lsp/src/document.rs:1650` passes a `Lent` built from the survey's files
  in place of `Lent::default()`. Its owner is the borrowing analysis at `crates/nvs-lsp/src/server.rs:3885`.
  An edit to a sibling re-analyses the files that borrowed from it. `Lent::gather` lists and parses
  from disk, so the server should build the table from its index rather than call it per analysis.
- Then `nvs code` (`crates/nvs-cli/tests/code.rs`), the editor's half of the rule, `changes.json` and
  the proofs.
- No existing test is expected to go red.

### Backlog

- **`crates/nvs-cli/src/main.rs:1490`: a reached file resolves through its own lender, and reports
  only what its own check reports.** Not built. No layout reproduced the seen `E0401` and `E0406` (see
  `### State`), so there was no failing case to fix against. `a_reached_file_reports_what_its_own_check_reports`
  is the guard. A report with a reproducing layout reopens it.
