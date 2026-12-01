---
looper: 1
title: "every caller asks one change graph, and a change costs what it reaches"
summary: "Reached when a rename refuses a file that changed after its analysis read it; nvs code names every file it warns has errors and flags only what nvs check reports; one change graph in crates/nvs-lsp/src/graph.rs owns every parse, surface row, per-file check output and whole-program table, records what each result read by hash, marks a changed file and nothing else, and revalidates recorded reads on request with early cutoff on surface rows; the editor's open, edit, close, disk change, start and bursts, nvs code, nvs check and nvs serve's reload all ask it, and their own invalidation paths are deleted; counted tests pin every way a change arrives at each changed file once plus the files whose read rows moved; the memory per file is stated, a warm start peaks no higher than a cold one, and the badges and the dimming send only what changed."
context: [crates/nvs-lsp/src/session.rs, crates/nvs-lsp/src/file_key.rs, crates/nvs-lsp/src/parse_cache.rs, crates/nvs-lsp/src/surface.rs, docs/rules/ide/the-index-is-incremental-and-persistent.md]
stages:
  - id: 1
    title: "a rename refuses a file that changed after its analysis read it, and nvs code names the files with errors"
    status: done
    context: [crates/nvs-cli/src/code.rs, crates/nvs-lsp/src/refactor.rs, docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md, docs/rules/ide/an-autoloaded-file-borrows-its-programs-map.md, crates/nvs-lsp/tests/index.rs]
  - id: 2
    title: "the change graph is written as a rule, with what it declines"
    status: done
    context: [docs/rules/ide/the-server-is-synchronous.md, docs/rules/config/opcache-revalidation-is-system-class.md, docs/rules/tooling/nvs-code-answers-about-the-project.md, crates/nvs-types/src/partial.rs]
  - id: 3
    title: "the counted tests of every way a change arrives exist and fail on today's code"
    status: done
    context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/src/server.rs, crates/nvs-lsp/tests/incremental.rs, crates/nvs-lsp/tests/progress.rs, crates/nvs-lsp/tests/refactor.rs, crates/nvs-cli/tests/incremental_reload.rs, tools/nv/cmd/lsp-start.ts]
  - id: 4
    title: "the graph owns parses, rows and check outputs, and revalidates recorded reads"
    status: done
    context: [crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/workers.rs, crates/nvs-types/src/partial.rs]
  - id: 5
    title: "signatures and the class graph are folds of per-file parts the graph keeps"
    status: done
    context: [crates/nvs-types/src/check.rs, crates/nvs-types/src/partial.rs]
  - id: 6
    title: "routes, commands, links and the other whole-program tables are folds the graph keeps"
    status: done
    context: [crates/nvs-types/src/check.rs, crates/nvs-types/src/partial.rs, crates/nvs-lsp/src/diagnostics.rs]
  - id: 7
    title: "the editor's open, edit, close, disk change and start ask the graph"
    status: done
    context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/disk_index.rs, crates/nvs-lsp/tests/incremental.rs, crates/nvs-lsp/tests/completion_files.rs, docs/rules/ide/a-file-shows-what-it-declares.md]
  - id: 8
    title: "changes during a run join it, and the index keeps no invalidation of its own"
    status: done
    context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/src/progress.rs, crates/nvs-lsp/src/workers.rs]
  - id: 9
    title: "nvs code and nvs check ask the graph"
    status: done
    context: [crates/nvs-lsp/src/refactor.rs, crates/nvs-cli/src/code.rs, crates/nvs-cli/src/main.rs, crates/nvs-lsp/tests/refactor.rs]
  - id: 10
    title: "nvs serve's reload and nvs test --watch ask the graph"
    status: done
    context: [crates/nvs-cli/src/script.rs, crates/nvs-cli/src/cache/per_file.rs, crates/nvs-cli/tests/incremental_reload.rs, crates/nvs-cli/src/runner.rs]
  - id: 11
    title: "the memory is stated and bounded, and the editor sends only what changed"
    status: done
    context: [crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/progress.rs, crates/nvs-lsp/tests/publish.rs, editors/vscode/src/badges.ts, editors/vscode/src/kinds.ts, editors/vscode/test/client/kinds.test.ts, tools/nv/cmd/lsp-start.ts]
  - id: 12
    title: "the rules, the feature proofs and the website"
    status: done
    context: [docs/examples/tools/editor/nvs-lsp/about.md, docs/examples/tools/editor/the-vs-code-extension/about.md, docs/examples/tools/cli/nvs-code/about.md, docs/examples/tools/cli/nvs-check/about.md, docs/examples/tools/server/nvs-reload/about.md, website/src/content/docs/tools/editor/index.mdx, website/src/content/docs/tools/cli/index.mdx, website/src/data/changes.json]
  - id: 13
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: stale-write
    stage: 1
    name: "a rename refuses a file whose text changed after its analysis read it, names the file and writes nothing"
    run: [cargo, test, --bin, nvs, a_rename_refuses_a_file_that_changed_after_its_analysis_read_it]
    tests: [a_rename_refuses_a_file_that_changed_after_its_analysis_read_it]
    timeout: 1800
  - id: named-errors
    stage: 1
    name: "nvs code's warning names the files with errors, and --json lists every one"
    run: [cargo, test, --bin, nvs, the_error_warning_names_the_files_that_have_errors]
    tests: [the_error_warning_names_the_files_that_have_errors]
    timeout: 1800
  - id: stable-errors
    stage: 1
    name: "the workspace index flags a file with errors only where nvs check reports one, and two loads of an unchanged tree flag the same files"
    run: [cargo, test, --test, index]
    tests: [a_plain_test_file_beside_its_bootstrap_has_no_errors_in_the_workspace_index, two_loads_of_an_unchanged_tree_flag_the_same_files_with_errors]
    timeout: 1800
  - id: graph
    stage: 4
    name: "a change marks its file only, and a request recomputes the changed file and the results whose read rows moved"
    run: [cargo, test, --test, graph]
    tests: [a_change_marks_its_file_and_computes_nothing, an_unchanged_read_keeps_its_result, a_body_edit_recomputes_its_own_file_and_reaches_no_reader, a_surface_edit_recomputes_only_the_files_whose_read_rows_moved, a_row_that_moved_back_keeps_every_reader, a_new_method_reaches_no_reader_of_the_classs_other_members, a_rebuild_of_the_type_table_never_blocks_a_request]
    timeout: 1800
  - id: signatures
    stage: 5
    name: "a body edit collects only its own file's signature part, folds nothing and resolves no class-graph part, and a member edit rebuilds only its own file's part"
    run: [cargo, test, --test, graph]
    tests: [a_body_edit_collects_only_its_own_files_signature_part_and_folds_nothing, a_member_edit_rebuilds_only_its_own_files_signature_part, a_body_edit_resolves_no_class_graph_part]
    timeout: 1800
  - id: tables
    stage: 6
    name: "a body edit folds no whole-program table again, and a route edit folds only the route table"
    run: [cargo, test, --test, graph]
    tests: [a_body_edit_folds_no_whole_program_table, a_route_edit_folds_only_the_route_table]
    timeout: 1800
  - id: editor
    stage: 7
    name: "an unchanged close, a change on disk and a warm start on an unchanged tree do only what their diff reaches"
    run: [cargo, test, --test, incremental]
    tests: [a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work, a_warm_start_parses_each_file_at_most_once, an_unchanged_close_parses_and_checks_nothing, a_body_edit_on_disk_to_a_closed_file_checks_that_file_alone, a_surface_edit_on_disk_to_a_closed_file_checks_only_the_files_it_reaches, every_way_a_change_arrives_checks_each_changed_file_once_and_the_files_whose_read_rows_moved]
    timeout: 1800
  - id: watched
    stage: 7
    name: "the server watches every .nvs file, and a surface edit on disk to a closed file reaches workspace/symbol"
    run: [cargo, test, --test, progress]
    tests: [a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher]
    timeout: 1800
  - id: burst
    stage: 8
    name: "changes that arrive during a run check no more than the same changes settled one by one"
    run: [cargo, test, --test, incremental]
    tests: [changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one, an_in_flight_result_whose_reads_did_not_move_is_kept]
    timeout: 1800
  - id: code
    stage: 9
    name: "a rename checks each file its edit reaches once, before and after, and a list of renames checks no file twice"
    run: [cargo, test, --test, refactor]
    tests: [a_rename_parses_each_file_once_and_checks_only_the_files_its_edit_reaches, a_list_of_renames_checks_each_reached_file_once, a_query_on_an_unchanged_tree_with_an_index_file_checks_nothing, a_query_parses_only_the_files_whose_stamp_or_digest_moved]
    timeout: 1800
  - id: check
    stage: 9
    name: "a whole-tree check of many entries over one library checks each body once"
    run: [cargo, test, --test, graph]
    tests: [a_whole_tree_check_of_many_entries_checks_each_body_once]
    timeout: 1800
  - id: reload
    stage: 10
    name: "a reload of two programs over one library checks each changed library file once, and the server keeps no part of a parse its next reload does not read"
    run: [cargo, test, --test, incremental_reload]
    tests: [two_programs_over_one_library_check_each_changed_library_file_once_per_reload, a_server_keeps_no_trivia_or_syntax_index_of_any_file]
    timeout: 1800
  - id: test-watch
    stage: 10
    name: "nvs test --watch asks the graph, reruns only the tests whose program read a changed file, and a change during a run stops it"
    run: [cargo, test, --test, test_watch]
    tests: [a_watched_run_reruns_only_the_tests_whose_program_read_the_change, a_change_during_a_watched_run_stops_it_and_starts_the_next, a_watched_run_checks_each_changed_file_once]
    timeout: 1800
  - id: memory
    stage: 11
    name: "the session's type interner stays within twice its settled size across many settled edits"
    run: [cargo, test, --test, incremental]
    tests: [the_session_interner_stays_bounded_across_settled_edits]
    timeout: 1800
  - id: steady-edits
    stage: 11
    name: "two hundred public edits grow the language server no more than the bound after the fiftieth"
    run: [bun, nv, lsp-start, --copies, "12", --cold, --edits, "200", --kind, public, --warm, "50", --max-growth, "0.05", --max-rise, "10"]
    timeout: 3600
  - id: dimming
    stage: 11
    name: "a settle republishes only the open documents whose diagnostics changed"
    run: [cargo, test, --test, publish]
    tests: [a_settle_republishes_only_the_open_documents_whose_diagnostics_changed]
    timeout: 1800
  - id: duration
    stage: 11
    name: "the index work line names the run's duration after its counts"
    run: [cargo, test, --test, progress]
    tests: [the_index_work_line_names_the_runs_duration_after_its_counts]
    timeout: 1800
  - id: proofs
    stage: 12
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, one-change-graph]
    timeout: 600
  - id: close
    stage: 13
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, one-change-graph]
    timeout: 900
---

# every caller asks one change graph, and a change costs what it reaches

## Why

Four callers analyse `.nvs` files, and each decides for itself what a change invalidates. The editor's
index re-queues entries by its `reads` edge and by `reached_entries` (`crates/nvs-lsp/src/index.rs:984`,
`index.rs:1597`). `Session::check` cuts off the same thing a second time by `file_key`'s key
(`crates/nvs-lsp/src/session.rs:133`). `nvs code` rebuilds the index from the index file on every call and
then analyses each reader twice (`crates/nvs-lsp/src/refactor.rs:122`). `nvs check` keeps nothing
(`crates/nvs-cli/src/main.rs:1127`). `nvs serve` keeps one `Session` per program
(`crates/nvs-cli/src/script.rs:664`), so a library twelve programs read is checked twelve times. And every
analysis rebuilds the signatures, the class graph and the whole-program tables over every file
(`crates/nvs-types/src/partial.rs:1`), whatever changed.

Measured with the release `nvs.exe` on the 972-file tree of `bun nv lsp-start --copies 12`: 12 programs,
each reading every file under `src/` through a router. The counts are the `index work:` deltas.

- **An unchanged `didClose` checks 973 files.** A closed file is not `reindexed`, so every reader goes to
  `queue_whole` (`index.rs:1005`, `index.rs:1018`). Closing 10 checked 982. Three closes 9 s apart checked
  972 + 972 + 971, each starting a whole-tree run.
- **A change during a run throws away the in-flight results** and sends them again (`index.rs:1444`).
- **No `.nvs` file is watched** (`crates/nvs-lsp/src/server.rs:3738`), so git, an agent and `nvs code`
  edits reach the index only at the next start. After 10 surface edits on disk, `workspace/symbol` found 0
  of the 10 new methods.
- **A start that finds the index file does 15 times a cold start's parses.** On the 486-file tree of
  `--copies 6`: `parsed=7215 checked=481 planned=0`, peak 1905 MB paged, against `parsed=486 checked=486`
  and 511 MB cold. On Linux it peaked at 1994 MB resident against 705 MB.
- **A method rename runs 2 x (programs + changed files) whole-program analyses, one after another**
  (`refactor.rs:122-198`): 50 for one rename and 284 for a list of ten on the 972-file tree. On a large
  router project of about a thousand files a dry run took over nine minutes on one core, at about 2.3 GB.
- **A rename can write at stale offsets.** `snapshot` (`crates/nvs-cli/src/code.rs:687`) reads a file's
  text the first time the write needs it, which can be after the analysis read it. `committed`
  (`code.rs:2554`) compares the disk against that late snapshot, so a file edited during the analysis is
  rewritten at the old positions.
