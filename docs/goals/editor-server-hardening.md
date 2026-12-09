---
looper: 1
title: "the language server and the editor extension hold on bad input, a busy child and a failed watch"
summary: "Reached when the front bounds every message length, ends a child that does not end, survives a replaced binary, the server's own watcher reports a failed watch and sees a renamed folder, a refactoring writes each file whole or not at all, and the extension runs no binary a workspace chose."
context: [crates/nvs-lsp/src/front.rs, crates/nvs-lsp/src/front/wire.rs, crates/nvs-lsp/src/watcher.rs, docs/rules/ide/the-analysis-runs-in-a-child-the-front-replaces.md]
stages:
  - id: 1
    title: "the front bounds a message, ends a child that does not end, and survives a child that cannot start"
    status: done
    context: [crates/nvs-lsp/src/front/mirror.rs, crates/nvs-cli/tests/lsp_front.rs, crates/nvs-cli/tests/lsp_replace.rs]
  - id: 2
    title: "the watcher reports a failed watch and sees every index input, and the graph forgets a deleted file"
    status: done
    context: [crates/nvs-lsp/src/disk_index.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-lsp/src/file_key.rs, crates/nvs-lsp/tests/progress.rs]
  - id: 3
    title: "a refactoring writes each file whole or not at all, and the extension runs no binary a workspace chose"
    status: done
    context: [crates/nvs-cli/src/code.rs, editors/vscode/package.json, editors/vscode/src/extension.ts, editors/vscode/src/redactions.ts]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: front
    stage: 1
    name: "a length past the cap ends the front with an error and no allocation of that size, a child that keeps running after its input closes is ended, a failed start tells the editor, a child of another build asks for a restart, a child that crashes at every start is started once per window, and a planned replace waits for open requests"
    run: [cargo, test, --test, lsp_front]
    tests: [a_length_past_the_cap_ends_the_front_cleanly, a_child_that_runs_on_after_its_input_closes_is_ended, a_failed_start_tells_the_editor_and_leaves_the_front_stopped, a_child_of_another_build_asks_for_a_restart, a_child_that_crashes_at_every_start_is_started_once_per_window, a_planned_replace_waits_for_open_requests, the_folders_the_front_keeps_are_the_current_set]
    timeout: 1800
  - id: watch
    stage: 2
    name: "a watch that cannot be set is logged once and the stamps are checked at the long idle, a renamed folder reaches the index, an .nvsx edit on disk reaches the index, and a deleted file leaves no mark"
    run: [cargo, test, --test, progress]
    tests: [a_watch_that_cannot_be_set_is_logged_once_and_stamps_are_checked, a_renamed_folder_reaches_the_index, an_nvsx_edit_on_disk_reaches_the_index, a_deleted_file_leaves_no_mark, an_index_file_with_a_hostile_count_reserves_no_more_than_it_holds]
    timeout: 1800
  - id: writes
    stage: 3
    name: "a refactoring that cannot write one file leaves every file whole, keeps a file's permissions, and changes nothing when it would touch a fetched package"
    run: [cargo, test, --test, code]
    tests: [a_refactoring_that_cannot_write_a_file_leaves_it_whole, a_refactoring_keeps_a_files_permissions, a_refactoring_that_touches_a_fetched_package_changes_nothing]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, editor-server-hardening]
    timeout: 900
---

# the language server and the editor extension hold on bad input, a busy child and a failed watch

## Why

0.0.7 split `nvs lsp` into a front and an analysis child the front replaces
(`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`), gave the server its own file watcher and
added the refactoring commands of `nvs code`. The review ran one finding and read the rest.

**Run.** `printf 'Content-Length: 99999999999999\r\n\r\n' | nvs lsp` ends with "memory allocation of
99999999999999 bytes failed" and exit status 127. The front reads the length and allocates a buffer of
that size (`read`, `crates/nvs-lsp/src/front/wire.rs:35`, the allocation at `:70`).

