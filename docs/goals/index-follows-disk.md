---
looper: 1
title: the index follows every change on disk and re-checks only what a change reaches
summary: "Reached when the language server watches every .nvs file, a close or a change on disk to a closed file whose text the index already holds checks nothing, a changed one queues only its own entry and the entries its changed rows reach, changes that arrive during a run are joined and keep the in-flight results whose reads did not move, counted tests pin each case, the badges and the dimming send only what changed, and the index work line names the run's duration."
context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/tests/incremental.rs, docs/rules/ide/the-index-is-incremental-and-persistent.md]
stages:
  - id: 1
    title: "the counted tests of a close, a change on disk and a burst exist and fail on today's code"
    status: open
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/tests/progress.rs, tools/nv/cmd/lsp-start.ts]
  - id: 2
    title: "a close or a change on disk to a closed file does only what its diff reaches"
    status: open
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/tests/progress.rs, crates/nvs-lsp/tests/completion_files.rs, docs/rules/ide/a-file-shows-what-it-declares.md]
  - id: 3
    title: "changes that arrive during a run are joined, and in-flight results whose reads did not move are kept"
    status: open
    context: [crates/nvs-lsp/src/progress.rs, docs/rules/ide/the-server-is-synchronous.md]
  - id: 4
    title: "the badges and the dimming send only what changed, and the work line names the run's duration"
    status: open
    context: [editors/vscode/src/badges.ts, editors/vscode/src/kinds.ts, editors/vscode/test/client/kinds.test.ts, crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/progress.rs, crates/nvs-lsp/tests/publish.rs, crates/nvs-lsp/tests/progress.rs]
  - id: 5
    title: "the rules, the feature proofs and the website"
    status: open
    context: [docs/examples/tools/editor/nvs-lsp/about.md, docs/examples/tools/editor/the-vs-code-extension/about.md, website/src/content/docs/tools/editor/index.mdx, website/src/data/changes.json]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: disk-changes
    stage: 2
    name: "a close or a change on disk to a closed file checks nothing when its text is unchanged, and only what its changed rows reach otherwise"
    run: [cargo, test, --test, incremental]
    tests: [an_unchanged_close_parses_and_checks_nothing, a_body_edit_on_disk_to_a_closed_file_queues_its_own_entry_alone, a_surface_edit_on_disk_to_a_closed_file_queues_only_the_entries_it_reaches]
    timeout: 1800
  - id: watched
    stage: 2
    name: "the server watches every .nvs file, and a surface edit on disk to a closed file reaches workspace/symbol"
    run: [cargo, test, --test, progress]
    tests: [a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher]
    timeout: 1800
  - id: burst
    stage: 3
    name: "changes that arrive during a run check no more than the same changes settled one by one"
    run: [cargo, test, --test, incremental]
    tests: [changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one, an_in_flight_entry_whose_reads_did_not_move_is_kept]
    timeout: 1800
  - id: dimming
    stage: 4
    name: "a settle republishes only the open documents whose diagnostics changed"
    run: [cargo, test, --test, publish]
    tests: [a_settle_republishes_only_the_open_documents_whose_diagnostics_changed]
    timeout: 1800
  - id: duration
    stage: 4
    name: "the index work line names the run's duration after its counts"
    run: [cargo, test, --test, progress]
    tests: [the_index_work_line_names_the_runs_duration_after_its_counts]
    timeout: 1800
  - id: proofs
    stage: 5
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, index-follows-disk]
    timeout: 600
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, index-follows-disk]
    timeout: 900
---

# the index follows every change on disk and re-checks only what a change reaches

## Why

`rule:ide/the-index-is-incremental-and-persistent` says a keystroke checks the file and the files that can
see what it changed, and no others. A body-only edit reaches no other file. Today a closed file changed on
disk is diffed against its kept rows only at a start's load. Every other way a file changes outside the
editor costs far more, or reaches the index not at all.

Measured with the release `nvs.exe` on the 972-file tree that `bun nv lsp-start --copies 12` writes: 12
programs, each reading every file under `src/` through `Core\Router::dispatch`. The counts are the
`index work:` deltas.

- **The server never watches `.nvs` files.** `watch_completion_files`
  (`crates/nvs-lsp/src/server.rs:3738`) registers only the completion files and the manifests, and the
  handling at `server.rs:557` reads only those. The extension sets no `fileEvents`. So an edit on disk to a
  file that is not open reaches the index only at the next start: git, an agent and `nvs code rename` all
  edit that way. After 10 surface edits on disk, `workspace/symbol` found 0 of the 10 new methods.