- **The editor redraws more than changed.** `refresh` (`editors/vscode/src/badges.ts:76`) starts from no
  badges after a start or a restart, so its first answer fires every badged file in one event: 960 here,
  over 1000 on a large project, which the editor caps. `republish_dimming` (`server.rs:904`) sends every
  open document at every settle.
- **The live heap per edit is flat.** jemalloc's heap profile over 300 edits stayed at 133-136 MB, so the
  private growth per edit is the allocator keeping freed pages, which `allocator-returns-memory` takes.
  The session's type interner (`session.rs:118`) has a baseline that `settled()` (`session.rs:233`)
  raises after every settle, so its bound is not proven.

The parts already exist. `rows_of_source` (`crates/nvs-lsp/src/surface.rs:264`) is a pure function of one
file's text. `ParseCache` (`crates/nvs-lsp/src/parse_cache.rs:90`) keys a parse by path and text hash.
`CheckCache` (`crates/nvs-types/src/partial.rs:134`) keeps one file's check output, and `file_key`
(`crates/nvs-lsp/src/file_key.rs:73`) keys it by exactly what the file's check read. What is missing is one
owner that every caller asks.

## Standing decisions

**The user's calls.** One mechanism replaces every per-path invalidation in the editor, `nvs code`,
`nvs check` and `nvs serve`'s reload: "solve this once and for all so no matter any project size, the
performance and memory is never an issue again." Its shape, as the user agreed it:

1. A file is parsed and its surface rows are cut on their own, independent of every other file.
2. Every cached result records what it read, by hash.
3. A change marks its file, and nothing is computed eagerly.
4. A request revalidates the recorded reads. An unchanged read keeps the result, and a changed read
   recomputes that result and nothing else.
5. Early cutoff: a changed file's rows are computed first, and a reader is touched only when a row it read
   moved. A body edit never reaches a reader.