**Read, in the front** (`crates/nvs-lsp/src/front.rs`):

- `replace` (`:629`) closes the child's input and does nothing else. The timer that ends a child which
  does not end (`KILL_AFTER`, `:81`) runs only in `wait_child` (`:639`). A child that hangs while it is
  being replaced is never ended. The rule says the closed pipe covers every case
  (`docs/rules/ide/the-analysis-runs-in-a-child-the-front-replaces.md:161`).
- The child is started from `current_exe()` (`:282`). After an update replaced the binary, the front
  and the child are two builds that speak to each other, and nothing checks it. A start that fails in
  `start_next` (`:658`) returns its error, and the front ends.
- While the front is `Stopped` (`:192`), every edit starts a child (`:415`). A child that crashes at
  every start is started once per key press.
- A planned replace (`replace_when_quiet`, `:617`) waits for `in_flight` to be empty and does not read
  `asked` (`:206`), the requests the child sent to the editor.
- `folders` in the mirror (`crates/nvs-lsp/src/front/mirror.rs:53`) grows by one entry per folder
  notification (`:209`) and never shrinks.

**Read, in the watcher and the index:**

- A watch that cannot be set returns `None` with no message (`crates/nvs-lsp/src/watcher.rs:81`). The
  server then never sees a change on disk, and nothing tells the user.
- `watched` (`watcher.rs:181`) matches `.nvs`, `package.toml`, `nvs.toml` and the completion data. An
  event for a folder matches nothing, so a renamed or moved folder is not seen. The index also reads
  `.nvsx` files and included settings (`crates/nvs-lsp/src/disk_index.rs:26`), and neither is watched.
- `changes.contains` (`watcher.rs:136`) is a linear search per event of a burst.
- The index reader checks a stored count against the bytes left (`count`, `disk_index.rs:719`) and
  then reserves `count` items (`:321`). An item is larger than one byte, so a hostile file makes the
  reader reserve many times the file's size.
- A mark for a file that was deleted is never removed (`marks`, `crates/nvs-lsp/src/graph.rs:134`,
  `mark` at `:277`).

**Read, in `nvs code` and the extension:**

- A refactoring writes each file with `fs::write` (`committed`, `crates/nvs-cli/src/code.rs:2669`, the
  write at `:2725`), which empties the file first. A full disk or a stopped process leaves a file cut
  off. `inside` (`code.rs:2629`) accepts a path under `vendor/`, so a rename can edit a fetched
  package.
- `nvs.path` has the scope `machine-overridable` (`editors/vscode/package.json:134`), and the
  extension declares nothing about untrusted workspaces. A workspace's own settings can name the
  binary the extension starts when the folder is opened.
- A failed `nvs/redactions` request keeps the last answer (`editors/vscode/src/redactions.ts:263`), so
  a secret typed after the failure is shown.

## Standing decisions

The rule's Declined list is read before stage 1 starts
(`docs/rules/ide/the-analysis-runs-in-a-child-the-front-replaces.md:149`). It declines hang detection,
a Windows Job Object and a parent-death signal. Nothing below builds one of them.

**A message has a cap.** The front refuses a `Content-Length` over 256 MiB. It writes one line to its
error output and ends with a failure status. Below the cap it reads in steps of at most 1 MiB and
grows the buffer as bytes arrive, so a peer that names a large length and sends nothing costs no
memory. The cost is nothing for a real message, which arrives whole.

**The deadline starts when the input closes.** `replace` records when it closed the child's input,
and the front's loop ends a child that is still running `KILL_AFTER` later. This is not hang
detection: the front does not judge a working child, it ends one it already told to end. The rule's
sentence at `:161` is corrected to say what the closed pipe covers and what the deadline covers.

**A child that cannot start stops the front, and the front stays up.** A failed start is reported to
the editor with `window/showMessage` and leaves the state `Stopped`. The child's first message
carries its build stamp, and the front compares it with its own. On a mismatch the front tells the
editor that `nvs` was updated and asks for a restart of the language server, and starts no further
child. It does not try to speak to the other build.

