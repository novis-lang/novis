---
looper: 1
title: "every editor request costs what it reads, and a newer keystroke stops the work it outdates"
summary: "Reached when every interactive request of nvs lsp on a settled tree does the same work at 20 and at 160 files; references, implementation, rename, workspace/symbol and the hierarchies ask the change graph for what they read instead of settling the whole queue; a running request and the open file's check stop at the next unit when a newer edit or a cancel arrives and answer ContentModified or RequestCancelled; a request reads a revision, not one stat per file of its dependency graph; the server takes incremental text changes and offers semantic tokens by range and by delta; workspace/symbol searches a per-file name index; the VS Code extension keeps at most one nvs/redactions in flight, takes file kinds as a delta and watches its binary without polling; bun nv lsp-start --walk records the latency of fast navigation and typing on the large tree; and two hundred walks hold the server's memory flat after the hundredth, on Windows and on Linux."
context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/index.rs, docs/rules/ide/the-server-is-synchronous.md]
stages:
  - id: 1
    title: "the rules say a request costs what it reads and a newer message stops it"
    status: done
    context: [docs/rules/ide/the-index-is-incremental-and-persistent.md]
  - id: 2
    title: "bun nv lsp-start walks the large tree, and the counted tests exist and fail on today's code"
    status: done
    context: [tools/nv/cmd/lsp-start.ts, crates/nvs-lsp/tests/incremental.rs]
  - id: 3
    title: "a running request and the open file's check stop when a newer edit or a cancel arrives"
    status: done
    context: [crates/nvs-lsp/src/workers.rs, crates/nvs-lsp/src/progress.rs]
  - id: 4
    title: "requests that needed every file ask the change graph for what they read"
    status: done
    context: [crates/nvs-lsp/src/graph.rs, crates/nvs-lsp/src/calls.rs, crates/nvs-lsp/src/rename.rs]
  - id: 5
    title: "a request reads a revision, not one stat per file it depends on"
    status: done
    context: [crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/capabilities.rs]
  - id: 6
    title: "incremental text changes, semantic tokens by range and delta, and code lenses only where they moved"
    status: done
    context: [crates/nvs-lsp/src/capabilities.rs, crates/nvs-lsp/src/settings.rs]
  - id: 7
    title: "workspace/symbol searches a per-file name index"
    status: done
  - id: 8
    title: "the VS Code extension sends one request where it sent many, and polls nothing"
    status: done
    context: [editors/vscode/src/redactions.ts, editors/vscode/src/badges.ts, editors/vscode/src/shadow.ts, editors/vscode/src/extension.ts]
  - id: 9
    title: "two hundred walks hold the server's memory flat, and the walk's latency is recorded"
    status: done
    context: [tools/nv/cmd/lsp-start.ts]
  - id: 10
    title: "the feature proofs and the website"
    status: done
    context: [docs/examples/tools/editor/nvs-lsp/about.md, docs/examples/tools/editor/the-vs-code-extension/about.md, website/src/data/changes.json]
  - id: 11
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: flat-requests
    stage: 2
    name: "every interactive request on a settled tree does the same work at 20 and at 160 files, and opening a file of a settled tree checks nothing"
    run: [cargo, test, --test, walk]
    tests: [every_interactive_request_on_a_settled_tree_does_the_same_work_at_every_project_size, opening_a_file_of_a_settled_tree_checks_nothing]
    timeout: 1800
  - id: stops
    stage: 3
    name: "a newer edit stops a running request with ContentModified, a cancel stops it with RequestCancelled, and a newer edit stops the open file's check"
    run: [cargo, test, --test, walk]
    tests: [a_newer_edit_stops_a_running_request_with_content_modified, a_cancel_stops_a_running_request, a_newer_edit_stops_the_open_files_check]
    timeout: 1800
  - id: no-settle
    stage: 4
    name: "references, implementation and the hierarchies check only the files that name the symbol, and none of them waits for the whole queue"
    run: [cargo, test, --test, walk]
    tests: [references_check_only_the_files_that_name_the_symbol, no_request_waits_for_the_whole_queue]
    timeout: 1800
  - id: revision
    stage: 5
    name: "a request on a settled tree stats no file"
    run: [cargo, test, --test, walk]
    tests: [a_request_on_a_settled_tree_stats_no_file]
    timeout: 1800
  - id: sync
    stage: 6
    name: "the server applies incremental changes, answers semantic tokens by range and by delta, and asks for code lenses again only where they moved"
    run: [cargo, test, --test, walk]
    tests: [an_incremental_change_matches_the_full_text, semantic_tokens_by_delta_match_a_full_answer, code_lenses_are_refreshed_only_where_they_moved]
    timeout: 1800
  - id: symbols
    stage: 7
    name: "workspace/symbol visits the name index and loads no file"
    run: [cargo, test, --test, walk]
    tests: [workspace_symbol_loads_no_file_and_ranks_its_matches]
    timeout: 1800
  - id: extension
    stage: 8
    name: "the extension keeps one nvs/redactions in flight, applies file kinds as a delta, and watches its binary"
    run: [npm, --prefix, editors/vscode, run, "test:headless"]
    timeout: 1800
  - id: steady-walks
    stage: 9
    name: "four hundred walks hold the language server's live heap flat and its rise under the bound after the two hundredth, on Windows"
    run: [bun, nv, lsp-start, --copies, "16", --walk, "400", --warm, "200", --every, "10", --max-growth, "0.05", --max-rise, "22"]
    timeout: 5400
  - id: steady-walks-linux
    stage: 9
    name: "four hundred walks hold the language server's live heap flat and its rise under the bound after the two hundredth, on Linux"
    run: [bun, nv, lsp-start, --linux, --copies, "16", --walk, "400", --warm, "200", --every, "10", --max-growth, "0.05", --max-rise, "25"]
    timeout: 5400
  - id: proofs
    stage: 10
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, editor-at-speed]
    timeout: 600
  - id: close
    stage: 11
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, editor-at-speed]
    timeout: 900