6. Every caller asks the same queries: `nvs test --watch` too (the user, 2026-11-30, "do all your
   recommendations"), and the editor's open, edit, close, disk change and start, `nvs code`,
   `nvs check` and serve's reload.

The goal sits third on the chain, right behind `allocator-returns-memory`.

**The session's calls, unconfirmed by the user, each with its fallback:**

- **`allocator-returns-memory` stays its own goal, ahead of this one.** glibc keeps freed memory whatever
  this design does.
- **This goal takes the work of `lsp-warm-start` and `index-follows-disk`, and the rename's speed.** Their
  files are deleted, and their tests and figures are this goal's checks and `## Why`. The rename's
  stale-offset fix is stage 1, because it needs no part of the graph and a wrong write is worse than a slow
  one.
- **The stale-offset fix compares the disk with what the analysis read.** The plan carries, per file it
  rewrites, the content digest the analysis read (the parse's text hash). `committed` hashes each file
  before it writes any, and one mismatch writes nothing and names the file: "`<path>` changed after
  `nvs code` read it. Run the command again." `snapshot` takes the analysis's text, never a later read.
  Fallback: if the analysis's digest is not reachable from the plan, `Project::open` reads every file the
  plan can touch before the analysis starts.
- **`nvs code` names the files it warns about.** Its warning (`crates/nvs-cli/src/code.rs:632`) gives no
  path today, and on one tree its count moved by one between two runs, while `nvs check` on every entry
  and on the test folder reported no error. The warning lists the first five files, sorted, each with its
  first error's code and `path:line`, then "and N more". `--json` of every verb gains `files_with_errors`,
  every file with its first error. A flagged file `nvs check` reports clean is a bug in the index, never
  in the warning. The suspect is a file analysed without the `autoload` map its program lends it
  (`rule:ide/an-autoloaded-file-borrows-its-programs-map`), such as a plain test file beside its bootstrap,
  or a file whose flag depends on which entry or worker part claimed it first
  (`crates/nvs-lsp/src/document.rs:1222`, `crates/nvs-lsp/src/index.rs:2652`). Fallback: if stage 1
  cannot find the cause in its two sessions, the two index tests stay ignored, the naming still lands,
  and the cause goes to `### Backlog`.
- **The graph lives in `crates/nvs-lsp/src/graph.rs`.** `nvs-cli` already depends on `nvs-lsp`, and
  `Session` is already the type serve and `nvs check` share. `Session` becomes the graph's handle, and
  `ParseCache`, `CheckCache` and `Surfaces` become its tables. No new crate.
- **The unit is one file.** The queries are a file's text digest, its parse, its rows, its check output
  and its part of each whole-program table. A result's recorded reads are what `file_key`'s key folds in
  today: its own text, the hash of every row it used, whether each name it missed resolves now, the rows
  of the classes above the classes it declares, and the extension, restriction and configuration hash.
  An entry point stays the unit that groups and publishes diagnostics, never a unit of invalidation.
- **A whole-program table is a fold of per-file parts.** Each file's part of the signatures, the class
  graph, the routes, the commands, the links, `unused_uses` and `copy_warnings` is a query with its own
  recorded reads. A fold runs again only when a part's hash moved, and the fold's result has a hash of its
  own, so a reader of the table is touched only when the table moved. Fallback, per table: a table that
  cannot be a fold in one attempt is rebuilt only when the combined row hash of its program's files moved.
  A body edit moves no row, so it still rebuilds nothing.
- **Revalidation is pulled, never pushed.** A request asks for the results it needs. For each one, the
  graph compares the recorded reads with the current hashes, after computing any marked file's rows
  first. A green read keeps the result. A result whose read moved is computed again, and its own hash
  decides whether its readers are touched. The editor's idle turns are one more request: "the diagnostics
  of every file in the scope", so a workspace scope still settles every file, but each settle checks only
  what moved.
- **No lock, and the threads stay as they are** (`rule:ide/the-server-is-synchronous`). The graph lives
  on its caller's one thread. Workers compute the results it sends them and return them, and the graph
  files them on its thread, as `Shared` and `take_made` do now (`parse_cache.rs:132`, `parse_cache.rs:224`).
  A parse or a check is computed once per settle whatever the number of workers.
- **The index file keeps what it keeps now,** with the recorded reads in place of the `uses` list:
  digests, stamps, rows and each file's reads. Check outputs are not written to disk. Their `SourceId`s and
  `TypeId`s belong to one process, and the index file is untrusted input
  (`rule:ide/the-index-is-incremental-and-persistent`). A warm start revalidates every recorded read
  against the loaded rows and checks only the files whose reads moved. Fallback: none needed, since a
  cold check of a reached file is a few milliseconds.
- **`nvs check` and `nvs serve` never read the index file.** They are the authoritative paths. Each builds
  the graph in its own process, parses each file once on every core, and checks each body once, however
  many entries read it.
- **`nvs code` never talks to a running language server.** A local socket that answers queries about
  the source is a new attack surface. The index file already carries the rows and reads a query needs.
  So one call compares each file's stamp (modification time and size) with the index, hashes only the
  files whose stamp moved, and parses only the files whose digest moved, on every core. Every other
  file's rows come from the index file. A file whose modification time is not older than the index
  file's own write is hashed anyway, because a write in the same clock tick keeps its stamp. Then the call
  revalidates the recorded reads and checks only the files whose reads moved. A call on an unchanged
  tree parses nothing, so its cost is one `stat` per file, not one parse (the user, 2026-11-30: the
  fastest development pace at 1,000 files and more).
- **A rename's check asks the graph twice and pays once per reached file.** "Before" is the graph's
  diagnostics after the call's revalidation, which costs nothing on an unchanged tree. "After" overlays
  the rewrites and checks each rewritten file and each file whose read rows moved, once each, on the
  workers. A list of renames applies every rewrite before one "after" request. The refusal is unchanged:
  the first error whose count per file and code grew
  (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`).
- **Serve keeps one graph per process.** `fronts` (`script.rs:664`) goes, and every program's compile
  asks one graph, so a library many programs read is checked once per reload. A result's key already holds
  the configuration and the extension set, so two programs with different settings never share a result.
  `kept` (`script.rs:653`) stays per program. With `opcache.incremental` false,
  the graph is freed when a compile ends, as `Session` is now
  (`rule:config/opcache-revalidation-is-system-class`).
- **As built (stage 10): the front ends of two programs run one after the other.** A compile borrows
  the one graph for its front end (`Compiler::front_for`), and a second compile of any path waits for
  it; the backends still run at once. Two front ends at once would check a shared file twice and hold
  two copies of its parse. `Fronts::read` keeps the canonical files each path's last compile read, and
  a compile's settle keeps every file another program read (`Looked::others`), so one program's
  compile never frees another's. The interner's baseline is taken again when a settle keeps more files
  than it held at the last baseline (`Graph::settled`), so a second program is not counted as growth;
  edits alone still never move it. Cost: one canonical path per file per program. Fallback: none
  needed; the wait costs latency only on a cold start of many programs at once, off the request path
  of every program already compiled.
- **`kept`'s pieces stay keyed by their function keys, not by the graph's file digests** (stage 10).
  A piece's key already covers everything its code reads, the layouts and callees in other files
  included. A file's text digest does not, so keying by it could place stale code, which is a
  correctness failure the priority ordering never trades for speed. `entry_key` stays as it is. Sharing
  pieces across programs was declined for now: `kept` is replaced whole per program at each compile,
  and a process-wide store would need the same union retention `Fronts::read` does, for code the disk
  cache already shares between programs.
- **The tests count, never time** (`rule:testing/perf-two-mechanisms`, `rule:programs/less-work-is-taken`).
  Every way a change arrives has its count, with one bound: each changed file is parsed once, and checked
  are the changed files and the files whose read rows moved, nothing else. The ways are an open, an edit
  (body, member, surface, comment), a close, a disk change by the watcher, a created and a deleted file, a
  start with the index file, a burst during a run, a rename, a list of renames, a query, `nvs check` and a
  reload. The trees are generated in the tests (`crates/nvs-lsp/tests/incremental.rs:82` `tree`) under
  neutral names. "Spaced" and "burst" are made by the order of events, never with a wait.
- **The equivalence oracle stays the safety net.**
  `a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit`
  (`crates/nvs-lsp/tests/incremental.rs:945`) passes at every stage. A disagreement is a missing read in
  the graph, never a reason to widen a cutoff by hand.
- **The memory is O(project) and stated per file, and the graph keeps only what a later request reads**
  (the user, 2026-11-30, "do all your recommendations"). Every file keeps its compact result: its text
  digest, rows, recorded reads, table parts and diagnostics. Its parse tree and its full check output are
  kept only where a later request reads them: for a document open in the editor, and for a file being
  compiled until its code is emitted. Every other file's tree and check output are freed once its compact
  result exists, and a later need parses and checks that one file again, which costs milliseconds.
  So `nvs serve` and `nvs test --watch` hold compact results for the whole program and full ones for no
  file at rest. The rule and
  `session.rs`'s module doc give the bytes per file, compact and full, measured on the 972-file tree. One graph per process replaces serve's one session per program and
  the editor's two cutoff structures, so the figure falls. A warm start peaks no higher than a cold one.
  A peak is a figure in the commit body and the rule, never a bound in a test. Growth over a long run
  of edits is bounded (the user, 2026-11-30: memory stays steady over long periods): `bun nv lsp-start`
  gains `--warm`, `--max-growth` and `--max-rise` as `bun nv serve-mem` has them, and the check
  `steady-edits` holds two hundred edits flat after the fiftieth. `--max-rise 200` is a ceiling that
  stage 11 lowers to the measured rise plus a quarter, and no session raises it.
  **As measured (stage 11): the check starts `--cold`, and its rise is bounded at 10 MB.** Without
  `--cold` the rise depended on the index file an earlier run left. After a run with edits, the edited
  file's owner loads its graph at the start, and 12 copies rose +40.9 MB on Linux and -41.6 MB on
  Windows. After a run without edits, nothing loads at the start, and the first edits load what a cold
  start holds: 6 copies rose +104 MB on Windows and +156 MB on Linux, nearly all before edit 50. That
  rise is loading, not growth, and a bound over it judges the run before. From a cold start the rise
  was -1.5 MB on Linux and -66.7 MB on Windows. 10 MB is what `--max-growth 0.05` allows over 200
  edits, so the two bounds say one thing. Cost: a cold index of 972 files, about 7 s, in a run of about
  8 minutes. Fallback: none needed.
  **As built (stage 10): under `nvs serve` a later request reads every file's tree and check output.**
  Each reload lowers the whole program: `lower_program` takes every file's statements, and
  `check_program_partial` folds every kept output into the one expression table it reads. So freeing
  an unchanged file's tree or output makes the next reload parse or check it again, which is every
  file on every reload: latency spent to buy memory, the wrong direction. The graph keeps what that
  reload reads and frees the rest: `Graph::lean` makes parses without the trivia and syntax index
  only an open document reads. `a_server_keeps_no_trivia_or_syntax_index_of_any_file` pins it
  through the record's `editing` count. Freeing the tree and the output of a file whose code did not
  move waits for the back end to stop lowering unchanged files, which is `back-end-costs-what-changed`'s
  work. `nvs test --watch` lowers its whole program too, so it keeps the same. Fallback: none needed.
- **The interner's baseline moves only when it is rebuilt or the tree first settles.** Fallback: it is
  dropped once it has doubled since the last cold settle.
  `the_session_interner_is_rebuilt_once_it_doubles` (`incremental.rs:1067`) keeps passing.
- **A rebuild of the type table never blocks a request.** A rebuild invalidates every check output,
  because type ids belong to one table. So the workers check into a new table while every request keeps
  reading the old one, and the graph moves to the new table in one step once it has settled. The old
  table is freed when no result points into it. Cost: two tables at once during a rebuild, and never
  more. `a_rebuild_of_the_type_table_never_blocks_a_request` counts the checks a request waited for.
  Fallback: if the old table cannot keep answering in one attempt, type ids become content-derived, so no
  rebuild is needed, and the attempt goes to `### Backlog`.
  As built (stage 4): each worker has an interner of its own, so the server's rebuild runs on the
  server's idle turn, not on the workers. The index's `settle_one` with nothing queued calls
  `Documents::rebuild`, which checks every entry the session analysed into the second table, an open
  document's alone and every other entry's whole program, then moves. A caller that never checks into
  it, `nvs serve` and `nvs check`, moves to it empty at its next `settled`.
- **A worker's outputs are stamped with the digest of the reads they recorded** (stage 4). The server's
  graph keeps the reads of every file whichever thread checked it, and an output whose file's reads
  another thread recorded since is checked again before it is used. Cost: a 32-byte stamp per output
  and one copy of a part's reads per job. Fallback: none needed; a mismatch costs a check, never a
  wrong answer.
- **A body edit collects its own file's signature part again, and nothing else** (stage 5). A part's
  spans are absolute, and a body edit moves the offsets of the members below it. Moving every span of a
  kept part was declined: diagnostics and constant values hold spans too, and a missed one is a wrong
  position no test catches. One file's collection is a small part of its check. A part collected again
  with the same classes, methods, bodies and constants is put in its old place in the kept fold, so a
  body edit and a changed parameter list fold nothing. So the stage 5 check's body test is
  `a_body_edit_collects_only_its_own_files_signature_part_and_folds_nothing`, not "rebuilds no part".
  Two parts that declare one class fall back to one pass over every file, which is not kept.
  Fallback: none needed; a wrong shape costs a fold, never a wrong answer.
- **A file's part of the class graph is kept in `nvs_hir`, beside the parses** (stage 5). The graph is
  resolved inside the walk, before `Graph::check` builds the surfaces, so its reads cannot be the
  surface rows. A part's reads are what each link's name resolved to and what the symbol table or the
  `Core` roster says of that name (`hierarchy.rs`, `KeptLinks`). The walk collects every file's links
  again, since a span moves with a body edit, and resolves only a part whose names or answers moved.
  The kept fold is the result when no part moved and the files are the same, in the same order. A part
  or a fold that reported a diagnostic is not kept, because a diagnostic holds a span. The parts live
  in `ParseCache` through `Parses::kept_links`, so each worker keeps its own, as it keeps its parses.
  Cost: one lookup per link to compare a part, which is what resolving it costs without the
  diagnostics. Fallback: none needed; a moved answer costs a resolve, never a wrong graph.
- **A change is as fine as a member.** A row is one member's signature, never a whole class, so adding
  a method moves no row that another member's reader read.
  `a_new_method_reaches_no_reader_of_the_classs_other_members` pins it.
- **`nvs test --watch` asks the graph.** It reruns only the tests whose program read a file whose digest
  moved, counted by the graph's recorded reads. A change during a run stops it at the next test, as
  `edits-at-speed` stops a compile, and the next run starts at once. Cost: per test, the list of files
  its program read.
  **As decided (stage 10): the unit of selection is the program, never the test.** One watch is one
  program, since a folder of programs is one test program
  (`rule:testing/a-directory-of-programs-is-one-test-program`). So "the tests whose program read a
  moved file" is the whole selection when a read file moved, and no pass when a file the program did
  not read moved. Selecting tests inside a program stays declined, as
  `rule:testing/watch-reruns-on-an-edit` declines it: a wrong map skips a test that should have
  failed, and a test reaches files through dispatch, routes and attributes that no file's reads name.
  The graph's part is the compile: the watch keeps one `nvs_lsp::Session::lean()` in its `Looked`
  across passes and settles it after each, so a pass checks the changed files and the files whose read
  rows moved. **The stop:** the background check is armed with the trace right after a pass's
  compile, not after its report, and sets a flag the runner's queue reads before it posts each test.
  Tests already started finish, every later test is reported as not run, and the next pass starts at
  once. The rule's "never in the middle of it" changes with it. The check prints one line when it
  first sees the change, so a test waits on that line, never on a clock. As built: each pass prints
  `Checked <n> of <m> files.`, the graph's count, and a folder of programs starts its map from the
  session's pinned map (`SourceMap::reading_once`), so its generated entry keeps the kept ids. The
  flag is `runner::Flags::stop`, read by `Queue::stopped` beside `--fail-fast`. Cost: one atomic load per
  test. Fallback: none needed.
- **The editor-side calls of `index-follows-disk` stand.** The server registers `**/*.nvs` itself in the
  registration `watch_completion_files` sends (`server.rs:3738`), renamed to say so, and ignores a watched
  change of an open file. A close and a watched change of a closed file are one path: a mark of the file.
  `refresh` in the extension fires `undefined` when it knew no badges or more than 100 files changed,
  decided by a pure function in `editors/vscode/src/kinds.ts`. `republish_dimming` sends only where a hash
  of the last diagnostics sent moved, at one hash per open document. `Run` keeps its start, and the end
  line adds `; took <n> ms` after the counts, so `tools/nv/cmd/lsp-start.ts:247` still reads them.
- **Test cost is budgeted.** This goal's new Rust tests add at most 30 s to a debug `cargo test` in
  total. Every tree a test generates has at most 200 files, and lives in memory where the test allows.
  "The same work at every size" is proven by exact counts at two small sizes, such as 20 and 160 files,
  because a count is exact at any size. Every run of `bun nv lsp-start` on a large `--copies` tree,
  `steady-edits` among them, is a one-time acceptance check of its stage. It is never a CI step and
  never `floor: true`.

- **A warm start parses the graph that checks a changed file, once** (stage 7). A changed file's owner
  is queued for that file alone, and it loads its whole graph to check it. So 8 body edits to the
  generated library parse those 8 files and the owner's 3 unchanged files, and check the 8.
  `a_warm_start_parses_each_file_at_most_once` bounds it at `LIBRARY + 3`. Parse trees on disk were
  declined: a tree holds `SourceId`s of one process, and the index file is untrusted input, as for
  check outputs. The index file's format stays at 7. Its entries already carry each file's digest,
  stamp, rows and the names its check used and missed, which are the reads in the form a load
  compares. A graph the server holds no parse of every file of goes to the workers as one part
  (`index.rs`, `send`), because every part loads the whole graph. Fallback: none needed; the cost is
  one program's graph per changed owner, parsed once.
- **A watched change of a closed `.nvs` file takes the path a close takes** (stage 7): `reanalyse`
  with no closed document, which resurveys and refreshes, and the idle turn's `revalidate` queues it.
- **The index keeps its reach: `reached_entries`, `queue_whole`, `queue_part` and the use postings**
  (stage 8, its fallback). The graph's revalidation (`Surfaces::moved`, `file_key.rs`) compares a
  file's reads with surfaces one analysis builds from its class graph and parses, at that analysis's
  `SourceId`s. The server's thread holds no such surfaces for the programs it does not analyse. So
  revalidating every reader on a change would build each reader program's surfaces, one pass over all
  its rows, per change, on the thread that answers the editor. `reached_entries` is the reverse edge of
  the same reads: `by_used` and `by_missed` hold the names the reads hash, so a change touches only the
  files a moved row reaches. `queue_whole` now queues an entry whole only for a moved graph row or
  attribute, a reader with no recorded uses, or a graph that read other files. Cost: the four use
  postings, one name and one path handle per name a file's check used or missed. The risk is two
  definitions of what a file read, and the oracle test pins that they agree. Measured with `bun nv
  lsp-start --copies 12 --edits 5 --kind public --closes 10`: spaced, the edits check 11 files and the
  closes 0; in one burst, the edits check 3 and the closes 0.
- **A refactoring's "before" is the index's error counts, and "after" runs on the caller's thread**
  (stage 9). Each indexed file keeps how many errors of each code its analysis reported
  (`Indexed::error_counts`, on disk too, so the index file's format is 8). "After" checks the
  rewritten, moved and created files, then the files `SymbolIndex::reached_files` says read a moved
  row, and leaves every other file out (`refactor.rs`, `checked_creating`). Each output is filed in the
  server's session, so the second reader of a file reuses it. The workers were declined: a worker
  keeps its own session, so two readers of one file would check it twice, and the count bound is one
  check per reached file. Cost: one key and one count per distinct error of a file that has any. The
  counts come from an untrusted file, and a raised count can only let through an edit that adds an
  error, which `nvs check` reports. Fallback: a moved graph row or attribute, a created file and a
  reader with unrecorded uses check every file of every reader.
- **`nvs code` trusts the stamp, as the editor does** (stage 9). `load_by_content` and `Check` are
  gone. A stamp is recorded only for a file more than two seconds older than the read, so a write in
  the same clock tick is always hashed. A file given new content at its old size and then an old time
  by hand is trusted until it changes again, which `rule:tooling/nvs-code-answers-about-the-project`
  states. The load parses no file: a changed file's old rows wait in `rows_before`, its owner's turn
  parses it once, and `reach_moved` queues the readers after that turn.
- **`nvs check` of a whole tree is one analysis, and keeps no `Session`** (stage 9). `nvs check <dir>`
  checks the directory as one program: its generated entry requires every file no other file requires
  (`Program::entry`, `rule:testing/a-directory-of-programs-is-one-test-program`). So every entry under
  the directory is in one graph, each file is read and parsed once, and each body is checked once.
  `check_command.rs`'s directory test pins one read per file. A `Session` would also record each
  file's reads, and a one-shot check never asks for them again, so it was declined as more work for
  the same result. `nvs check <file>` is one entry and one analysis too. The graph side of the count,
  several entries over one library asked through one graph, is
  `a_whole_tree_check_of_many_entries_checks_each_body_once`. Fallback: none needed.

**Declined, for the rule's list in stage 2:**

- **A coarse invalidation: dropping every cached result a changed file is related to.** It is what the
  index's `queue_whole` does now, and it costs the whole tree for a close.
- **One cache shared by every worker behind a lock.** A lock on the analysis path costs every analysis
  latency to save memory (`rule:ide/the-server-is-synchronous`).
- **Check outputs on disk.** Their ids belong to one process, and an untrusted file would then decide
  which errors `nvs code` sees.
- **`nvs code` asking a running language server.** It adds a local socket that answers about the source,
  and the index file already carries what it needs.
- **`nvs check` reading the index file.** It is the authoritative report.
- **Eager recomputation on a change.** Work done for a request that never comes is work the rule exists to
  remove, and it is what a burst multiplies.
- **A key per body.** The rule already declines it, and one file's check is a few milliseconds.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`, and
the session ends `BLOCKED <the stage> not landed in two sessions`. A whole-program table that cannot be a
fold takes its fallback and goes to `### Backlog` with what blocked it. No figure of time and no peak
holds the goal open; the counts and `steady-edits`' growth bound do.

**Lanes.** Stage 1 touches only `crates/nvs-cli/src/code.rs` and its tests, and can run as a side goal now.
Stage 11's editor half (`badges.ts`, `kinds.ts`, `kinds.test.ts`) shares no file with any other stage and
can run beside it. Stages 4 to 10 share `session.rs` and `graph.rs` and run in order. Stages 5 and 6 share
`crates/nvs-types/src/check.rs` and run in order. Stage 11's memory items need `allocator-returns-memory`
landed: `Cargo.toml` names `mimalloc`.

**Website.** `fixed` entries for: `nvs code rename` refuses a file that changed while it ran; `nvs lsp`
follows files changed on disk; `nvs lsp` costs only what a closed file changed; `nvs lsp` starts on an
unchanged project without analysing it again; `nvs code` checks only what a rename reaches; `nvs serve`
checks a shared library once per reload; the VS Code extension redraws file badges at once. They go in
stage 12.
**As built (stage 12): the badge entry names `tools:editor/nvs-lsp`, not the extension.** `--check
changes` judges a feature by its Rust, `.nvst` and package tests, and the extension's redraw is
pinned by `kinds.test.ts`, which no `covers:` marker reaches. The server's watcher is what makes the
letter follow a disk change, so the entry says that and names the server. The goal's editor tests
`an_unchanged_close_parses_and_checks_nothing`, `a_body_edit_on_disk_to_a_closed_file_checks_that_file_alone`,
`a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work`,
`a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher` and
`a_settle_republishes_only_the_open_documents_whose_diagnostics_changed` now carry
`covers: tools:editor/nvs-lsp`. `tools:cli/profiling` has an `unseen` record: its covered runner test
moved with the watched run's stop flag. Fallback: none needed.

## Stages

### 1. a rename refuses a file that changed after its analysis read it, and nvs code names the files with errors

**Split:** none. The rename items share `code.rs` and `refactor.rs`. The error items share `code.rs` and
`crates/nvs-lsp/tests/index.rs`, and go after them.

- [x] `crates/nvs-cli/src/code.rs:2856`: `a_rename_refuses_a_file_that_changed_after_its_analysis_read_it`
  in the test module. It opens a project, plans a rename, writes new text to one rewritten file, commits,
  and asserts the error names the file and no file changed. Run once by name and seen to fail.
  `rule:ide/a-refactoring-checks-its-edit-before-it-writes`
- [x] `crates/nvs-lsp/src/refactor.rs:122`: the plan carries the content digest the analysis read for each
  file it rewrites. Landed as `SymbolIndex::read_digest`, read by `nvs code`'s `snapshot`: every write
  verb goes through `planned`, and not every one through `refactor::checked`.
- [x] `crates/nvs-cli/src/code.rs:687` and `code.rs:2554`: `snapshot` takes the analysis's text, and
  `committed` hashes every file against its digest before it writes any, as § *Standing decisions* says.
  The test passes, run once by name.
- [x] `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:1`: one sentence that a write is
  refused when a file changed after the analysis read it.
- [x] `crates/nvs-cli/src/code.rs:632`: the warning names the files and `--json` lists them, as
  § *Standing decisions* says. `crates/nvs-cli/src/code.rs:2856`:
  `the_error_warning_names_the_files_that_have_errors`, run once by name.
  `rule:tooling/nvs-code-answers-about-the-project`
- [x] `crates/nvs-lsp/tests/index.rs:834`: `a_plain_test_file_beside_its_bootstrap_has_no_errors_in_the_workspace_index`
  on a generated module whose tests folder holds a bootstrap and plain test files, and
  `two_loads_of_an_unchanged_tree_flag_the_same_files_with_errors`, which loads the tree twice through
  `workspace_from` (`crates/nvs-lsp/src/server.rs:2962`) and compares the flagged paths. Run once by name.
  Where one fails, the cause is found and fixed at `crates/nvs-lsp/src/document.rs:1222` or
  `crates/nvs-lsp/src/index.rs:2652`, as § *Standing decisions* says.
  `rule:ide/an-autoloaded-file-borrows-its-programs-map`

### 2. the change graph is written as a rule, with what it declines

**Split:** none. One fragment and the edits to the fragments it replaces.

- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:1`: the rule, added as
  [doc-style.md](../agent/doc-style.md) says a fragment is added. It states the six points of the user's
  call, the unit, the recorded reads, the folds, pull and early cutoff, the threads, what is on disk and
  who reads it, the bound every way a change arrives is held to, the memory per file, and the Declined list
  of § *Standing decisions*.
- [x] `docs/rules/ide/the-index-is-incremental-and-persistent.md:18`: *Five caches* says they are the
  graph's tables and cites the new rule. Its reach table stays, as the cutoff of a row.
- [x] `docs/rules/ide/the-server-is-synchronous.md:18`: the workers compute the graph's results and return
  them.
- [x] `docs/rules/config/opcache-revalidation-is-system-class.md:20`: with `incremental`, a server keeps
  one graph for all its programs.
- [x] `docs/rules/tooling/nvs-code-answers-about-the-project.md:1` and
  `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:30`: the cost of a call and of a
  rename's check, as the graph makes it. `bun nv rules --check` is green.

### 3. the counted tests of every way a change arrives exist and fail on today's code

**Split:** the reading of stage 3's first item goes to a `reader` subagent: why a warm start's waiting
entries are dispatched at `index.rs:1280` with `planned=0`. The session writes the tests.

- [x] Reproduce once: `bun nv lsp-start --copies 6 --cold`, then `bun nv lsp-start
  .agent-tmp/lsp-start/tree`, then `bun nv lsp-start --copies 12` with 10 closes. `bun nv relink --build`
  first if the release binary is older than `crates/`. The `index work:` lines and the warm start's cause,
  in two or three sentences, go in `### State`. `rule:ide/the-index-is-incremental-and-persistent`
- [x] `crates/nvs-lsp/tests/incremental.rs:1183`: `a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work`
  and `a_warm_start_parses_each_file_at_most_once`, through the server's start path with its workers.
- [x] `crates/nvs-lsp/tests/incremental.rs:528`: `an_unchanged_close_parses_and_checks_nothing`,
  `a_body_edit_on_disk_to_a_closed_file_checks_that_file_alone` and
  `a_surface_edit_on_disk_to_a_closed_file_checks_only_the_files_it_reaches`.
- [x] `crates/nvs-lsp/tests/incremental.rs:578`:
  `every_way_a_change_arrives_checks_each_changed_file_once_and_the_files_whose_read_rows_moved`, one
  table of the ways § *Standing decisions* lists for the editor, and
  `changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one` and
  `an_in_flight_result_whose_reads_did_not_move_is_kept`.
- [x] `crates/nvs-lsp/tests/progress.rs:122`: `a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher`.
- [x] `crates/nvs-lsp/tests/refactor.rs:149`: `a_rename_parses_each_file_once_and_checks_only_the_files_its_edit_reaches`,
  `a_list_of_renames_checks_each_reached_file_once` and
  `a_query_on_an_unchanged_tree_with_an_index_file_checks_nothing`, reading the `Work` counts of the
  call's index.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:352`:
  `two_programs_over_one_library_check_each_changed_library_file_once_per_reload`, reading the `program
  reloaded` record's counts.
- [x] Each test carries `#[ignore = "fails until one-change-graph stage <n>"]` with the stage its check
  names. `cargo test --test incremental -- --ignored`, `--test progress`, `--test refactor` and `--test
  incremental_reload` with `-- --ignored` run once each and show every new test fails.

### 4. the graph owns parses, rows and check outputs, and revalidates recorded reads

**Split:** none. The keystone is one module and its callers in `session.rs`.

- [x] `crates/nvs-lsp/src/graph.rs:1`: the graph, with the queries of § *Standing decisions*, marks,
  recorded reads and pulled revalidation with early cutoff. `ParseCache`, `CheckCache` and `Surfaces`
  become its tables. `docs/rules/ide/one-change-graph-answers-every-caller.md`
  - [x] `Graph` owns `ParseCache`, `CheckCache`, the reads per file and the interner.
  - [x] `Graph::mark` and `marked`; the request that loads a file clears its mark.
  - [x] `Graph::recomputed` names each file checked again and its first moved read.
- [x] `crates/nvs-lsp/src/session.rs:133`: `Session::check` and `check_all` ask the graph, and
  `crates/nvs-lsp/src/file_key.rs:73`'s key is the recorded reads.
  - [x] `Session` is `pub type Session = crate::graph::Graph`.
  - [x] `Surfaces::key` became `record` and `moved`, one 32-byte hash per read.
- [x] `crates/nvs-lsp/src/workers.rs:593`: a worker computes the results the graph sends and returns them.
  - [x] A job carries the reads the server's graph recorded for the files its part names.
  - [x] A worker returns each output's reads with its `Found`, and the server files them.
  - [x] A worker's session keeps no reads past its job.
- [x] `crates/nvs-lsp/tests/graph.rs:1`: `a_change_marks_its_file_and_computes_nothing`,
  `an_unchanged_read_keeps_its_result`, `a_body_edit_recomputes_its_own_file_and_reaches_no_reader`,
  `a_surface_edit_recomputes_only_the_files_whose_read_rows_moved` and
  `a_row_that_moved_back_keeps_every_reader`, `a_new_method_reaches_no_reader_of_the_classs_other_members`
  and `a_rebuild_of_the_type_table_never_blocks_a_request`, run once by name.
  - [x] The first six, run once by name: all pass.
  - [x] `a_rebuild_of_the_type_table_never_blocks_a_request`, run once by name.
- [x] `crates/nvs-lsp/src/session.rs:118`: the rebuild into a new table on the workers, and the one-step
  move.
  - [x] The graph keeps a second interner while a rebuild settles, and requests read the first.
  - [x] The move to the new table is one assignment once every file of the scope is checked into it.
- [x] `cargo test --test incremental a_cached_analysis_reports_what_a_fresh_one_does` runs once and passes.

### 5. signatures and the class graph are folds of per-file parts the graph keeps

**Split:** a `reader` subagent lists, first, every table `check_program_partial`
(`crates/nvs-types/src/check.rs:214`) builds over all files, with its anchor and what one file
contributes. The session writes the folds.

- [x] `crates/nvs-types/src/partial.rs:1`: a file's part of the signatures is a query with its recorded
  reads, and the fold runs again only when a part's shape moved.
  - [x] `signatures.rs`: `build_signatures` is `seeded`, `collect_file` per file and `mark_program`.
  - [x] `partial.rs`: `fold_signatures` keeps each part and the fold, and patches a part of the same shape.
  - [x] `graph.rs`: `Graph::check` marks a part stale from its recorded reads (`part_keys`).
- [x] `crates/nvs-types/src/check.rs:214`: `check_program_partial` takes the folded signatures.
- [x] `crates/nvs-lsp/tests/graph.rs`: `a_body_edit_collects_only_its_own_files_signature_part_and_folds_nothing`
  and `a_member_edit_rebuilds_only_its_own_files_signature_part`, run once by name, and the equivalence
  test once.
- [x] `crates/nvs-hir/src/hierarchy.rs:474`: a file's part of the class graph (its `PendingLinks`) is kept
  with its recorded reads, and `resolve_recording` runs again only when a part moved; `check_program_partial`
  and the module build take the kept graph.
  - [x] `hierarchy.rs`: `collect_links` records each file's part, and `resolve_kept` resolves only a
    part that no longer holds, and returns the kept fold when no part moved.
  - [x] `requires.rs`: the walk passes `Parses::kept_links` to `resolve_kept`.
  - [x] `parse_cache.rs`: the cache keeps the parts and frees a file's part when it leaves the tree.
- [x] `crates/nvs-lsp/tests/graph.rs`: `a_body_edit_resolves_no_class_graph_part`, run once by name, and
  the equivalence test once.

### 6. routes, commands, links and the other whole-program tables are folds the graph keeps

- [x] `crates/nvs-types/src/check.rs:214`: the routes, commands, links and codec tables are folds of the
  file rows `FileOutput` already holds, as stage 5's list names them.
  - [x] the route and command tables' passes are kept with a stamp per file's rows, counted by
    `CheckCache::table_folds`
  - [x] the links are a per-file query: each file's link records and diagnostics kept while its output,
    the route fold and the signatures it read are unchanged
  - [x] the codec call sites are a fold, or take the fallback
- [x] `crates/nvs-lsp/src/diagnostics.rs:1`: `unused_uses` is a per-file query, and `copy_warnings` a fold.
- [x] Each table that took its fallback is named in `### Backlog` with what blocked it.
  - [x] the codec passes
  - [x] `unused_uses` and `copy_warnings`, if they take it
- [x] `crates/nvs-lsp/tests/graph.rs:1`: `a_body_edit_folds_no_whole_program_table` and
  `a_route_edit_folds_only_the_route_table`, run once by name, and the equivalence test once.
  - [x] both tests written and passing for the route and command tables, and the oracle passes
  - [x] each extended to the links and codec tables as they become folds
  - [x] each extended to `unused_uses` and `copy_warnings`

### 7. the editor's open, edit, close, disk change and start ask the graph

- [x] `crates/nvs-lsp/src/server.rs:3738`: the registration adds `**/*.nvs`, and the function is renamed.
  `crates/nvs-lsp/tests/completion_files.rs:768` asserts the glob is among the watchers.
  `rule:ide/one-server-two-thin-clients`
- [x] `crates/nvs-lsp/src/server.rs:557` and `server.rs:588`: a watched `.nvs` change of a closed file and
  a `didClose` mark the file in the graph. An open file's watched change is ignored.
- [x] `crates/nvs-lsp/src/index.rs:984`: `refresh` marks and queues nothing itself. The idle turn's
  request settles the scope through the graph.
  - [x] the parse cache keeps each read file's text and stamp, and the editor's map takes it
  - [x] a mark forgets the text, so the next analysis reads the file
  - [x] a closed file's refresh marks it, and `revalidate` queues its owner for that file alone
  - [x] the readers its moved rows reach wait once the owner's turn is over
- [x] `crates/nvs-lsp/src/index.rs:787` and `crates/nvs-lsp/src/disk_index.rs:238`: a start loads digests,
  rows and recorded reads, and a warm start revalidates them. The format stays at 7: see
  `## Standing decisions`, "A warm start parses the graph that checks a changed file".
- [x] Stage 3's warm start, close and disk tests, the table test and the watcher test lose their
  `#[ignore]` and pass, run once by name.

### 8. changes during a run join it, and the index keeps no invalidation of its own

- [x] `crates/nvs-lsp/src/index.rs:1444`: a returned result is kept when its recorded reads are still
  green, and counted once. `file_parts`'s stale discard goes.
- [x] `crates/nvs-lsp/src/progress.rs:154`: a change during a run joins it, and a change that needs
  nothing starts no run.
- [x] `crates/nvs-lsp/src/index.rs:1597` and `index.rs:1689`: `reached_entries`, `queue_whole` and
  `queue_part` are deleted, and the `Postings` maps stay only where a query (`refs`, `unused`) reads them.
  Took its fallback: § *Standing decisions*, "The index keeps its reach", and `### Backlog`.
- [x] Stage 3's two burst tests lose their `#[ignore]` and pass, run once by name.
- [x] `bun nv lsp-start --copies 12` with the 10 closes, burst and spaced. The figures go in the commit
  body.

### 9. nvs code and nvs check ask the graph

**Split:** none. `refactor.rs` and `code.rs` go first, then `main.rs`.

- [x] `crates/nvs-lsp/src/refactor.rs:122`: `checked_creating` asks the graph for "before" and "after" as
  § *Standing decisions* says, on the workers. `rule:ide/a-refactoring-checks-its-edit-before-it-writes`
- [x] `crates/nvs-cli/src/code.rs:630`: a list of renames applies every rewrite before one check.
- [x] `crates/nvs-lsp/src/server.rs:2962`: `workspace_from` parses only the files whose stamp or
  digest moved, on every core, takes the other files' rows from the index file, and revalidates the
  loaded reads. `crates/nvs-lsp/tests/refactor.rs:149`:
  `a_query_parses_only_the_files_whose_stamp_or_digest_moved`.
- [x] `crates/nvs-cli/src/main.rs:1127`: `front_end` builds the graph once for every entry it checks.
  `crates/nvs-lsp/tests/graph.rs:1`: `a_whole_tree_check_of_many_entries_checks_each_body_once`.
- [x] Stage 3's three refactor tests lose their `#[ignore]` and pass, with the new test, run once by name.

### 10. nvs serve's reload and nvs test --watch ask the graph

- [x] `crates/nvs-cli/src/script.rs:664`: `fronts` goes, and every program's compile asks one graph. Every
  stop point calls `edits-at-speed`'s `Compiler::outdated`, and none is written again.
  `front_for` and `keep_front` (`script.rs:865`, `script.rs:880`) go with it.
  `rule:config/opcache-revalidation-is-system-class`
- [x] `crates/nvs-cli/src/script.rs:1620`: before a swap, every file the program read is compared with
  the disk, including each file whose result the graph kept. The graph's revision never replaces that
  compare in `nvs serve`, so a production deploy is exactly as safe as before. `edits-at-speed`'s
  `the_swap_compares_every_file_the_program_read_with_the_disk_including_reused_results` keeps passing.
- [x] `crates/nvs-cli/src/script.rs:653` and `crates/nvs-cli/src/cache/per_file.rs:165`: `kept` keys its
  pieces by the graph's digests. Decided against: § *Standing decisions*, "`kept`'s pieces stay keyed by
  their function keys".
- [x] `crates/nvs-lsp/src/graph.rs:1`: the compact result, and the freeing of a tree and check output no
  later request reads. `crates/nvs-cli/tests/incremental_reload.rs:377`:
  `a_server_keeps_no_trivia_or_syntax_index_of_any_file`. As built: § *Standing decisions*, "under
  `nvs serve` a later request reads every file's tree and check output".
- [x] `crates/nvs-cli/src/runner.rs:231`: `nvs test --watch` asks the graph, selects the tests whose
  program read a moved file, and stops a run at the next test. `crates/nvs-cli/tests/test_watch.rs:1`:
  the three tests of the `test-watch` check, run once by name.
- [x] Stage 3's reload test loses its `#[ignore]` and passes, and `incremental_reload.rs:267`,
  `incremental_reload.rs:283` and `incremental_reload.rs:377` still pass, run once by name.

### 11. the memory is stated and bounded, and the editor sends only what changed

Gate: `Cargo.toml` names `mimalloc` (`allocator-returns-memory` landed), for the first two items.

**Split:** the editor half (`badges.ts`, `kinds.ts`, `kinds.test.ts`) goes to one writing subagent; the
session writes the rest. Their files are disjoint.

- [x] `bun nv lsp-start --copies 6 --cold`, then a warm start, then `--edits 160 --kind public`, on Windows
  and with `--linux`. The bytes per file and the peaks go in `crates/nvs-lsp/src/session.rs:1`'s module doc
  and the rule. A warm start peaks no higher than a cold one.
- [x] `tools/nv/cmd/lsp-start.ts:89`: `--warm <n>`, `--max-growth <MB>` and `--max-rise <MB>`, with a
  sample at the start of the edits, every fifty edits, at `--warm` and at the last edit, as
  `bun nv serve-mem` prints them. Each sample also prints the data folder's size on disk, so a long run
  shows disk growth beside memory. Run `steady-edits` on Windows and with `--linux`, lower `--max-rise`
  to the measured rise plus a quarter, and fix the owner of any growth it finds.
- [x] `crates/nvs-lsp/tests/incremental.rs:1067`: `the_session_interner_stays_bounded_across_settled_edits`,
  run once by name. If it fails, `session.rs:233` and the drop at `session.rs:149` change as
  § *Standing decisions* says.
- [x] `editors/vscode/src/kinds.ts:85`: the pure function that decides when a redraw fires `undefined`.
  `editors/vscode/test/client/kinds.test.ts:90` tests it, and `editors/vscode/src/badges.ts:105` calls it.
- [x] `crates/nvs-lsp/src/server.rs:904`: `republish_dimming` sends only where the hash moved.
  `crates/nvs-lsp/tests/publish.rs:159`: `a_settle_republishes_only_the_open_documents_whose_diagnostics_changed`,
  run once by name.
- [x] `crates/nvs-lsp/src/progress.rs:77`: `Run` keeps its start, and `progress.rs:203` adds `; took <n>
  ms`. `crates/nvs-lsp/tests/progress.rs:317`: `the_index_work_line_names_the_runs_duration_after_its_counts`,
  run once by name. `tools/nv/cmd/lsp-start.ts:247` still reads the counts.

### 12. the rules, the feature proofs and the website

- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:1` is reread against the code and says only
  what is true now. `docs/rules/ide/a-file-shows-what-it-declares.md:43` says the server watches `.nvs`
  files and states stage 11's redraw rule.
- [x] `docs/examples/tools/editor/nvs-lsp/about.md:1`,
  `docs/examples/tools/editor/the-vs-code-extension/about.md:1`, `docs/examples/tools/cli/nvs-code/about.md:1`,
  `docs/examples/tools/cli/nvs-check/about.md:1` and `docs/examples/tools/server/nvs-reload/about.md:1` are
  reread and say what changed, written to AGENTS.md § *Text an end user reads*.
- [x] `website/src/content/docs/tools/editor/index.mdx:1` and `website/src/content/docs/tools/cli/index.mdx:1`
  are reread and stamped (`bun nv site --stamp`).
- [x] `website/src/data/changes.json:1`: the seven `fixed` entries § *Standing decisions* names. Then
  `bun nv site --check stale`, `changes` and `review` green.
- [x] `bun nv proofs --owed --goal one-change-graph` names nothing.

### 13. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 12 are done. Stage 13's newcomer review is done too.

- Stage 12 landed: both rules reread and corrected, the five `about.md` files and the `nvs code` and
  `nvs lsp` help, the two website pages, and seven `fixed` entries. `bun nv site --check stale`,
  `changes` and `review` are green. `bun nv proofs --gate --goal one-change-graph` owes nothing.
- The badge entry names `nvs-lsp` (§ *Standing decisions*, "As built (stage 12)").
- The nightly's `docs` and `linux-aarch64` reds ran on `97d8395a9b`, before their fixes
  (`50d6fc8a09`, `7df06f482b`). Nothing more to fix there.

### Next

Stage 13: close the goal (`docs/goals/one-change-graph.md:813`).

- [ ] `docs/goals/one-change-graph.md:817`: run the check the pack names. At a close: `cargo build`,
  clippy, this goal's tests by name (the acceptance list), then `bun nv close --goal one-change-graph`.
  Before the file is deleted, move each decision only its prose holds into the rule or a module doc.

Tests that may go red at the gate: a test that counts an index load's `work.files.read` (the load
now counts the files it reads), a test that decodes an index file of format 7, a rename or move
test whose edit an error in a left-out file used to refuse, and a runner test that reads the
`--fail-fast` "not run" message (a watched stop now counts its tests as not run too).

### Backlog`.
- **The graph lives in `crates/nvs-lsp/src/graph.rs`.** `nvs-cli` already depends on `nvs-lsp`, and
  `Session` is already the type serve and `nvs check` share. `Session` becomes the graph's handle, and
  `ParseCache`, `CheckCache` and `Surfaces` become its tables. No new crate.
- **The unit is one file.** The queries are a file's text digest, its parse, its rows, its check output
  and its part of each whole-program table. A result's recorded reads are what `file_key`'s key folds in
  today: its own text, the hash of every row it used, whether each name it missed resolves now, the rows
  of the classes above the classes it declares, and the extension, restriction and configuration hash.
  An entry point stays the unit that groups and publishes diagnostics, never a unit of invalidation.
- **A whole-program table is a fold of per-file parts.** Each file's part of the signatures, the class
  graph, the routes, the commands, the links, `unused_uses` and `copy_warnings` is a query with its own
  recorded reads. A fold runs again only when a part's hash moved, and the fold's result has a hash of its
  own, so a reader of the table is touched only when the table moved. Fallback, per table: a table that
  cannot be a fold in one attempt is rebuilt only when the combined row hash of its program's files moved.
  A body edit moves no row, so it still rebuilds nothing.
- **Revalidation is pulled, never pushed.** A request asks for the results it needs. For each one, the
  graph compares the recorded reads with the current hashes, after computing any marked file's rows
  first. A green read keeps the result. A result whose read moved is computed again, and its own hash
  decides whether its readers are touched. The editor's idle turns are one more request: "the diagnostics
  of every file in the scope", so a workspace scope still settles every file, but each settle checks only
  what moved.
- **No lock, and the threads stay as they are** (`rule:ide/the-server-is-synchronous`). The graph lives
  on its caller's one thread. Workers compute the results it sends them and return them, and the graph
  files them on its thread, as `Shared` and `take_made` do now (`parse_cache.rs:132`, `parse_cache.rs:224`).
  A parse or a check is computed once per settle whatever the number of workers.
- **The index file keeps what it keeps now,** with the recorded reads in place of the `uses` list:
  digests, stamps, rows and each file's reads. Check outputs are not written to disk. Their `SourceId`s and
  `TypeId`s belong to one process, and the index file is untrusted input
  (`rule:ide/the-index-is-incremental-and-persistent`). A warm start revalidates every recorded read
  against the loaded rows and checks only the files whose reads moved. Fallback: none needed, since a
  cold check of a reached file is a few milliseconds.
- **`nvs check` and `nvs serve` never read the index file.** They are the authoritative paths. Each builds
  the graph in its own process, parses each file once on every core, and checks each body once, however
  many entries read it.
- **`nvs code` never talks to a running language server.** A local socket that answers queries about
  the source is a new attack surface. The index file already carries the rows and reads a query needs.
  So one call compares each file's stamp (modification time and size) with the index, hashes only the
  files whose stamp moved, and parses only the files whose digest moved, on every core. Every other
  file's rows come from the index file. A file whose modification time is not older than the index
  file's own write is hashed anyway, because a write in the same clock tick keeps its stamp. Then the call
  revalidates the recorded reads and checks only the files whose reads moved. A call on an unchanged
  tree parses nothing, so its cost is one `stat` per file, not one parse (the user, 2026-11-30: the
  fastest development pace at 1,000 files and more).
- **A rename's check asks the graph twice and pays once per reached file.** "Before" is the graph's
  diagnostics after the call's revalidation, which costs nothing on an unchanged tree. "After" overlays
  the rewrites and checks each rewritten file and each file whose read rows moved, once each, on the
  workers. A list of renames applies every rewrite before one "after" request. The refusal is unchanged:
  the first error whose count per file and code grew
  (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`).
- **Serve keeps one graph per process.** `fronts` (`script.rs:664`) goes, and every program's compile
  asks one graph, so a library many programs read is checked once per reload. A result's key already holds
  the configuration and the extension set, so two programs with different settings never share a result.
  `kept` (`script.rs:653`) stays per program. With `opcache.incremental` false,
  the graph is freed when a compile ends, as `Session` is now
  (`rule:config/opcache-revalidation-is-system-class`).
- **As built (stage 10): the front ends of two programs run one after the other.** A compile borrows
  the one graph for its front end (`Compiler::front_for`), and a second compile of any path waits for
  it; the backends still run at once. Two front ends at once would check a shared file twice and hold
  two copies of its parse. `Fronts::read` keeps the canonical files each path's last compile read, and
  a compile's settle keeps every file another program read (`Looked::others`), so one program's
  compile never frees another's. The interner's baseline is taken again when a settle keeps more files
  than it held at the last baseline (`Graph::settled`), so a second program is not counted as growth;
  edits alone still never move it. Cost: one canonical path per file per program. Fallback: none
  needed; the wait costs latency only on a cold start of many programs at once, off the request path
  of every program already compiled.
- **`kept`'s pieces stay keyed by their function keys, not by the graph's file digests** (stage 10).
  A piece's key already covers everything its code reads, the layouts and callees in other files
  included. A file's text digest does not, so keying by it could place stale code, which is a
  correctness failure the priority ordering never trades for speed. `entry_key` stays as it is. Sharing
  pieces across programs was declined for now: `kept` is replaced whole per program at each compile,
  and a process-wide store would need the same union retention `Fronts::read` does, for code the disk
  cache already shares between programs.
- **The tests count, never time** (`rule:testing/perf-two-mechanisms`, `rule:programs/less-work-is-taken`).
  Every way a change arrives has its count, with one bound: each changed file is parsed once, and checked
  are the changed files and the files whose read rows moved, nothing else. The ways are an open, an edit
  (body, member, surface, comment), a close, a disk change by the watcher, a created and a deleted file, a
  start with the index file, a burst during a run, a rename, a list of renames, a query, `nvs check` and a
  reload. The trees are generated in the tests (`crates/nvs-lsp/tests/incremental.rs:82` `tree`) under
  neutral names. "Spaced" and "burst" are made by the order of events, never with a wait.
- **The equivalence oracle stays the safety net.**
  `a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit`
  (`crates/nvs-lsp/tests/incremental.rs:945`) passes at every stage. A disagreement is a missing read in
  the graph, never a reason to widen a cutoff by hand.
- **The memory is O(project) and stated per file, and the graph keeps only what a later request reads**
  (the user, 2026-11-30, "do all your recommendations"). Every file keeps its compact result: its text
  digest, rows, recorded reads, table parts and diagnostics. Its parse tree and its full check output are
  kept only where a later request reads them: for a document open in the editor, and for a file being
  compiled until its code is emitted. Every other file's tree and check output are freed once its compact
  result exists, and a later need parses and checks that one file again, which costs milliseconds.
  So `nvs serve` and `nvs test --watch` hold compact results for the whole program and full ones for no
  file at rest. The rule and
  `session.rs`'s module doc give the bytes per file, compact and full, measured on the 972-file tree. One graph per process replaces serve's one session per program and
  the editor's two cutoff structures, so the figure falls. A warm start peaks no higher than a cold one.
  A peak is a figure in the commit body and the rule, never a bound in a test. Growth over a long run
  of edits is bounded (the user, 2026-11-30: memory stays steady over long periods): `bun nv lsp-start`
  gains `--warm`, `--max-growth` and `--max-rise` as `bun nv serve-mem` has them, and the check
  `steady-edits` holds two hundred edits flat after the fiftieth. `--max-rise 200` is a ceiling that
  stage 11 lowers to the measured rise plus a quarter, and no session raises it.
  **As measured (stage 11): the check starts `--cold`, and its rise is bounded at 10 MB.** Without
  `--cold` the rise depended on the index file an earlier run left. After a run with edits, the edited
  file's owner loads its graph at the start, and 12 copies rose +40.9 MB on Linux and -41.6 MB on
  Windows. After a run without edits, nothing loads at the start, and the first edits load what a cold
  start holds: 6 copies rose +104 MB on Windows and +156 MB on Linux, nearly all before edit 50. That
  rise is loading, not growth, and a bound over it judges the run before. From a cold start the rise
  was -1.5 MB on Linux and -66.7 MB on Windows. 10 MB is what `--max-growth 0.05` allows over 200
  edits, so the two bounds say one thing. Cost: a cold index of 972 files, about 7 s, in a run of about
  8 minutes. Fallback: none needed.
  **As built (stage 10): under `nvs serve` a later request reads every file's tree and check output.**
  Each reload lowers the whole program: `lower_program` takes every file's statements, and
  `check_program_partial` folds every kept output into the one expression table it reads. So freeing
  an unchanged file's tree or output makes the next reload parse or check it again, which is every
  file on every reload: latency spent to buy memory, the wrong direction. The graph keeps what that
  reload reads and frees the rest: `Graph::lean` makes parses without the trivia and syntax index
  only an open document reads. `a_server_keeps_no_trivia_or_syntax_index_of_any_file` pins it
  through the record's `editing` count. Freeing the tree and the output of a file whose code did not
  move waits for the back end to stop lowering unchanged files, which is `back-end-costs-what-changed`'s
  work. `nvs test --watch` lowers its whole program too, so it keeps the same. Fallback: none needed.
- **The interner's baseline moves only when it is rebuilt or the tree first settles.** Fallback: it is
  dropped once it has doubled since the last cold settle.
  `the_session_interner_is_rebuilt_once_it_doubles` (`incremental.rs:1067`) keeps passing.
- **A rebuild of the type table never blocks a request.** A rebuild invalidates every check output,
  because type ids belong to one table. So the workers check into a new table while every request keeps
  reading the old one, and the graph moves to the new table in one step once it has settled. The old
  table is freed when no result points into it. Cost: two tables at once during a rebuild, and never
  more. `a_rebuild_of_the_type_table_never_blocks_a_request` counts the checks a request waited for.
  Fallback: if the old table cannot keep answering in one attempt, type ids become content-derived, so no
  rebuild is needed, and the attempt goes to `### Backlog`.
  As built (stage 4): each worker has an interner of its own, so the server's rebuild runs on the
  server's idle turn, not on the workers. The index's `settle_one` with nothing queued calls
  `Documents::rebuild`, which checks every entry the session analysed into the second table, an open
  document's alone and every other entry's whole program, then moves. A caller that never checks into
  it, `nvs serve` and `nvs check`, moves to it empty at its next `settled`.
- **A worker's outputs are stamped with the digest of the reads they recorded** (stage 4). The server's
  graph keeps the reads of every file whichever thread checked it, and an output whose file's reads
  another thread recorded since is checked again before it is used. Cost: a 32-byte stamp per output
  and one copy of a part's reads per job. Fallback: none needed; a mismatch costs a check, never a
  wrong answer.
- **A body edit collects its own file's signature part again, and nothing else** (stage 5). A part's
  spans are absolute, and a body edit moves the offsets of the members below it. Moving every span of a
  kept part was declined: diagnostics and constant values hold spans too, and a missed one is a wrong
  position no test catches. One file's collection is a small part of its check. A part collected again
  with the same classes, methods, bodies and constants is put in its old place in the kept fold, so a
  body edit and a changed parameter list fold nothing. So the stage 5 check's body test is
  `a_body_edit_collects_only_its_own_files_signature_part_and_folds_nothing`, not "rebuilds no part".
  Two parts that declare one class fall back to one pass over every file, which is not kept.
  Fallback: none needed; a wrong shape costs a fold, never a wrong answer.
- **A file's part of the class graph is kept in `nvs_hir`, beside the parses** (stage 5). The graph is
  resolved inside the walk, before `Graph::check` builds the surfaces, so its reads cannot be the
  surface rows. A part's reads are what each link's name resolved to and what the symbol table or the
  `Core` roster says of that name (`hierarchy.rs`, `KeptLinks`). The walk collects every file's links
  again, since a span moves with a body edit, and resolves only a part whose names or answers moved.
  The kept fold is the result when no part moved and the files are the same, in the same order. A part
  or a fold that reported a diagnostic is not kept, because a diagnostic holds a span. The parts live
  in `ParseCache` through `Parses::kept_links`, so each worker keeps its own, as it keeps its parses.
  Cost: one lookup per link to compare a part, which is what resolving it costs without the
  diagnostics. Fallback: none needed; a moved answer costs a resolve, never a wrong graph.
- **A change is as fine as a member.** A row is one member's signature, never a whole class, so adding
  a method moves no row that another member's reader read.
  `a_new_method_reaches_no_reader_of_the_classs_other_members` pins it.
- **`nvs test --watch` asks the graph.** It reruns only the tests whose program read a file whose digest
  moved, counted by the graph's recorded reads. A change during a run stops it at the next test, as
  `edits-at-speed` stops a compile, and the next run starts at once. Cost: per test, the list of files
  its program read.
  **As decided (stage 10): the unit of selection is the program, never the test.** One watch is one
  program, since a folder of programs is one test program
  (`rule:testing/a-directory-of-programs-is-one-test-program`). So "the tests whose program read a
  moved file" is the whole selection when a read file moved, and no pass when a file the program did
  not read moved. Selecting tests inside a program stays declined, as
  `rule:testing/watch-reruns-on-an-edit` declines it: a wrong map skips a test that should have
  failed, and a test reaches files through dispatch, routes and attributes that no file's reads name.
  The graph's part is the compile: the watch keeps one `nvs_lsp::Session::lean()` in its `Looked`
  across passes and settles it after each, so a pass checks the changed files and the files whose read
  rows moved. **The stop:** the background check is armed with the trace right after a pass's
  compile, not after its report, and sets a flag the runner's queue reads before it posts each test.
  Tests already started finish, every later test is reported as not run, and the next pass starts at
  once. The rule's "never in the middle of it" changes with it. The check prints one line when it
  first sees the change, so a test waits on that line, never on a clock. As built: each pass prints
  `Checked <n> of <m> files.`, the graph's count, and a folder of programs starts its map from the
  session's pinned map (`SourceMap::reading_once`), so its generated entry keeps the kept ids. The
  flag is `runner::Flags::stop`, read by `Queue::stopped` beside `--fail-fast`. Cost: one atomic load per
  test. Fallback: none needed.
- **The editor-side calls of `index-follows-disk` stand.** The server registers `**/*.nvs` itself in the
  registration `watch_completion_files` sends (`server.rs:3738`), renamed to say so, and ignores a watched
  change of an open file. A close and a watched change of a closed file are one path: a mark of the file.
  `refresh` in the extension fires `undefined` when it knew no badges or more than 100 files changed,
  decided by a pure function in `editors/vscode/src/kinds.ts`. `republish_dimming` sends only where a hash
  of the last diagnostics sent moved, at one hash per open document. `Run` keeps its start, and the end
  line adds `; took <n> ms` after the counts, so `tools/nv/cmd/lsp-start.ts:247` still reads them.
- **Test cost is budgeted.** This goal's new Rust tests add at most 30 s to a debug `cargo test` in
  total. Every tree a test generates has at most 200 files, and lives in memory where the test allows.
  "The same work at every size" is proven by exact counts at two small sizes, such as 20 and 160 files,
  because a count is exact at any size. Every run of `bun nv lsp-start` on a large `--copies` tree,
  `steady-edits` among them, is a one-time acceptance check of its stage. It is never a CI step and
  never `floor: true`.

- **A warm start parses the graph that checks a changed file, once** (stage 7). A changed file's owner
  is queued for that file alone, and it loads its whole graph to check it. So 8 body edits to the
  generated library parse those 8 files and the owner's 3 unchanged files, and check the 8.
  `a_warm_start_parses_each_file_at_most_once` bounds it at `LIBRARY + 3`. Parse trees on disk were
  declined: a tree holds `SourceId`s of one process, and the index file is untrusted input, as for
  check outputs. The index file's format stays at 7. Its entries already carry each file's digest,
  stamp, rows and the names its check used and missed, which are the reads in the form a load
  compares. A graph the server holds no parse of every file of goes to the workers as one part
  (`index.rs`, `send`), because every part loads the whole graph. Fallback: none needed; the cost is
  one program's graph per changed owner, parsed once.
- **A watched change of a closed `.nvs` file takes the path a close takes** (stage 7): `reanalyse`
  with no closed document, which resurveys and refreshes, and the idle turn's `revalidate` queues it.
- **The index keeps its reach: `reached_entries`, `queue_whole`, `queue_part` and the use postings**
  (stage 8, its fallback). The graph's revalidation (`Surfaces::moved`, `file_key.rs`) compares a
  file's reads with surfaces one analysis builds from its class graph and parses, at that analysis's
  `SourceId`s. The server's thread holds no such surfaces for the programs it does not analyse. So
  revalidating every reader on a change would build each reader program's surfaces, one pass over all
  its rows, per change, on the thread that answers the editor. `reached_entries` is the reverse edge of
  the same reads: `by_used` and `by_missed` hold the names the reads hash, so a change touches only the
  files a moved row reaches. `queue_whole` now queues an entry whole only for a moved graph row or
  attribute, a reader with no recorded uses, or a graph that read other files. Cost: the four use
  postings, one name and one path handle per name a file's check used or missed. The risk is two
  definitions of what a file read, and the oracle test pins that they agree. Measured with `bun nv
  lsp-start --copies 12 --edits 5 --kind public --closes 10`: spaced, the edits check 11 files and the
  closes 0; in one burst, the edits check 3 and the closes 0.
- **A refactoring's "before" is the index's error counts, and "after" runs on the caller's thread**
  (stage 9). Each indexed file keeps how many errors of each code its analysis reported
  (`Indexed::error_counts`, on disk too, so the index file's format is 8). "After" checks the
  rewritten, moved and created files, then the files `SymbolIndex::reached_files` says read a moved
  row, and leaves every other file out (`refactor.rs`, `checked_creating`). Each output is filed in the
  server's session, so the second reader of a file reuses it. The workers were declined: a worker
  keeps its own session, so two readers of one file would check it twice, and the count bound is one
  check per reached file. Cost: one key and one count per distinct error of a file that has any. The
  counts come from an untrusted file, and a raised count can only let through an edit that adds an
  error, which `nvs check` reports. Fallback: a moved graph row or attribute, a created file and a
  reader with unrecorded uses check every file of every reader.
- **`nvs code` trusts the stamp, as the editor does** (stage 9). `load_by_content` and `Check` are
  gone. A stamp is recorded only for a file more than two seconds older than the read, so a write in
  the same clock tick is always hashed. A file given new content at its old size and then an old time
  by hand is trusted until it changes again, which `rule:tooling/nvs-code-answers-about-the-project`
  states. The load parses no file: a changed file's old rows wait in `rows_before`, its owner's turn
  parses it once, and `reach_moved` queues the readers after that turn.
- **`nvs check` of a whole tree is one analysis, and keeps no `Session`** (stage 9). `nvs check <dir>`
  checks the directory as one program: its generated entry requires every file no other file requires
  (`Program::entry`, `rule:testing/a-directory-of-programs-is-one-test-program`). So every entry under
  the directory is in one graph, each file is read and parsed once, and each body is checked once.
  `check_command.rs`'s directory test pins one read per file. A `Session` would also record each
  file's reads, and a one-shot check never asks for them again, so it was declined as more work for
  the same result. `nvs check <file>` is one entry and one analysis too. The graph side of the count,
  several entries over one library asked through one graph, is
  `a_whole_tree_check_of_many_entries_checks_each_body_once`. Fallback: none needed.

**Declined, for the rule's list in stage 2:**

- **A coarse invalidation: dropping every cached result a changed file is related to.** It is what the
  index's `queue_whole` does now, and it costs the whole tree for a close.
- **One cache shared by every worker behind a lock.** A lock on the analysis path costs every analysis
  latency to save memory (`rule:ide/the-server-is-synchronous`).
- **Check outputs on disk.** Their ids belong to one process, and an untrusted file would then decide
  which errors `nvs code` sees.
- **`nvs code` asking a running language server.** It adds a local socket that answers about the source,
  and the index file already carries what it needs.
- **`nvs check` reading the index file.** It is the authoritative report.
- **Eager recomputation on a change.** Work done for a request that never comes is work the rule exists to
  remove, and it is what a burst multiplies.
- **A key per body.** The rule already declines it, and one file's check is a few milliseconds.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`, and
the session ends `BLOCKED <the stage> not landed in two sessions`. A whole-program table that cannot be a
fold takes its fallback and goes to `### Backlog` with what blocked it. No figure of time and no peak
holds the goal open; the counts and `steady-edits`' growth bound do.

**Lanes.** Stage 1 touches only `crates/nvs-cli/src/code.rs` and its tests, and can run as a side goal now.
Stage 11's editor half (`badges.ts`, `kinds.ts`, `kinds.test.ts`) shares no file with any other stage and
can run beside it. Stages 4 to 10 share `session.rs` and `graph.rs` and run in order. Stages 5 and 6 share
`crates/nvs-types/src/check.rs` and run in order. Stage 11's memory items need `allocator-returns-memory`
landed: `Cargo.toml` names `mimalloc`.

**Website.** `fixed` entries for: `nvs code rename` refuses a file that changed while it ran; `nvs lsp`
follows files changed on disk; `nvs lsp` costs only what a closed file changed; `nvs lsp` starts on an
unchanged project without analysing it again; `nvs code` checks only what a rename reaches; `nvs serve`
checks a shared library once per reload; the VS Code extension redraws file badges at once. They go in
stage 12.
**As built (stage 12): the badge entry names `tools:editor/nvs-lsp`, not the extension.** `--check
changes` judges a feature by its Rust, `.nvst` and package tests, and the extension's redraw is
pinned by `kinds.test.ts`, which no `covers:` marker reaches. The server's watcher is what makes the
letter follow a disk change, so the entry says that and names the server. The goal's editor tests
`an_unchanged_close_parses_and_checks_nothing`, `a_body_edit_on_disk_to_a_closed_file_checks_that_file_alone`,
`a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work`,
`a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher` and
`a_settle_republishes_only_the_open_documents_whose_diagnostics_changed` now carry
`covers: tools:editor/nvs-lsp`. `tools:cli/profiling` has an `unseen` record: its covered runner test
moved with the watched run's stop flag. Fallback: none needed.

## Stages

### 1. a rename refuses a file that changed after its analysis read it, and nvs code names the files with errors

**Split:** none. The rename items share `code.rs` and `refactor.rs`. The error items share `code.rs` and
`crates/nvs-lsp/tests/index.rs`, and go after them.

- [x] `crates/nvs-cli/src/code.rs:2856`: `a_rename_refuses_a_file_that_changed_after_its_analysis_read_it`
  in the test module. It opens a project, plans a rename, writes new text to one rewritten file, commits,
  and asserts the error names the file and no file changed. Run once by name and seen to fail.
  `rule:ide/a-refactoring-checks-its-edit-before-it-writes`
- [x] `crates/nvs-lsp/src/refactor.rs:122`: the plan carries the content digest the analysis read for each
  file it rewrites. Landed as `SymbolIndex::read_digest`, read by `nvs code`'s `snapshot`: every write
  verb goes through `planned`, and not every one through `refactor::checked`.
- [x] `crates/nvs-cli/src/code.rs:687` and `code.rs:2554`: `snapshot` takes the analysis's text, and
  `committed` hashes every file against its digest before it writes any, as § *Standing decisions* says.
  The test passes, run once by name.
- [x] `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:1`: one sentence that a write is
  refused when a file changed after the analysis read it.
- [x] `crates/nvs-cli/src/code.rs:632`: the warning names the files and `--json` lists them, as
  § *Standing decisions* says. `crates/nvs-cli/src/code.rs:2856`:
  `the_error_warning_names_the_files_that_have_errors`, run once by name.
  `rule:tooling/nvs-code-answers-about-the-project`
- [x] `crates/nvs-lsp/tests/index.rs:834`: `a_plain_test_file_beside_its_bootstrap_has_no_errors_in_the_workspace_index`
  on a generated module whose tests folder holds a bootstrap and plain test files, and
  `two_loads_of_an_unchanged_tree_flag_the_same_files_with_errors`, which loads the tree twice through
  `workspace_from` (`crates/nvs-lsp/src/server.rs:2962`) and compares the flagged paths. Run once by name.
  Where one fails, the cause is found and fixed at `crates/nvs-lsp/src/document.rs:1222` or
  `crates/nvs-lsp/src/index.rs:2652`, as § *Standing decisions* says.
  `rule:ide/an-autoloaded-file-borrows-its-programs-map`

### 2. the change graph is written as a rule, with what it declines

**Split:** none. One fragment and the edits to the fragments it replaces.

- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:1`: the rule, added as
  [doc-style.md](../agent/doc-style.md) says a fragment is added. It states the six points of the user's
  call, the unit, the recorded reads, the folds, pull and early cutoff, the threads, what is on disk and
  who reads it, the bound every way a change arrives is held to, the memory per file, and the Declined list
  of § *Standing decisions*.
- [x] `docs/rules/ide/the-index-is-incremental-and-persistent.md:18`: *Five caches* says they are the
  graph's tables and cites the new rule. Its reach table stays, as the cutoff of a row.
- [x] `docs/rules/ide/the-server-is-synchronous.md:18`: the workers compute the graph's results and return
  them.
- [x] `docs/rules/config/opcache-revalidation-is-system-class.md:20`: with `incremental`, a server keeps
  one graph for all its programs.
- [x] `docs/rules/tooling/nvs-code-answers-about-the-project.md:1` and
  `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md:30`: the cost of a call and of a
  rename's check, as the graph makes it. `bun nv rules --check` is green.

### 3. the counted tests of every way a change arrives exist and fail on today's code

**Split:** the reading of stage 3's first item goes to a `reader` subagent: why a warm start's waiting
entries are dispatched at `index.rs:1280` with `planned=0`. The session writes the tests.

- [x] Reproduce once: `bun nv lsp-start --copies 6 --cold`, then `bun nv lsp-start
  .agent-tmp/lsp-start/tree`, then `bun nv lsp-start --copies 12` with 10 closes. `bun nv relink --build`
  first if the release binary is older than `crates/`. The `index work:` lines and the warm start's cause,
  in two or three sentences, go in `### State`. `rule:ide/the-index-is-incremental-and-persistent`
- [x] `crates/nvs-lsp/tests/incremental.rs:1183`: `a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work`
  and `a_warm_start_parses_each_file_at_most_once`, through the server's start path with its workers.
- [x] `crates/nvs-lsp/tests/incremental.rs:528`: `an_unchanged_close_parses_and_checks_nothing`,
  `a_body_edit_on_disk_to_a_closed_file_checks_that_file_alone` and
  `a_surface_edit_on_disk_to_a_closed_file_checks_only_the_files_it_reaches`.
- [x] `crates/nvs-lsp/tests/incremental.rs:578`:
  `every_way_a_change_arrives_checks_each_changed_file_once_and_the_files_whose_read_rows_moved`, one
  table of the ways § *Standing decisions* lists for the editor, and
  `changes_during_a_run_check_no_more_than_the_same_changes_settled_one_by_one` and
  `an_in_flight_result_whose_reads_did_not_move_is_kept`.
- [x] `crates/nvs-lsp/tests/progress.rs:122`: `a_surface_edit_on_disk_reaches_workspace_symbols_through_the_watcher`.
- [x] `crates/nvs-lsp/tests/refactor.rs:149`: `a_rename_parses_each_file_once_and_checks_only_the_files_its_edit_reaches`,
  `a_list_of_renames_checks_each_reached_file_once` and
  `a_query_on_an_unchanged_tree_with_an_index_file_checks_nothing`, reading the `Work` counts of the
  call's index.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:352`:
  `two_programs_over_one_library_check_each_changed_library_file_once_per_reload`, reading the `program
  reloaded` record's counts.
- [x] Each test carries `#[ignore = "fails until one-change-graph stage <n>"]` with the stage its check
  names. `cargo test --test incremental -- --ignored`, `--test progress`, `--test refactor` and `--test
  incremental_reload` with `-- --ignored` run once each and show every new test fails.

### 4. the graph owns parses, rows and check outputs, and revalidates recorded reads

**Split:** none. The keystone is one module and its callers in `session.rs`.

- [x] `crates/nvs-lsp/src/graph.rs:1`: the graph, with the queries of § *Standing decisions*, marks,
  recorded reads and pulled revalidation with early cutoff. `ParseCache`, `CheckCache` and `Surfaces`
  become its tables. `docs/rules/ide/one-change-graph-answers-every-caller.md`
  - [x] `Graph` owns `ParseCache`, `CheckCache`, the reads per file and the interner.
  - [x] `Graph::mark` and `marked`; the request that loads a file clears its mark.
  - [x] `Graph::recomputed` names each file checked again and its first moved read.
- [x] `crates/nvs-lsp/src/session.rs:133`: `Session::check` and `check_all` ask the graph, and
  `crates/nvs-lsp/src/file_key.rs:73`'s key is the recorded reads.
  - [x] `Session` is `pub type Session = crate::graph::Graph`.
  - [x] `Surfaces::key` became `record` and `moved`, one 32-byte hash per read.
- [x] `crates/nvs-lsp/src/workers.rs:593`: a worker computes the results the graph sends and returns them.
  - [x] A job carries the reads the server's graph recorded for the files its part names.
  - [x] A worker returns each output's reads with its `Found`, and the server files them.
  - [x] A worker's session keeps no reads past its job.
- [x] `crates/nvs-lsp/tests/graph.rs:1`: `a_change_marks_its_file_and_computes_nothing`,
  `an_unchanged_read_keeps_its_result`, `a_body_edit_recomputes_its_own_file_and_reaches_no_reader`,
  `a_surface_edit_recomputes_only_the_files_whose_read_rows_moved` and
  `a_row_that_moved_back_keeps_every_reader`, `a_new_method_reaches_no_reader_of_the_classs_other_members`
  and `a_rebuild_of_the_type_table_never_blocks_a_request`, run once by name.
  - [x] The first six, run once by name: all pass.
  - [x] `a_rebuild_of_the_type_table_never_blocks_a_request`, run once by name.
- [x] `crates/nvs-lsp/src/session.rs:118`: the rebuild into a new table on the workers, and the one-step
  move.
  - [x] The graph keeps a second interner while a rebuild settles, and requests read the first.
  - [x] The move to the new table is one assignment once every file of the scope is checked into it.
- [x] `cargo test --test incremental a_cached_analysis_reports_what_a_fresh_one_does` runs once and passes.

### 5. signatures and the class graph are folds of per-file parts the graph keeps

**Split:** a `reader` subagent lists, first, every table `check_program_partial`
(`crates/nvs-types/src/check.rs:214`) builds over all files, with its anchor and what one file
contributes. The session writes the folds.

- [x] `crates/nvs-types/src/partial.rs:1`: a file's part of the signatures is a query with its recorded
  reads, and the fold runs again only when a part's shape moved.
  - [x] `signatures.rs`: `build_signatures` is `seeded`, `collect_file` per file and `mark_program`.
  - [x] `partial.rs`: `fold_signatures` keeps each part and the fold, and patches a part of the same shape.
  - [x] `graph.rs`: `Graph::check` marks a part stale from its recorded reads (`part_keys`).
- [x] `crates/nvs-types/src/check.rs:214`: `check_program_partial` takes the folded signatures.
- [x] `crates/nvs-lsp/tests/graph.rs`: `a_body_edit_collects_only_its_own_files_signature_part_and_folds_nothing`
  and `a_member_edit_rebuilds_only_its_own_files_signature_part`, run once by name, and the equivalence
  test once.
- [x] `crates/nvs-hir/src/hierarchy.rs:474`: a file's part of the class graph (its `PendingLinks`) is kept
  with its recorded reads, and `resolve_recording` runs again only when a part moved; `check_program_partial`
  and the module build take the kept graph.
  - [x] `hierarchy.rs`: `collect_links` records each file's part, and `resolve_kept` resolves only a
    part that no longer holds, and returns the kept fold when no part moved.
  - [x] `requires.rs`: the walk passes `Parses::kept_links` to `resolve_kept`.
  - [x] `parse_cache.rs`: the cache keeps the parts and frees a file's part when it leaves the tree.
- [x] `crates/nvs-lsp/tests/graph.rs`: `a_body_edit_resolves_no_class_graph_part`, run once by name, and
  the equivalence test once.

### 6. routes, commands, links and the other whole-program tables are folds the graph keeps

- [x] `crates/nvs-types/src/check.rs:214`: the routes, commands, links and codec tables are folds of the
  file rows `FileOutput` already holds, as stage 5's list names them.
  - [x] the route and command tables' passes are kept with a stamp per file's rows, counted by
    `CheckCache::table_folds`
  - [x] the links are a per-file query: each file's link records and diagnostics kept while its output,
    the route fold and the signatures it read are unchanged
  - [x] the codec call sites are a fold, or take the fallback
- [x] `crates/nvs-lsp/src/diagnostics.rs:1`: `unused_uses` is a per-file query, and `copy_warnings` a fold.
- [x] Each table that took its fallback is named in `### Backlog` with what blocked it.
  - [x] the codec passes
  - [x] `unused_uses` and `copy_warnings`, if they take it
- [x] `crates/nvs-lsp/tests/graph.rs:1`: `a_body_edit_folds_no_whole_program_table` and
  `a_route_edit_folds_only_the_route_table`, run once by name, and the equivalence test once.
  - [x] both tests written and passing for the route and command tables, and the oracle passes
  - [x] each extended to the links and codec tables as they become folds
  - [x] each extended to `unused_uses` and `copy_warnings`

### 7. the editor's open, edit, close, disk change and start ask the graph

- [x] `crates/nvs-lsp/src/server.rs:3738`: the registration adds `**/*.nvs`, and the function is renamed.
  `crates/nvs-lsp/tests/completion_files.rs:768` asserts the glob is among the watchers.
  `rule:ide/one-server-two-thin-clients`
- [x] `crates/nvs-lsp/src/server.rs:557` and `server.rs:588`: a watched `.nvs` change of a closed file and
  a `didClose` mark the file in the graph. An open file's watched change is ignored.
- [x] `crates/nvs-lsp/src/index.rs:984`: `refresh` marks and queues nothing itself. The idle turn's
  request settles the scope through the graph.
  - [x] the parse cache keeps each read file's text and stamp, and the editor's map takes it
  - [x] a mark forgets the text, so the next analysis reads the file
  - [x] a closed file's refresh marks it, and `revalidate` queues its owner for that file alone
  - [x] the readers its moved rows reach wait once the owner's turn is over
- [x] `crates/nvs-lsp/src/index.rs:787` and `crates/nvs-lsp/src/disk_index.rs:238`: a start loads digests,
  rows and recorded reads, and a warm start revalidates them. The format stays at 7: see
  `## Standing decisions`, "A warm start parses the graph that checks a changed file".
- [x] Stage 3's warm start, close and disk tests, the table test and the watcher test lose their
  `#[ignore]` and pass, run once by name.

### 8. changes during a run join it, and the index keeps no invalidation of its own

- [x] `crates/nvs-lsp/src/index.rs:1444`: a returned result is kept when its recorded reads are still
  green, and counted once. `file_parts`'s stale discard goes.
- [x] `crates/nvs-lsp/src/progress.rs:154`: a change during a run joins it, and a change that needs
  nothing starts no run.
- [x] `crates/nvs-lsp/src/index.rs:1597` and `index.rs:1689`: `reached_entries`, `queue_whole` and
  `queue_part` are deleted, and the `Postings` maps stay only where a query (`refs`, `unused`) reads them.
  Took its fallback: § *Standing decisions*, "The index keeps its reach", and `### Backlog`.
- [x] Stage 3's two burst tests lose their `#[ignore]` and pass, run once by name.
- [x] `bun nv lsp-start --copies 12` with the 10 closes, burst and spaced. The figures go in the commit
  body.

### 9. nvs code and nvs check ask the graph

**Split:** none. `refactor.rs` and `code.rs` go first, then `main.rs`.

- [x] `crates/nvs-lsp/src/refactor.rs:122`: `checked_creating` asks the graph for "before" and "after" as
  § *Standing decisions* says, on the workers. `rule:ide/a-refactoring-checks-its-edit-before-it-writes`
- [x] `crates/nvs-cli/src/code.rs:630`: a list of renames applies every rewrite before one check.
- [x] `crates/nvs-lsp/src/server.rs:2962`: `workspace_from` parses only the files whose stamp or
  digest moved, on every core, takes the other files' rows from the index file, and revalidates the
  loaded reads. `crates/nvs-lsp/tests/refactor.rs:149`:
  `a_query_parses_only_the_files_whose_stamp_or_digest_moved`.
- [x] `crates/nvs-cli/src/main.rs:1127`: `front_end` builds the graph once for every entry it checks.
  `crates/nvs-lsp/tests/graph.rs:1`: `a_whole_tree_check_of_many_entries_checks_each_body_once`.
- [x] Stage 3's three refactor tests lose their `#[ignore]` and pass, with the new test, run once by name.

### 10. nvs serve's reload and nvs test --watch ask the graph

- [x] `crates/nvs-cli/src/script.rs:664`: `fronts` goes, and every program's compile asks one graph. Every
  stop point calls `edits-at-speed`'s `Compiler::outdated`, and none is written again.
  `front_for` and `keep_front` (`script.rs:865`, `script.rs:880`) go with it.
  `rule:config/opcache-revalidation-is-system-class`
- [x] `crates/nvs-cli/src/script.rs:1620`: before a swap, every file the program read is compared with
  the disk, including each file whose result the graph kept. The graph's revision never replaces that
  compare in `nvs serve`, so a production deploy is exactly as safe as before. `edits-at-speed`'s
  `the_swap_compares_every_file_the_program_read_with_the_disk_including_reused_results` keeps passing.
- [x] `crates/nvs-cli/src/script.rs:653` and `crates/nvs-cli/src/cache/per_file.rs:165`: `kept` keys its
  pieces by the graph's digests. Decided against: § *Standing decisions*, "`kept`'s pieces stay keyed by
  their function keys".
- [x] `crates/nvs-lsp/src/graph.rs:1`: the compact result, and the freeing of a tree and check output no
  later request reads. `crates/nvs-cli/tests/incremental_reload.rs:377`:
  `a_server_keeps_no_trivia_or_syntax_index_of_any_file`. As built: § *Standing decisions*, "under
  `nvs serve` a later request reads every file's tree and check output".
- [x] `crates/nvs-cli/src/runner.rs:231`: `nvs test --watch` asks the graph, selects the tests whose
  program read a moved file, and stops a run at the next test. `crates/nvs-cli/tests/test_watch.rs:1`:
  the three tests of the `test-watch` check, run once by name.
- [x] Stage 3's reload test loses its `#[ignore]` and passes, and `incremental_reload.rs:267`,
  `incremental_reload.rs:283` and `incremental_reload.rs:377` still pass, run once by name.

### 11. the memory is stated and bounded, and the editor sends only what changed

Gate: `Cargo.toml` names `mimalloc` (`allocator-returns-memory` landed), for the first two items.

**Split:** the editor half (`badges.ts`, `kinds.ts`, `kinds.test.ts`) goes to one writing subagent; the
session writes the rest. Their files are disjoint.

- [x] `bun nv lsp-start --copies 6 --cold`, then a warm start, then `--edits 160 --kind public`, on Windows
  and with `--linux`. The bytes per file and the peaks go in `crates/nvs-lsp/src/session.rs:1`'s module doc
  and the rule. A warm start peaks no higher than a cold one.
- [x] `tools/nv/cmd/lsp-start.ts:89`: `--warm <n>`, `--max-growth <MB>` and `--max-rise <MB>`, with a
  sample at the start of the edits, every fifty edits, at `--warm` and at the last edit, as
  `bun nv serve-mem` prints them. Each sample also prints the data folder's size on disk, so a long run
  shows disk growth beside memory. Run `steady-edits` on Windows and with `--linux`, lower `--max-rise`
  to the measured rise plus a quarter, and fix the owner of any growth it finds.
- [x] `crates/nvs-lsp/tests/incremental.rs:1067`: `the_session_interner_stays_bounded_across_settled_edits`,
  run once by name. If it fails, `session.rs:233` and the drop at `session.rs:149` change as
  § *Standing decisions* says.
- [x] `editors/vscode/src/kinds.ts:85`: the pure function that decides when a redraw fires `undefined`.
  `editors/vscode/test/client/kinds.test.ts:90` tests it, and `editors/vscode/src/badges.ts:105` calls it.
- [x] `crates/nvs-lsp/src/server.rs:904`: `republish_dimming` sends only where the hash moved.
  `crates/nvs-lsp/tests/publish.rs:159`: `a_settle_republishes_only_the_open_documents_whose_diagnostics_changed`,
  run once by name.
- [x] `crates/nvs-lsp/src/progress.rs:77`: `Run` keeps its start, and `progress.rs:203` adds `; took <n>
  ms`. `crates/nvs-lsp/tests/progress.rs:317`: `the_index_work_line_names_the_runs_duration_after_its_counts`,
  run once by name. `tools/nv/cmd/lsp-start.ts:247` still reads the counts.

### 12. the rules, the feature proofs and the website

- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:1` is reread against the code and says only
  what is true now. `docs/rules/ide/a-file-shows-what-it-declares.md:43` says the server watches `.nvs`
  files and states stage 11's redraw rule.
- [x] `docs/examples/tools/editor/nvs-lsp/about.md:1`,
  `docs/examples/tools/editor/the-vs-code-extension/about.md:1`, `docs/examples/tools/cli/nvs-code/about.md:1`,
  `docs/examples/tools/cli/nvs-check/about.md:1` and `docs/examples/tools/server/nvs-reload/about.md:1` are
  reread and say what changed, written to AGENTS.md § *Text an end user reads*.
- [x] `website/src/content/docs/tools/editor/index.mdx:1` and `website/src/content/docs/tools/cli/index.mdx:1`
  are reread and stamped (`bun nv site --stamp`).
- [x] `website/src/data/changes.json:1`: the seven `fixed` entries § *Standing decisions* names. Then
  `bun nv site --check stale`, `changes` and `review` green.
- [x] `bun nv proofs --owed --goal one-change-graph` names nothing.

### 13. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 11 are done.

- Stage 11's figures are in `crates/nvs-lsp/src/session.rs`'s § *What it costs* and the rule's
  memory paragraph. On 486 files: warm 64.8 MB private (Windows) and 56.3 MB anonymous (Linux), peak
  136 MB on both; cold 400.5 MB private and 357.7 MB resident, peak 1185 MB paged and about 960 MB
  resident. On 972 files, cold peaks 2002 MB (Windows) and 1812 MB (Linux).
- `steady-edits` passed four times: cold and warm, on Windows and on Linux. Growth after edit 50 is at
  most 0.012 MB an edit, and the data folder stays at 12.9 MB. The check now starts `--cold` and
  bounds the rise at 10 MB (§ *Standing decisions*, "As measured (stage 11)").
- `--linux` relinked `nvs` on every run, because `nvs-cli`'s build script watches `.git/index` and each
  sync writes it. A relinked binary has a new build stamp, so the index file was always discarded and a
  Linux warm start could not be measured. `releaseBuildLine` in `tools/nv/lib/wsl-run.ts` now supplies
  `NVS_BUILD_COMMIT` and `NVS_BUILD_COMMIT_DATE`, and an unchanged tree builds nothing.
- The nightly's `docs` and `linux-aarch64` reds were already fixed on `main` (`50d6fc8a09`,
  `7df06f482b`).

### Next

Stage 12: the rules, the feature proofs and the website (`docs/goals/one-change-graph.md:798`).

- [ ] `docs/rules/ide/one-change-graph-answers-every-caller.md:85`: reread against the code. Its memory
  paragraph says `nvs serve` and `nvs test --watch` hold no full result at rest, but stage 10's
  "As built" keeps every file's tree and check output under serve. Say what is true now.
- [ ] `docs/rules/ide/a-file-shows-what-it-declares.md:43`: the server watches `.nvs` files, and the
  redraw rule (`redrawn` in `editors/vscode/src/kinds.ts`).
- [ ] `docs/examples/tools/editor/nvs-lsp/about.md:1` and the four other `about.md` files the stage names, then the two website pages stamped, then the seven
  `fixed` entries in `website/src/data/changes.json`, then `bun nv site --check stale`, `changes` and
  `review`, then `bun nv proofs --owed --goal one-change-graph`.

Tests that may go red at the gate: a test that counts an index load's `work.files.read` (the load
now counts the files it reads), a test that decodes an index file of format 7, a rename or move
test whose edit an error in a left-out file used to refuse, and a runner test that reads the
`--fail-fast` "not run" message (a watched stop now counts its tests as not run too).

### Backlog

- The index's reach took the fallback (§ *Standing decisions*, "The index keeps its reach"). To
  delete `reached_entries` and the use postings, the server's thread needs surfaces built from the
  index entries' own rows and keyed by path, not by an analysis's `SourceId`, so `Surfaces::moved`
  runs there. Then a change compares the reads of only the files posted under a moved row's name,
  and one definition of a file's reads serves both the workers and the index.

- The codec passes took the fallback (`partial.rs`, "the codec passes run when a declaration or a site
  moved"). Each pass reads every file's field sites for each call it checks, so a per-file fold needs
  the sites a call reached recorded per call. Today any moved declaration, a route's attribute among
  them, runs all five once.

- The copy warnings took the fallback (`graph.rs`, "an entry's warnings over the whole program are
  kept by key"). The ownership pass reads callees' bodies across files, so a per-file fold needs the
  bodies each function's warnings read recorded per function. Today a body edit anywhere in an
  error-free program computes the entry's copy warnings once. The unused-`use` warnings are keyed by
  every row, not by the extend blocks' rows alone, so a surface edit anywhere computes them once.

- The `nvs code` error count that moved by one between two runs on a real tree is not reproduced. A
  bootstrap with plain test files, and a cold, a writing and a reading load, all flag only the broken
  file (`crates/nvs-lsp/tests/index.rs`, `mod flagged`). The warning now names the files, so the next
  occurrence names the file to reproduce from. A flagged file `nvs check` reports clean is still a bug
  in the index.