**One start per crash window.** While `Stopped` after a crash, an edit starts a child only when the
crash window the front already keeps for its crash limit has room. Otherwise the edit is kept for the
next start, as it is today.

**A planned replace waits for `asked` too.** `replace_when_quiet` requires `in_flight` and `asked` to
be empty.

**The mirror keeps the current folders.** A folders notification applies its added and removed lists
to a set.

**A failed watch is said once and replaced by a check.** The server logs one `window/logMessage` with
the reason and the folder. It then compares the stamps of the index inputs at the long idle and before
a refactoring, which is the check a start already makes. The cost is that pass, at the long idle
only, and only where the watch failed.

**A folder event checks the stamps under it.** An event for a path that is a folder, or that no
longer exists and has no extension, re-checks the stamps of every index input under that path. The
watcher's globs gain `.nvsx` and every included settings file `tree_cache::inputs` names. The dedupe
of a burst is a set.

**The reader reserves what the file can hold.** `count` divides the bytes left by the smallest
encoded size of the item it is about to read. Each call names that size.

**A delete clears the mark.** A delete event removes the file's mark (`unmark`, `graph.rs:296`).

**`missed` and `extend` get a test first.** `missed` (`crates/nvs-lsp/src/file_key.rs:358`) records
the names a file looked up and did not find. The review could not tell whether a member that an
`extend` block adds in another file re-checks a file that missed it. The item writes that test. It
changes code only if the test is red.

**A refactoring writes a temporary file and renames it.** `committed` writes each changed file to a
temporary file in the same folder, copies the permissions of the file it replaces, and renames it
over that file. It writes every temporary file before the first rename. If one cannot be written, it
deletes them all, changes nothing and names the file. No journal is kept: two files of one
refactoring can still differ in time by one rename, and the check before the write
(`rule:ide/a-refactoring-checks-its-edit-before-it-writes`) already makes each state a program that
compiles on its own terms or not at all. A refactoring whose edit would change a file of a fetched
package changes nothing and names that file. The code action in the editor follows the same rule.

**The extension does not run in an untrusted workspace.** `package.json` declares
`"capabilities": { "untrustedWorkspaces": { "supported": false } }`. VS Code then asks before it
starts the extension in a folder the user has not trusted, which is the question a workspace-chosen
binary deserves. `nvs.path` keeps its scope, so a trusted workspace can still pin its own `nvs`. The
status item shows the path and the build of the binary that is running.

**A failed redaction request is asked again.** After a failure the extension asks once more. If that
fails too, the status item says that secrets in this document are not hidden, so the user knows
before they share their screen. A request in `inflight.ts` that has no answer after 10 s releases its key
(`editors/vscode/src/inflight.ts:41`).

**Website.** `website/src/data/changes.json` entries of kind `fixed` for `tools:editor/nvs-lsp` (a
replaced binary, a failed watch, a renamed folder), for `nvs code` (a file is never left cut off, a
fetched package is never edited) and of kind `changed` for the VS Code extension (it asks before it
runs in an untrusted folder).

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** The three stages own disjoint files: the front, the watcher with the index and graph, and
`code.rs` with the extension. Stages 2 and 3 may each run as a side goal while stage 1 runs on the
chain. Stage 3's extension work ends with `bun nv vsix`.

## Stages

### 1. the front bounds a message, ends a child that does not end, and survives a child that cannot start

- [x] `crates/nvs-cli/tests/lsp_front.rs:88`: the seven tests of the check `front`. The child they
  need is the test hook the replace tests already use (`crates/nvs-cli/tests/lsp_replace.rs:193`): one
  that ignores its closed input, one that exits at start, one that reports another build stamp.
- [x] `crates/nvs-lsp/src/front/wire.rs:35`: the cap and the stepped read.
- [x] `crates/nvs-lsp/src/front.rs:629`: the deadline of § *The deadline starts when the input
  closes*. `docs/rules/ide/the-analysis-runs-in-a-child-the-front-replaces.md:161`: the corrected
  sentence.