---

# every editor request costs what it reads, and a newer keystroke stops the work it outdates

## Why

The user wants the editor to be fast at any project size: a developer who types fast, jumps between
files and asks for hover, completion, references, renames and code actions in quick succession never
waits. `one-change-graph` makes a change cost what it reaches. These are the places where an editor
request still costs the project, or waits for work that a newer keystroke has already outdated. They
are read from the code, not measured: the graph they build on does not exist yet.

- **A running request is never stopped.** One thread answers in order
  (`docs/rules/ide/the-server-is-synchronous.md:6`, `crates/nvs-lsp/src/server.rs:299`). `$/cancelRequest`
  reaches only a request that has not started (`server.rs:637`, `server.rs:527`). ContentModified is
  answered only to a request still queued behind a newer edit (`server.rs:419`).
- **Seven requests wait for the whole queue.** References, implementation, rename, `willRenameFiles`,
  `executeCommand`, workspace/symbol and the call and type hierarchies are in `needs_every_file`
  (`server.rs:745`). They run `index.settle`, which blocks the one thread until every worker drains
  (`server.rs:450`, `crates/nvs-lsp/src/index.rs:1149`). After a surface edit, one "find references"
  holds every hover and completion behind a whole-tree run.
- **Every request stats the open file's dependency graph.** `documents.analysed`
  (`crates/nvs-lsp/src/document.rs:506`) reuses an analysis only after one `stat` per file the analysis
  read. For an entry file that is every file of the program.
- **The open file's check runs on the one thread and cannot be stopped** (`server.rs:956`). A keystroke
  that arrives during it waits for the whole check.
- **The whole text moves on every keystroke.** The server announces full sync
  (`crates/nvs-lsp/src/capabilities.rs:185`), and semantic tokens are offered for the full file only,
  with no range and no delta (`capabilities.rs:317`, `server.rs:1482`).
- **workspace/symbol walks every declaration and lowercases each name per query, then loads every
  matching file** (`index.rs:2004`, `server.rs:1736`). The symbol picker sends one query per keystroke.
- **Code lenses are asked for again after every settle**, and each answer opens the debug index and
  hashes the file's text (`server.rs:2655`).