- **A `didClose` re-checks every reader of the file whole, even when nothing changed.** `apply`
  (`server.rs:588`) makes it a change of the path. In `SymbolIndex::refresh` the file is not open, so
  `reindexed` is false (`crates/nvs-lsp/src/index.rs:1005`) and every reader goes to `queue_whole`
  (`index.rs:1018`). The rows diff and `reached_entries` (`index.rs:1047`, `index.rs:1597`) run only for an
  open document. Closing 1 unchanged file checked 973 files. Closing 10 checked 982.
- **Open, edit, save and close of 10 files**, which is what an agent or a workspace edit does, parsed 150
  and checked 982 in one burst. With the 10 spaced 1 s apart it checked 1809, and 4 s apart 1879. Three
  closes 9 s apart checked 972 + 972 + 971.
- **A change that arrives during a run throws away the in-flight results**, sends them again and counts
  them (`index.rs:1444`). A close after a run ended starts a new whole-tree run (`progress.rs:154`). A
  large project of many files saw bursts of several times its file count, and over a working day a total
  of many times its file count.
- **The editor redraws more than changed.** `refresh` in `editors/vscode/src/badges.ts:76` starts from no
  badges after a server start, a restart or a failed answer (`badges.ts:81`), so its first answer fires
  every badged file as one change event: 960 here, and over 1000 on a large project, which the editor
  caps. A restart fires it twice. `republish_dimming` (`server.rs:904`) sends one `publishDiagnostics` per
  open document at every settle, unchanged ones included.
- **The `index work:` line has no duration.** The `Run` struct (`crates/nvs-lsp/src/progress.rs:77`) keeps
  no start instant, so the end line (`progress.rs:184`) cannot say how long a run took.

## Standing decisions

The user's call: the goal sits fourth on the chain, after `lsp-warm-start` and before `rename-in-seconds`.

The session's calls, unconfirmed by the user, each with its fallback:

- **The server watches `**/*.nvs` itself.** `watch_completion_files` (`server.rs:3738`) adds the glob to
  the registration it already sends, so every client gets it and the extension stays thin
  (`rule:ide/one-server-two-thin-clients`). The function is renamed to say it watches more than completion
  files. A watched `.nvs` change of a file that is open is ignored, since its buffer is the truth.
  Fallback: if a client does not support dynamic registration, nothing changes for it, as today.
- **A close, or a watched change of a closed file, is one path.** It reads the file's text from disk and
  hashes it. When the hash equals the indexed `content` (`index.rs:457`), it does nothing: no queue, no
  run, no progress. Otherwise it takes the file's rows from the new text (`crate::surface::rows_of_source`)
  and diffs them against the kept rows. It queues the file's own entry, and the entries `reached_entries`
  names, exactly as `loaded` does at a start (`index.rs:836` and `index.rs:858`). A created file queues its
  readers as a refresh does today, and a deleted one queues its readers as `loaded`'s `gone` does. A
  file no analysis has parsed yet queues every reader, as the rule says today. Fallback: a file whose
  rows cannot be taken (it does not parse) queues every reader whole, as today.
- **Changes during a run are joined, not restarted.** A change marks `changed` (`index.rs:1444`) only when
  its text hash moved. An in-flight entry's results are thrown away only when the entry is the changed
  file's own entry or one the change reaches. Every other in-flight result is kept and counted once. The
  run that is going takes the newly queued entries, and no new run starts while one is going
  (`progress.rs:154`). Fallback: an in-flight entry that read a changed file is sent again, but its
  first results are not counted twice.
- **The tests count, never time** (`rule:testing/perf-two-mechanisms`, `rule:programs/less-work-is-taken`).
  The index tests run on the tree `crates/nvs-lsp/tests/incremental.rs:82` (`tree`) generates, with
  several programs over one library, under neutral names. "Spaced" and "burst" are made with events in an
  order, never with a wait: a burst refreshes every change before the queue is settled, and spaced settles
  after each change.
- **The badge redraw fires `undefined` when the change set is large.** A pure function in
  `editors/vscode/src/kinds.ts` decides it: when the client knew no badges before, or more than 100 files
  changed, `refresh` fires `undefined`, which tells the editor to ask again for every file it shows.
  Otherwise it fires the list, as today. Fallback: the bound moves, but a first answer always fires
  `undefined`.