- [x] `crates/nvs-lsp/src/front.rs:658` and `:282`: the failed start and the build stamp.
- [x] `crates/nvs-lsp/src/front.rs:415` and `:617`: one start per crash window, and the wait for
  `asked`.
- [x] `crates/nvs-lsp/src/front/mirror.rs:209`: the set of folders.

### 2. the watcher reports a failed watch and sees every index input, and the graph forgets a deleted file

- [x] `crates/nvs-lsp/tests/progress.rs:140`: the five tests of the check `watch`, beside the existing
  watcher test. Each waits on a message the server sends. A change to the watcher runs its tests with
  `bun nv linux-test` too.
  - [x] `a_watch_that_cannot_be_set_is_logged_once_and_stamps_are_checked`, green
  - [x] `a_deleted_file_leaves_no_mark`, green
  - [x] `an_index_file_with_a_hostile_count_reserves_no_more_than_it_holds`, green, and red on the
    old bound (145 MB for a 256 KiB file)
  - [x] `a_renamed_folder_reaches_the_index`, green, and red before `SymbolIndex::enter`
  - [x] `an_nvsx_edit_on_disk_reaches_the_index`, green, and red with `changed_inputs` turned off
  - [x] `bun nv linux-test` over `progress` and the watcher's unit tests, green
- [x] `crates/nvs-lsp/src/watcher.rs:81`: the logged failure and the stamp check at the long idle and
  before a refactoring. `rule:ide/one-change-graph-answers-every-caller`.
- [x] `crates/nvs-lsp/src/watcher.rs:181` and `:136`: the folder event, the wider globs and the set.
- [x] `crates/nvs-lsp/src/disk_index.rs:719`: `count` takes the smallest item size.
  `rule:ide/the-index-is-incremental-and-persistent`.
- [x] `crates/nvs-lsp/src/graph.rs:277`: a delete clears the mark.
- [x] `crates/nvs-lsp/src/file_key.rs:358`: the test of § *`missed` and `extend` get a test first*,
  and the fix only if it is red.
  - [x] `an_extend_block_in_another_file_reaches_the_file_that_calls_its_method` in
    `crates/nvs-lsp/tests/graph.rs`, red and `#[ignore]`d
  - [x] an `extend` block writes surface rows (`crates/nvs-lsp/src/surface.rs:564` `file_scope`)
  - [x] the `#[ignore]` is removed and the test is green, and `tests/graph.rs` is green

### 3. a refactoring writes each file whole or not at all, and the extension runs no binary a workspace chose

- [x] `crates/nvs-cli/tests/code.rs:597`: the three tests of the check `writes`. The first uses the
  debug-only hook at `code.rs:2680` to fail one write.
  - [x] the three tests, after `code_rename_refuses_a_file_that_changed_after_it_was_read`
  - [x] the hook `NVS_TEST_CODE_FAIL_WRITE` writes half the text, then fails
  - [x] all three green, run once by name
- [x] `crates/nvs-cli/src/code.rs:2669`: temporary files and renames. `crates/nvs-cli/src/code.rs:2629`:
  a fetched package's file is refused. `rule:ide/a-refactoring-checks-its-edit-before-it-writes`.
  - [x] `staged`, `stage` and `discard` in `code.rs`, used by `committed`
  - [x] `nvs_lsp::refactor::fetched` and `fetched_refusal`, called by `committed` and by the
    server's rename and `executeCommand` (`server.rs` `fetched_refusal`)
  - [x] the rule fragment says both, with their costs
- [x] `editors/vscode/package.json:134`: the `capabilities` block. `editors/vscode/src/extension.ts:396`:
  the status item shows the path and the build.
  - [x] `capabilities.untrustedWorkspaces.supported: false` with its description
  - [x] the status item names the build time of the file itself too, not only of a copy