- **The extension sends one `nvs/redactions` per keystroke, with no limit on how many are in flight**
  (`editors/vscode/src/redactions.ts:109`, `redactions.ts:240`). Each one queues ahead of the hover the
  developer is waiting for. `nvs/fileKinds` returns the whole workspace's list each time
  (`editors/vscode/src/badges.ts:82`). The extension polls its binary every second
  (`editors/vscode/src/shadow.ts:34`, `shadow.ts:366`).

## Standing decisions

**The user's calls.** The language server and the VS Code extension get every benefit the reload path
gets. Fast typing and fast moving between files and requests must stay fast at any project size, under
the same rule as a reload: newer work stops the work it outdates. Memory stays steady over long
periods (the user, 2026-11-30).

**The session's calls, unconfirmed by the user, each with its fallback:**

- **The server stays synchronous** (`rule:ide/the-server-is-synchronous`): one thread, no lock on the
  analysis path. Speed comes from doing less on that thread and stopping early, never from a second
  thread that answers.
- **A newer message stops running work at the next unit.** The one thread checks for a newer message at
  each stop point: between two results a request's settle files, after that settle, before an edit's
  analysis and between that analysis and its publish. It moves what the channel holds into the backlog,
  keeping the client's order. A newer `didChange` stops a whole-tree request with ContentModified
  (-32801), and a `$/cancelRequest` for it stops it with RequestCancelled (-32800). A newer edit of the
  same document stops an edit's analysis, and the newer edit runs it. VS Code asks again for what it
  still needs. A stopped settle keeps every result it filed. Cost: one non-blocking channel read per stop
  point. Stage 3 decided the unit of an edit is its whole analysis, not one function: a file checks in
  milliseconds and the graph keeps one output per file, so a per-function stop would need a second unit
  of caching (the rule's Declined list). Stage 4's per-file reads add the stop between the files a
  request reads. Fallback: none needed.
- **No request waits for the whole queue.** `needs_every_file` is gone (stage 4). References,
  implementation, rename and the hierarchies settle only the waiting entries whose files the index
  posts under the name's last segment, and its class's for a member (`SymbolIndex::settle_names`,
  `by_short`). The posting is the check's recorded used and missed names, so a waiting file whose text
  did not change is reached exactly when one of its uses could resolve to the name. Cost: one posting
  per used or missed name of each indexed file. Three cases still settle the whole queue: a method
  named with `__`, which can run with no use written; any request while an entry whose own file is not
  indexed waits, such as a first build, on the workers; and `workspace/executeCommand`, whose engine is
  `nvs code`'s. workspace/symbol settles nothing, because it reads declarations alone, and stage 7
  gives it the name index. `nvs/checkWorkspace` stays a whole-tree request, because a developer asked
  for the whole tree. A request's `count.work` line ends where the loop next settles on an idle turn,
  and that work is logged as `idle`, so a test's count is the request's own work.
- **A request reads a revision.** The graph has one revision number, raised by every change it learns
  of: an edit, a watched change from the editor, or the server's own watcher. A kept analysis is reused
  when the revision of every file it read is unchanged, which costs no `stat`. A change on disk reaches
  the graph through `workspace/didChangeWatchedFiles`, which `one-change-graph` stage 7 registers for
  `**/*.nvs`. A client that cannot register watched files gets a server-side `notify` watcher over the
  same paths, with the event rules of `edits-at-speed`. The registration gains `**/nvs.toml`, because a
  kept configuration tree read it and a revision must cover every path a kept result read (stage 1's
  rule says so). Cost: one more watcher pattern. Fallback: none needed. Stage 5 made the number the
  store's (`Documents::raise`), one for every file, because every edit, open and close already empties
  the kept analyses. A per-file revision would only matter if a watched change kept them, and none does. Stage 5's watcher
(`crate::watcher::Watched`) is one recursive `notify` watch of the root plus a forwarding thread that
moves the client's messages and the watcher's bursts into one channel, which the loop reads in place of
the client's. So the loop and every stop point stay one receiver. A rescan or a watch error sends a
notification with no changes, which still raises the revision. Cost, only where the client cannot
watch: two threads and one recursive watch. Fallback: a `select!` on a second receiver at each read.
- **A path is resolved once per revision** (stage 5). A request names its document by the path its URI
  spells, and the index keys files by canonical path, so each lookup was one `canonicalize`. The
  server thread keeps each resolved path's key until the next raise (`document::key_of`), and the index's
  per-file readers look a key up as it is first. Cost: one pair of paths per distinct path asked, at most
  one per file, freed at every raise. A path that is its own key is not kept, because it may be a file
  not yet created. Fallback: pass the open document's stored key through every reader by hand.
- **Incremental sync.** The server announces `TextDocumentSyncKind::Incremental` and applies each range
  to its copy of the text. The parse stays whole-file: one file parses in milliseconds, and an
  incremental parser is a second parser to keep correct. `an_incremental_change_matches_the_full_text`
  compares the applied text with the client's after random edits. Fallback: none needed.
- **Semantic tokens by range and by delta.** VS Code asks for the visible range first and then the full
  file by delta. The server keeps one previous answer per open document to compute the delta. Cost: one
  token array per open document.
- **Code lenses only where they moved.** The hash of the last lens answer sent is kept per open
  document, and `workspace/codeLens/refresh` is sent only when one of those hashes moved. Stage 6
  hashes the answer, not what it read: the answer is what the client shows, and a hash of the inputs
  would need every reader to name them. The check runs after an edit's analysis, once no keystroke
  waits out the debounce, and on a turn at rest after a settle (`refresh_moved_lenses`). Cost: one
  lens answer per open document with lenses, at each of those turns. Fallback: none needed.
- **workspace/symbol searches a name index.** Each file's part holds its declarations with the name
  folded once. The fold is one sorted table. A query is matched against it without allocation, and its
  ranges come from the rows, so no file is loaded. It answers the best 256 matches by rank, the limit
  rust-analyzer uses by default, because the picker shows a short list and re-asks on every keystroke.
  Fallback: if a test shows the picker needs more, 1,024. Stage 7 ranks the same name, then a prefix,
  then a name that contains the query, and nothing looser: VS Code matches the list it gets by
  subsequence itself, and `nvs code find` reads the same `matching` with no limit, where a subsequence
  match would list names that do not contain the text. Each declaration keeps its name's start and end
  as line and column in UTF-8, UTF-16 and UTF-32 (`index::NamePlace`), written to the index file
  (format 9). Cost: 32 bytes and one folded string per declaration.
- **Completion reads a type table the index keeps.** A bare name's list offers every type, so a scan of
  every file's declarations visits the whole index on each keystroke. The index keeps one table of type
  rows, changed where a file is filed or dropped, and completion reads it. The list still holds every
  type: that is its answer, and its size is the project's types, not its files. Cost: one row per
  declared type. Fallback: cap the list at 256 with `isIncomplete`, if the walk shows the list itself
  is the cost.
- **`nvs.lsp.debounce` stays 150 ms.** It decides when red underlines appear while a word is half typed,
  not how fast a request is answered. A request already cuts it short (`server.rs:435`).
- **The extension sends one request where it sent many.** `nvs/redactions` keeps at most one in flight
  per document. A keystroke during it marks the document, and the latest text is asked for when the reply
  arrives. There is no timer (`editors/vscode/src/inflight.ts`). `nvs/fileKinds` takes `{since}`, the
  revision the extension last applied, and answers `{revision, full, changed, removed}`. The server keeps
  the one list it last sent (`file_kinds::Sent`, one entry per badged file); a `since` it does not hold
  gets the whole list, and a request with no params still gets the bare array. It still makes one pass
  over the index per answer: the wire and the client's redraw are what shrink. The client keeps one
  `nvs/fileKinds` in flight as well. Stage 8 watches the binary with Node's `fs.watch` on its
  directory, not VS Code's watcher: `shadow.ts` imports no `vscode` so the headless tier tests it, and
  a watch on the file ends when a build replaces it. An event for the binary's name starts a 300 ms
  wait, then two equal stamp readings fire the restart. A directory that cannot be watched (some
  network and WSL mounts) falls back to the 1-second poll. Fallback: none needed.
- **The tests count, never time** (`rule:testing/perf-two-mechanisms`). The work counters of
  `nvs_diagnostics::work` (files parsed, checked and stat'ed) gain index entries visited and files loaded.
  `every_interactive_request_on_a_settled_tree_does_the_same_work_at_every_project_size` runs hover,
  completion, signatureHelp, definition, typeDefinition, documentHighlight, documentSymbol, codeAction,
  codeLens, inlayHint, semantic tokens by range and delta, foldingRange, selectionRange, documentLink,
  prepareRename, `nvs/redactions` and `nvs/regions` on generated trees of 20 and 160 files under
  neutral names, and compares the counts.
- **`bun nv lsp-start --walk <n>` records latency as a note.** Each walk opens the next of 200 files of
  the `--copies` tree. On each it asks documentSymbol, semantic tokens, code lenses and inlay hints. Then
  it asks hover, documentHighlight, codeAction and definition at 20 positions. Then it types 30
  characters into a method body with a completion after each. It prints each method's median, 95th and
  99th percentile and the work counts. The counts are the figures to compare
  (`rule:testing/bench-counters`). `--warm`, `--max-growth` and `--max-rise` come from
  `one-change-graph` stage 11. `--copies 16` is the tree `edits-at-speed` serves.
- **The memory bounds** (stage 9, decision d23's option 1, which the user chose on 2026-12-02).
  `--max-growth 0.05` per walk, as `one-change-graph`'s `steady-edits` has it, and `--max-rise 50`
  MB, on Windows and on Linux. Both are measured from walk 100 (`--warm 100`): `lsp-start` bounds the
  rise from walk `--warm`, and prints the rise from the start beside it. The server first fills to the
  whole project's session, in two steps: walk 24 collects every file's signatures, and by about walk 75
  every file is checked. That fill is O(project), not O(walks): from a warm start, at rest, 698 MB on
  Windows and 853 MB on Linux on `--copies 16`, the parses and checked outputs `crate::session` keeps
  so no file is checked again. The 210/240 MB d22 assumed was read after a cold index, whose heap held
  most of it already. `--every 10` samples every ten walks, so a run shows a transient. A sample waits
  until the server handled the walk (a04c77ab2f) and, at rest, gave its freed memory back
  (517e5ce49c). The bounds are never raised. d24's option 1, which the user chose on 2026-12-02: the
  walk cycles 200 files, so walks 100 to 200 each open a file first. Each run makes 400 walks, and
  the growth and the rise are measured after walk 200 (`--walk 400 --warm 200`), once every file was
  opened once. The bounds stay as they are. If both systems are green, that is the check. Stage 9
  gets one more session for it. Fallback: find the state a first open adds.
  That session's runs were red on growth with every store's count flat. d25's option 1, which
  the user chose on 2026-12-02: one more session samples mimalloc's process-wide heap beside RSS. A flat heap means the
  growth is the allocator's, and the check reads the heap; a growing heap is found and fixed.
  That session found the heap flat. The server's live bytes, summed over every thread
  (`nvs_runtime::budget::held_outside_cores`), moved 469.7 to 469.9 MB on Windows and 480.0 to
  480.8 MB on Linux from walk 200 to 400, while mimalloc's committed bytes rose with RSS. So the
  growth is pages the allocator keeps. The server logs both figures with its rest line, and
  `--max-growth 0.05` bounds the live heap's growth. `--max-rise` still bounds the private bytes,
  lowered to the measured rise plus a quarter: 22 MB on Windows (17.6 measured) and 25 MB on Linux
  (13.8 to 19.6 over three runs). Cost: one relaxed add per mebibyte a thread that is not a core
  moves, and one per thread end; a core of the HTTP server pays nothing more.
- **Test cost is budgeted.** This goal's new Rust tests add at most 30 s to a debug `cargo test` in
  total. Every tree a test generates has at most 200 files, and lives in memory where the test allows.
  "The same work at every size" is proven by exact counts at two small sizes, 20 and 160 files, because
  a count is exact at any size. `steady-walks` and `steady-walks-linux` run `bun nv lsp-start` on the
  large `--copies 16` tree once, as stage 9's acceptance check. They are never a CI step and never
  `floor: true`.
- **A file's first open on the server's thread checks that file once** (stage 11). The workers check
  the tree in sessions of their own, freed once the queue empties, and their outputs name types in
  their own interners, so none can move to the server's session. The first open of a file checks it
  alone, the same at 20 and at 160 files, and a reopen checks nothing: the server's session holds
  it. VS Code asks for semantic tokens and lenses right after an open, and those read the checked
  analysis, so keeping each file's diagnostics from the index would save no check. So
  `opening_a_file_of_a_settled_tree_checks_nothing` measures a reopen and compares the first open
  at both sizes. Fallback: none needed.

**Declined, for the rule's list in stage 1:**

- **A second thread that answers requests while the first checks.** It needs a lock on the analysis or
  a copy of it, and `rule:ide/the-server-is-synchronous` declines both.
- **An incremental parser.** A second parser that must agree with the first, for a parse that is already
  milliseconds per file.
- **Answering a request from a stale analysis while a newer edit is queued.** The answer would point at
  text that no longer exists.
- **A time debounce on `nvs/redactions`.** One request in flight bounds the queue without a delay.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`,
and the session ends `BLOCKED <the stage> not landed in two sessions`. A request whose count still grows
with the project after its stage goes to `### Backlog`, naming the request and what it reads.

**Lanes.** Stage 8 touches only `editors/vscode/` and the `nvs/fileKinds` handler, and runs as a side
goal at any time. Stages 3 to 7 share `server.rs` and run in order, after `one-change-graph` stage 8,
because they need the graph's recorded reads (`crates/nvs-lsp/src/graph.rs`). Stage 9 needs
`one-change-graph` stage 11's `lsp-start` growth flags.

**Website.** `changed` entries: `nvs lsp` stops work that a newer edit outdates; `nvs lsp` answers
references, renames and symbol searches without waiting for the whole project; the VS Code extension
sends fewer requests while you type. Stage 10 made the third a `faster` entry: a feature's behaviour
hash is its Rust tests, the extension's stage 8 tests are its headless TypeScript tier, so `site
--check changes` reads the extension as unmoved, and only `faster`, `highlight` or `security` may name
an unmoved feature. It is a speed change, so `faster` is its true kind.

## Stages

### 1. the rules say a request costs what it reads and a newer message stops it

- [x] `docs/rules/ide/the-server-is-synchronous.md:11`: the stop points, the two answers, the peek, and
  that no request waits for the whole queue (line 38's sentence goes). § *Declined* above joins its list.
- [x] `docs/rules/ide/the-index-is-incremental-and-persistent.md:1`: the revision, the name index, and
  the server-side watcher for a client that cannot register watched files.

### 2. bun nv lsp-start walks the large tree, and the counted tests exist and fail on today's code

- [x] `tools/nv/cmd/lsp-start.ts:89`: `--walk <n>` as § *Standing decisions* says, and `--copies` writes
  the one-program tree `bun nv serve-mem --copies` writes. The header comment says both.
- [x] `crates/nvs-diagnostics/src/work.rs:1`: the counters of index entries visited and files loaded.
- [x] `crates/nvs-lsp/tests/walk.rs:1`: every test this goal's checks name, each with
  `#[ignore = "fails until editor-at-speed stage <n>"]` except the two of `flat-requests`, which run and
  fail now. Each is run once by name.
- [x] Run `bun nv lsp-start --copies 16 --walk 50` once on today's code, and put the percentiles and
  counts in the commit body as the figures before.

### 3. a running request and the open file's check stop when a newer edit or a cancel arrives

- [x] `crates/nvs-lsp/src/server.rs:299`: the peek and the stop points, and the two answers.
- [x] `crates/nvs-lsp/src/server.rs:956`: `reanalyse` stops before its analysis and before its publish
  (the unit is the edit's analysis, as § *Standing decisions* records).
- [x] The `stops` tests lose their `#[ignore]` and pass, run once by name.

### 4. requests that needed every file ask the change graph for what they read

- [x] `crates/nvs-lsp/src/server.rs:885`: `needs_every_file` goes, and `server.rs:476`'s settle with it.
- [x] `crates/nvs-lsp/src/server.rs:1536`, `crates/nvs-lsp/src/calls.rs:1` and
  `crates/nvs-lsp/src/rename.rs:1`: references, implementation, the hierarchies and rename ask the graph.
- [x] The `no-settle` tests lose their `#[ignore]` and pass, run once by name.

### 5. a request reads a revision, not one stat per file it depends on

- [x] `crates/nvs-lsp/src/document.rs:506`: `analysed` compares revisions.
  - [x] `Kept` records the store's revision, and `modified` is gone.
  - [x] Every store change, `mark` and every watched event raise the revision.
  - [x] The registration gains `**/nvs.toml`.
- [x] `crates/nvs-lsp/src/server.rs:3738`: a client without watched-file registration gets the
  server-side watcher.
  - [x] A `notify` watcher over the four globs' paths, started only when `can_watch` is false.
  - [x] Its events reach the loop as `workspace/didChangeWatchedFiles`, in the client's order.
  - [x] A test opens a server without the capability, writes a required file and sees the new analysis.
- [x] The `revision` test loses its `#[ignore]` and passes, run once by name.
  - [x] The index's per-file readers and the request paths read `key_of`, so no request resolves a path.

### 6. incremental text changes, semantic tokens by range and delta, and code lenses only where they moved

- [x] `crates/nvs-lsp/src/capabilities.rs:185` and `crates/nvs-lsp/src/server.rs:585`: incremental sync.
- [x] `crates/nvs-lsp/src/capabilities.rs:317` and `crates/nvs-lsp/src/server.rs:1482`: range and delta.
- [x] `crates/nvs-lsp/src/server.rs:2655`: lenses kept by hash, refreshed only where one moved.
- [x] The `sync` tests lose their `#[ignore]` and pass, run once by name.

### 7. workspace/symbol searches a per-file name index

- [x] `crates/nvs-lsp/src/index.rs:2004`: `matching` reads the folded name table, ranks, and loads no
  file. `crates/nvs-lsp/src/server.rs:1736` answers from the rows.
- [x] The `symbols` test loses its `#[ignore]` and passes, run once by name.
- [x] `crates/nvs-lsp/src/completion.rs:4569` `every_type` and `:3179` `under` read the index's type
  table in place of every file's declarations, so a completion visits no index entry.
  - [x] `SymbolIndex` keeps one table of type rows (symbol, kind, path), changed where a file is filed
    or dropped, and `all_declarations` loses its completion callers.
  - [x] `Classes::of` (`completion.rs:4188`) looks a symbol up in that table.
  - [x] The completion row of `every_interactive_request_on_a_settled_tree_does_the_same_work_at_every_project_size`
    shows the same `visited` at 20 and 160 files, run once by name.

### 8. the VS Code extension sends one request where it sent many, and polls nothing

- [x] `editors/vscode/src/redactions.ts:240`: one request in flight per document, and the latest text
  after the reply.
- [x] `editors/vscode/src/badges.ts:82` and the `nvs/fileKinds` handler in `crates/nvs-lsp/src/server.rs:1146`:
  the revision and the delta.
- [x] `editors/vscode/src/shadow.ts:366`: a file-system watcher in place of the poll.
- [x] `editors/vscode/test/client/redactions.test.ts:1`, `editors/vscode/test/client/kinds.test.ts:1`
  and `editors/vscode/test/client/shadow.test.ts:1`: each behaviour tested, and
  `npm --prefix editors/vscode run test:headless` passes.

### 9. two hundred walks hold the server's memory flat, and the walk's latency is recorded

- [x] Run `steady-walks` on Windows and `steady-walks-linux` in WSL. Lower `--max-rise` in both to the
  measured rise plus a quarter, and put the figures and the walk's percentiles in the commit body.
- [x] Where a bound fails, the owner is found and fixed, and the run is repeated once.

### 10. the feature proofs and the website

- [x] `docs/examples/tools/editor/nvs-lsp/about.md:1` and
  `docs/examples/tools/editor/the-vs-code-extension/about.md:1`: what a newer edit does to running work.
- [x] `website/src/data/changes.json:1`: the three entries of § *Standing decisions*.
- [x] `bun nv proofs --owed --goal editor-at-speed` names nothing.

### 11. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 10 are done. d25 is closed. Nightly CI's reds (run 46735696529) were on 97d8395a9b, the
0.0.6 release commit, and are fixed on main: 7df06f482b fixes the aarch64 process test, and `bun nv
links` is green on main (checked this session).

- **Stage 10 landed.** Both `about.md` files, `tools/editor/index.mdx` and both help cards in
  `docs/reference/tools/40-editor.md` say what a newer edit does to running work. The card no
  longer says the editor sends the whole document, and it lists semantic tokens by range and by
  delta. `changes.json` has the three entries (the extension's is `faster`, see § *Website*). Two
  newcomer reviews ran and every finding in a new passage was fixed. `site --check stale`, `changes`,
  `review`, `prose` and `proofs --gate --goal editor-at-speed` are green.

- **Stage 9 is green on both systems** (`--walk 400 --warm 200`). Windows: live heap growth 0.001 MB
  a walk, rise 17.6 MB. Linux: 0.004 MB a walk, rise 17.2 MB. p95 on Linux: completion 951 ms,
  documentSymbol 977 ms, semantic tokens 288 ms, hover 0.5 ms, definition 0.7 ms. Windows:
  completion 1065 ms, documentSymbol 1039 ms, semantic tokens 147 ms, hover 3.8 ms.
- **The growth was the allocator's.** Live bytes stay flat from walk 200 to 400, and mimalloc's
  committed bytes rise with RSS. The server's rest line now carries `; live <bytes>; committed
  <bytes>` (`nvs_lsp::counting::RESTED`), and `lsp-start` bounds `--max-growth` on the live figure.
- Risk for stage 11: a test client without the watch capability races the server's watcher. Make
  `tests/incremental.rs`, `index.rs`, `completion_files.rs` and `progress.rs` send
  `workspace/didChangeWatchedFiles` themselves. Watch the ranked symbol order (`tests/lsp/symbols/`,
  `code_find_*`), fewer lens refreshes (`tests/lens*.rs`) and completion in name order.

### Next

Stage 11. Expected red: `opening_a_file_of_a_settled_tree_checks_nothing` in
`crates/nvs-lsp/tests/walk.rs` (Backlog), and nothing else. The `flat-requests` acceptance check
must run it, so stage 11 either fixes `didOpen` of an unchanged file (Backlog's third item) or
finds why the test is wrong. `target/release/nvs` predates this session's help-card text.

- [ ] `crates/nvs-lsp/tests/walk.rs:1`: run the check the pack names for stage 11 (`looper verify`
  at a full gate, or a build and this goal's tests by name at a close).
- [ ] `crates/nvs-lsp/src/server.rs:1`: make `opening_a_file_of_a_settled_tree_checks_nothing`
  pass, then fix every other red in one pass and run the check once more.
- [ ] `tools/nv/cmd/close.ts:1`: `bun nv close --goal editor-at-speed`, each red fixed.

### Backlog

- `workspace/willRenameFiles` and a type's rename still read every indexed file
  (`rename::moved`, `rename::missed_sites`, `rename::types`, and `rename.rs:1674`'s clash check over
  `all_declarations`): a moved file's `require` paths and a type's written name are searched across
  the tree. `no_request_waits_for_the_whole_queue` renames a method, which reads neither.
- Completion, after each keystroke, runs the open document's analysis first, and that analysis loads
  its program's files: 199.7 loaded per completion on the `--copies 16` tree (stage 9's walk). It
  checks 2 files, so this is the load of kept outputs, not a check. The cost is completion's p95 of
  0.6 to 0.7 s.
- `didClose` reads the whole program on the `--copies 16` walk (410 files loaded). On the test tree
  it loads none. A reopen checks nothing (§ *Standing decisions*, stage 11).
