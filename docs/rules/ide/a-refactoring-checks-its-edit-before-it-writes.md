Every refactoring applies its edit in memory and analyses it before anything is written, and an edit
that adds an error is refused with that error's message and position.

One function does it, `nvs_lsp::refactor::checked`, and both clients call it: `nvs code` before it
writes a file and the server before it answers. So the command and the editor refuse the same edit
with the same message. It takes the refactoring's rewrites and file moves, overlays the changed texts
on the open buffers, and analyses each entry the index filed a checked file under, once. Every file
the index holds records the entry whose analysis indexed it
(`rule:ide/the-index-is-incremental-and-persistent`). Errors are counted per file and per code. The
counts before the edit are the ones that analysis recorded for each file, so they cost no analysis,
and an error counts after the edit only in the analysis of its file's entry, so both counts come from
the same walk. Each entry is analysed with the edit, and the first error whose count
grew is the refusal. A message and a position are not compared: an error that
names a renamed symbol changes its text without being new, and the edit moves the text.

- **What passes through it:** rename, in both clients, with the file a type's rename moves.
  `nvs code move`. The four generators of
  `rule:ide/a-code-action-writes-only-what-is-already-determined`, which check only the edited
  document, since their edit adds a declaration to it and nothing else. That form analyses the
  rewritten document once and counts against the analysis the request already has.
- **A warning never refuses an edit,** and neither does an error the program already had. A
  refactoring in a project with an unrelated error still works.
- **The check sees only what the compiler sees.** A break no error reports, such as a string a
  callback compares with a property's name, is a site the index must hold, so the rename rewrites it.
- **`nvs code` writes only the text its analysis read.** Every edit's offsets were computed against
  that text, so a file whose bytes no longer hash to the index's digest of it refuses the whole write,
  names the file and writes nothing. `a_rename_refuses_a_file_that_changed_after_its_analysis_read_it`
  in `crates/nvs-cli/src/code.rs` pins it.
- **`nvs code` writes each file whole or not at all.** It writes every changed file to a temporary
  file in the same folder, with the permissions of the file it replaces, before it renames the
  first one over its file. A temporary file that cannot be written deletes them all, changes
  nothing and names the file. No journal is kept: two files can differ in time by one rename, and
  this check already makes each state a program that compiles or one that did before. The cost is
  one more file and one `fsync` per changed file, until its rename. `crates/nvs-cli/tests/code.rs`'s
  `a_refactoring_that_cannot_write_a_file_leaves_it_whole` and `a_refactoring_keeps_a_files_permissions`
  pin it.
- **No refactoring changes a file of a fetched package,** a file under a `vendor` folder whose
  parent has an `nvs.toml`. The next `nvs pkg fetch` would write it again, so the edit would be
  lost. Both clients refuse the whole edit and name the file (`nvs_lsp::refactor::fetched`): `nvs
  code` before it writes, and the server's rename and commands before they answer.
  `a_refactoring_that_touches_a_fetched_package_changes_nothing` pins it.
- **A moved file is analysed at its new path,** and its old path stays readable on disk during the
  check, so a use the edit missed that names the old place adds no error.
- **Not checked:** the editor's `willRenameFiles`. The client has already moved the file and cannot
  undo a drag, so a refusal would only drop the `require` edits. The diagnostics after the move name
  what broke. An override completion row checks for an error inside the text it writes: in a
  half-written document, the parser recovers somewhere else once the text is in, so a count before and
  after would move.

**What it checks.** The analyses with the edit check the files it writes, moves or creates first. A
file whose check read a row the edit moved is checked in a second pass. Every other file keeps the
checked output the session has for it, or is left out, and a file left out adds no error. A moved
graph row or attribute, a created file and a reader whose uses the index did not record check every
file that an entry reading a changed file read. Each pass analyses each distinct entry of the files it
added once, and never one entry per reader. A file the index does not hold, such as a created file, is
its own entry, and so is a checked file that its entry's walk does not load. A moved file is grouped
under the entry of its path before the move. Each file is parsed and checked once per refactoring,
however many readers share it, and a list of renames applies every rewrite before one check
(`rule:ide/one-change-graph-answers-every-caller`). `a_rename_parses_each_file_once_and_checks_only_the_files_its_edit_reaches`,
`a_list_of_renames_checks_each_reached_file_once`,
`the_check_analyses_each_entry_the_index_filed_a_checked_file_under` and
`many_entries_that_read_a_renamed_method_add_no_walk` in `crates/nvs-lsp/tests/refactor.rs` count it.

**Memory:** nothing at runtime, since only source is edited. Per file the index holds, one key and
one count per distinct error it has, on disk too. Per refactoring, the parse and the check of each
file it reaches, on the caller's thread, dropped with the answer. The counts are read from the index
file, which is untrusted. A count raised there can only let an edit through that adds an error, and
`nvs check` still reports it.

**Declined:**
- **Refusing an edit on any error after it.** A project that already has an error could then not be
  refactored at all, and the error the edit is meant to fix would refuse it.
- **Comparing errors by message.** A rename changes the names inside a message, so every error that
  names the renamed symbol would look new.
- **Analysing every entry that read a changed file.** It walks the whole program once per reader, and a
  project with many scripts on one bootstrap took a minute.
- **Analysing each checked file as its own entry.** It loads only what the file names. But a file the
  index filed under a program's walk would be counted on a different basis before and after the edit,
  and an error only its own-entry analysis has would refuse a correct rename.