- [x] `editors/vscode/src/redactions.ts:263` and `editors/vscode/src/inflight.ts:41`: the second ask
  and the released key.
  - [x] `ask` asks once more, then the status item warns (`install`'s `warn`)
  - [x] `OneInFlight` releases a key after `RELEASE_AFTER_MS`, with an injectable `Wait`
  - [x] the headless test `release the document when a request has no answer in time`, green
- [x] `docs/rules/ide/the-extension-runs-a-copy-of-the-binary.md:1`: the rule says the extension does
  not start in an untrusted workspace, and why `nvs.path` keeps its scope.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*. The pages of the language server,
  the VS Code extension and `nvs code` are reread and stamped with `bun nv site --stamp`.
  `rule:testing/every-change-reaches-the-website`. `bun nv vsix` once.
  - [x] six entries, each of one to three sentences; `site --check changes` green
  - [x] `tools/cli/index.mdx`, `tools/editor/index.mdx` and both `about.md` say what changed
  - [x] the eight stale keys stamped; `site --check stale` green
  - [x] `bun nv vsix` built `editors/vscode/nvs.vsix`

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done. Their checks `front`, `watch` and `writes` are green; `writes` ran
once, by name. The rule fragments say what each built.

Stage 3 built `committed`'s temporary files (`crates/nvs-cli/src/code.rs:2834` `staged`) and the
fetched-package refusal, which `nvs code` and the server's rename and `executeCommand` share
(`crates/nvs-lsp/src/refactor.rs:120` `fetched`, `crates/nvs-lsp/src/server.rs:2826`). A fetched
package is a file under a `vendor` folder whose parent has an `nvs.toml`. The extension declares
`untrustedWorkspaces.supported: false`, asks a failed redaction request once more
(`editors/vscode/src/redactions.ts:264`), and releases a key after `RELEASE_AFTER_MS`
(`editors/vscode/src/inflight.ts:25`). The six `changes.json` entries are in, the eight stale texts
are stamped, and `nvs.vsix` is built.

This session also fixed the nightly sweep's reds. serde 1.0.230 replaces the yanked 1.0.229. The
`ext templates` leg unpacks wit-bindgen's zip with `Expand-Archive`. The example
`Queue-AttemptError/message/03` cuts at U+FFFD, because a stored error has no line break. The value
index test runs 500 rounds under Miri.

### Next

Stage 4, the gate. This goal is not the chain's full gate unless the pack says so. Then it closes with
the build, clippy, its tests by name and `bun nv close --goal editor-server-hardening`.

1. `bun nv site --check review` is red on six texts: the example `03-a-short-note-for-the-team.nvs`,
   both `about.md`, `website/src/content/docs/tools/cli/index.mdx`,
   `website/src/content/docs/tools/editor/index.mdx` and `website/src/data/changes.json`. Do the
   newcomer review ([prose.md](../agent/prose.md) § *A newcomer reads it*), then
   `bun nv site --review --stamp <path>` for each.
2. `bun nv close --goal editor-server-hardening`, and fix each red it names.
3. Move each decision only this file's prose holds into a rule or module doc, then delete the goal
   file.

Expected red: none. The nightly jobs `supply chain`, `proofs`, `ext templates` and `miri units` should
be green on the next run.

### Backlog

- The warm start trusts a file whose size and modification time match the stored ones
  (`freshness`, `crates/nvs-lsp/src/index.rs:4045`). A tool that rewrites a file with the same size
  inside one tick of the file system's clock is not seen. A content hash at the long idle would close
  it.
- A client that registers watchers (VS Code) is not asked to watch an included settings file whose
  name is not `nvs.toml`. Registering each input path as its own glob, again when the inputs move,
  would close it.
- An event for a folder whose name has a dot, such as `v1.2`, is not taken as a folder.
- `"supported": "limited"` with `nvs.path` in `restrictedConfigurations` would let the extension run
  in an untrusted folder with the user's own binary. It needs an attack first that shows the server
  is safe on a hostile workspace's `nvs.toml` and `package.toml`.