- **The dimming republishes only what changed.** The server keeps, per open document, a hash of the last
  diagnostics it sent, and `republish_dimming` sends only where the hash differs. A close forgets the
  document's hash. Memory: one hash per open document, for as long as it is open.
- **The duration is a note, not a figure.** `Run` gains its start `Instant`. The end line keeps its counts
  in the same order and adds `; took <n> ms` after them, so `tools/nv/cmd/lsp-start.ts:247`'s reading of
  `checked=` still works. No test compares the duration's value, only that it is there.

**What stops it.** One attempt per item and two sessions per stage. If stage 2 or stage 3 cannot make its
tests pass in two sessions, the tests stay ignored, the findings go to `### State`, and the session ends
`BLOCKED <the stage> not landed in two sessions`. An item that cannot land in one attempt goes to
`### Backlog` with what blocked it.

**Lanes.** The goal runs after `lsp-warm-start`, which writes `crates/nvs-lsp/src/index.rs` and
`crates/nvs-lsp/src/server.rs` too. The gate for stage 1 is that `docs/goals/lsp-warm-start.md` no longer
exists. Stages 1 to 3 share `index.rs` and run in order. Stage 4's editor half
(`editors/vscode/src/badges.ts`, `kinds.ts`) shares no file with stages 1 to 3 and could run as a side goal.
`rename-in-seconds` comes next and writes `crates/nvs-lsp/src/refactor.rs` and
`crates/nvs-cli/src/code.rs`, which this goal does not touch.

**Website.** Three `fixed` entries: `nvs lsp` follows files changed on disk, a closed file costs only
what it changed, and the VS Code extension redraws file badges at once. They go in stage 5.

## Stages

### 1. the counted tests of a close, a change on disk and a burst exist and fail on today's code

Gate: `docs/goals/lsp-warm-start.md` no longer exists.

**Split:** none. The tests share `crates/nvs-lsp/tests/incremental.rs` and its tree.

- [ ] Reproduce once: `bun nv lsp-start --copies 12` with 10 closes, and read the `index work:` lines.
  `bun nv relink --build` first if the release binary is older than `crates/`. The figures go in the
  commit body. `rule:ide/the-index-is-incremental-and-persistent`
- [ ] `crates/nvs-lsp/tests/incremental.rs:528`: `an_unchanged_close_parses_and_checks_nothing`,
  `a_body_edit_on_disk_to_a_closed_file_queues_its_own_entry_alone` and
  `a_surface_edit_on_disk_to_a_closed_file_queues_only_the_entries_it_reaches`. Each opens a library file,
  settles, closes it (after a write to disk for the second and third) and asserts the queued entries and
  the `Work` counts once the queue settles. The first asserts `parsed == 0` and `checked == 0`. Each
  carries `#[ignore = "fails until index-follows-disk stage 2"]`.
- [ ] `crates/nvs-lsp/tests/incremental.rs:578`:
  `changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one` and
  `an_in_flight_entry_whose_reads_did_not_move_is_kept`, as § *Standing decisions* says burst and spaced
  are made. Each carries `#[ignore = "fails until index-follows-disk stage 3"]`.
- [ ] `crates/nvs-lsp/tests/progress.rs:122`: `a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher`.
  It writes a new method to a closed file, sends `workspace/didChangeWatchedFiles`, and asserts
  `workspace/symbol` finds the method. `#[ignore = "fails until index-follows-disk stage 2"]`.
- [ ] `cargo test --test incremental -- --ignored` and `cargo test --test progress -- --ignored
  a_surface_edit` run once and show every new test fails.

### 2. a close or a change on disk to a closed file does only what its diff reaches

- [ ] `crates/nvs-lsp/src/server.rs:3738`: the registration adds `**/*.nvs`, and the function is renamed.
  `crates/nvs-lsp/tests/completion_files.rs:768` asserts the glob is among the watchers.
  `rule:ide/one-server-two-thin-clients`
- [ ] `crates/nvs-lsp/src/server.rs:557`: a watched `.nvs` event of a closed file goes to the index's
  disk path, and an open file's is ignored.
- [ ] `crates/nvs-lsp/src/index.rs:1018`: a close or a watched change of a closed file takes the path
  § *Standing decisions* says: nothing when the hash is equal, and otherwise its own entry and the reached
  entries. The diff shares its code with `loaded` (`index.rs:836`) rather than copying it.
- [ ] `crates/nvs-lsp/src/server.rs:588`: a `didClose` takes the same path.
- [ ] The four tests of stage 1 lose their `#[ignore]` and pass, run once by name.

### 3. changes that arrive during a run are joined, and in-flight results whose reads did not move are kept

- [ ] `crates/nvs-lsp/src/index.rs:1444`: an in-flight result is thrown away only where its entry is the
  changed file's own or one the change reaches, and its work is counted once.
- [ ] `crates/nvs-lsp/src/index.rs:984`: `refresh` marks `changed` only when the text hash moved.
- [ ] `crates/nvs-lsp/src/progress.rs:154`: a change during a run joins it, and a change that queues
  nothing starts no run.
- [ ] Stage 1's two burst tests lose their `#[ignore]` and pass, run once by name.
- [ ] `bun nv lsp-start --copies 12` with the 10 closes of stage 1, burst and spaced. The figures go in
  the commit body and in `docs/rules/ide/the-server-is-synchronous.md:41`.

### 4. the badges and the dimming send only what changed, and the work line names the run's duration

**Split:** the editor half (`badges.ts`, `kinds.ts`, `kinds.test.ts`) goes to one writing subagent; the
session writes the server half. Their files are disjoint.

- [ ] `editors/vscode/src/kinds.ts:85`: a pure function says when a redraw fires `undefined`, as
  § *Standing decisions* says. `editors/vscode/test/client/kinds.test.ts:90` tests it.
  `editors/vscode/src/badges.ts:105` calls it.
- [ ] `crates/nvs-lsp/src/server.rs:904`: `republish_dimming` sends only where the diagnostics' hash moved.
  `crates/nvs-lsp/tests/publish.rs:159`: `a_settle_republishes_only_the_open_documents_whose_diagnostics_changed`,
  run once by name.
- [ ] `crates/nvs-lsp/src/progress.rs:77`: `Run` keeps its start, and `progress.rs:203` adds `; took <n>
  ms` after the counts. `crates/nvs-lsp/tests/progress.rs:317`:
  `the_index_work_line_names_the_runs_duration_after_its_counts`, run once by name.
- [ ] `tools/nv/cmd/lsp-start.ts:247` still reads the counts from the new line.

### 5. the rules, the feature proofs and the website

- [ ] `docs/rules/ide/the-index-is-incremental-and-persistent.md:78`: a closed file changed on disk, by a
  close or by the watcher, is diffed against its kept rows at any time, and a change during a run joins it.
- [ ] `docs/rules/ide/a-file-shows-what-it-declares.md:43`: the server watches `.nvs` files, so a file
  changed outside the editor shows its new kind once the watcher reports it. The redraw rule of stage 4
  is stated.
- [ ] `docs/examples/tools/editor/nvs-lsp/about.md:1` and
  `docs/examples/tools/editor/the-vs-code-extension/about.md:1` are reread and say what changed, written
  to AGENTS.md § *Text an end user reads*.
- [ ] `website/src/content/docs/tools/editor/index.mdx:1` is reread and stamped (`bun nv site --stamp`).
- [ ] `website/src/data/changes.json:1`: three `fixed` entries, for `nvs lsp` (files changed on disk),
  `nvs lsp` (a closed file costs what it changed) and the VS Code extension (badges). Then `bun nv site
  --check stale`, `changes` and `review` green.
- [ ] `bun nv proofs --owed --goal index-follows-disk` names nothing.

### 6. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Nothing is built. § *Why*'s figures are from the release `nvs.exe` on Windows, on the tree `bun nv
lsp-start --copies 12` writes. The goal waits for `lsp-warm-start`.

### Next

Stage 1, `crates/nvs-lsp/tests/incremental.rs` and `crates/nvs-lsp/tests/progress.rs`, once
`docs/goals/lsp-warm-start.md` no longer exists: reproduce once, then write the six counted tests,
ignored, and see each fail. `rule:ide/the-index-is-incremental-and-persistent`

- [ ] `crates/nvs-lsp/tests/incremental.rs:528`: the three tests of a close and a change on disk.
- [ ] `crates/nvs-lsp/tests/incremental.rs:578`: the two burst tests.
- [ ] `crates/nvs-lsp/tests/progress.rs:122`: the watcher test.

### Backlog
