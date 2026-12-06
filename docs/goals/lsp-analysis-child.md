---
looper: 1
title: "the language server's analysis runs in a child process the front replaces"
summary: "Reached when nvs lsp is a front process that owns the editor's stdio and runs the analysis in a child of the same binary, the front replaces the child at its long idle, past its memory ceiling and after a crash without the editor seeing a restart, a replacement re-opens every document from the store without checking what the store has, the front's own memory grows nothing, and the rules, the proofs and the website say so."
context: [crates/nvs-lsp/src/lib.rs, crates/nvs-cli/src/lsp.rs, docs/rules/programs/memory-comes-back-to-its-baseline.md]
stages:
  - id: 1
    title: "the rules say what the front does and when it replaces the child"
    status: done
    context: [docs/rules/ide/stdout-belongs-to-the-protocol.md, docs/rules/ide/the-extension-runs-a-copy-of-the-binary.md, docs/rules/ide/one-server-two-thin-clients.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "nvs lsp is a front that runs the analysis in a child and can replace it"
    status: done
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/progress.rs, crates/nvs-lsp/src/settings.rs, crates/nvs-cli/src/main.rs]
  - id: 3
    title: "the front replaces the child at the long idle, over its ceiling and after a crash"
    status: done
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/counting.rs, crates/nvs-runtime/src/budget/registry.rs]
  - id: 4
    title: "a replacement costs a warm start, and the front grows nothing"
    status: done
    context: [crates/nvs-lsp/src/counting.rs, crates/nvs-lsp/src/records.rs, tools/nv/cmd/lsp-start.ts, crates/nvs-lsp/tests/lsp_zero_growth.rs]
  - id: 5
    title: "the help, the feature proofs and the website"
    status: done
    context: [docs/agent/prose.md, docs/examples/tools/editor/nvs-lsp/about.md, docs/examples/tools/editor/nvs-lsp/details.md, website/src/content/docs/tools/editor/index.mdx, website/src/data/changes.json]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: lsp-front
    stage: 2
    name: "the front forwards every message, mirrors the open documents, and a replacement child gets the saved start and every document without the editor seeing a second server"
    run: [cargo, test, --test, lsp_front]
    tests: [the_front_forwards_every_message_unchanged, a_replacement_gets_the_saved_initialize_settings_and_every_open_document, an_incremental_change_keeps_the_mirror_equal_to_the_child_s_text, ids_and_tokens_differ_between_children, a_repeated_registration_is_answered_by_the_front, a_progress_begun_by_an_ended_child_is_ended, a_message_during_a_replacement_waits_and_keeps_its_order, the_child_exits_when_the_front_s_pipe_closes, shutdown_and_exit_end_both_processes]
    timeout: 1800
  - id: lsp-replace
    stage: 3
    name: "the front replaces the child after editor work at the long idle, over its ceiling at rest, and after a crash, and never loops"
    run: [cargo, test, --test, lsp_replace]
    tests: [the_long_idle_replaces_a_child_after_editor_work, a_long_idle_with_no_editor_work_replaces_nothing, a_child_over_its_ceiling_at_rest_is_replaced_when_no_request_waits, the_ceiling_is_not_read_before_the_first_rest, a_third_ceiling_replacement_in_an_hour_is_not_done_and_is_logged, a_crashed_child_is_replaced_and_its_requests_get_content_modified, three_crashes_in_three_minutes_wait_for_the_next_edit, every_replacement_is_logged_with_its_reason]
    timeout: 1800
  - id: lsp-replace-cost
    stage: 4
    name: "a replacement child checks no file the store has, and does the work a warm start does"
    run: [cargo, test, --test, lsp_replace]
    tests: [the_replacement_checks_no_file_the_store_has]
    timeout: 1800
  - id: zero-growth-front
    stage: 4
    name: "the language server's front holds the same live heap after the tenth replacement as after the second"
    run: [cargo, test, --test, lsp_replace]
    tests: [the_front_grows_nothing_over_ten_replacements]
    timeout: 1800
    floor: true
  - id: proofs
    stage: 5
    name: "every feature this goal reached owes no feature proof"
    run: [bun, nv, proofs, --gate, --goal, lsp-analysis-child]
    timeout: 1800
  - id: close
    stage: 6
    name: the goal closes
    run: [bun, nv, close, --goal, lsp-analysis-child]
    timeout: 900
---

# the language server's analysis runs in a child process the front replaces

## Why

`nvs lsp` runs for as long as an editor window, often days. The memory work so far
(`rule:programs/memory-comes-back-to-its-baseline`) makes each operation leave nothing, and the
zero-growth suites hold it. That is a rule every future change has to keep. A new cache, an error path
nobody runs, or code we do not own (the allocator, a parser crate) can still keep memory, and a test
only finds what it runs. When a process ends, the system takes back everything it held: leaks,
fragmentation and memory the allocator kept. So a process boundary is the one guarantee that does not
depend on every line being right.

Today the editor starts one process, and that process is the whole analysis
(`crates/nvs-lsp/src/lib.rs:225`). A panic in the checker ends it. VS Code's client then restarts it,
and the user sees the server go down (`editors/vscode/src/extension.ts:567` sets no error handler).

After this goal, `nvs lsp` is a small front process that owns the editor's stdio. The analysis runs in
a child process of the same binary. The front replaces the child at the long idle, when the child's
memory at rest passes a ceiling, and after a crash. The editor never sees a second server. This came
from a design talk with the user on 2026-12-06: the user chose this design ("B") and left the triggers
to the session that wrote the goal, asking for "a good balance of reliability, performance and
stability".

## Standing decisions

The user's call (2026-12-06), not to be reopened:

- **The language server's analysis runs in a child process, and a front process replaces it.** Only the
  language server gets this. `nvs serve` and `nvs test --watch` stay one process.

The calls below were made by the session that wrote the goal. The user asked for the triggers to be
chosen for reliability, performance and stability. Each is the answer until the user picks another.

**The shape.**

- **The front is `nvs lsp`, and the child is `nvs lsp --analysis --generation <n>`.** Both flags are
  hidden from the help (`#[arg(hide = true)]`), and `<n>` counts the children from 1. The child is
  today's server with a few additions. The front spawns `std::env::current_exe()`, which is the
  extension's verified copy (`rule:ide/the-extension-runs-a-copy-of-the-binary`), so the child is
  always the same build as the front.
- **There is no setting and no flag to turn the front off.** `nvs lsp --analysis` run by hand is a whole
  server on stdio, which is enough for debugging.
- **The front and the child live in `crates/nvs-lsp/src/front.rs`, with `front/wire.rs` (framing) and
  `front/mirror.rs` (the state it replays).** The front uses its own `Content-Length` framing and
  forwards each message's bytes unchanged. It does not use `lsp_server::Message`, which would parse
  every message into a tree and write it again. For each message it reads only the top-level `id`,
  `method` and, for `$/progress`, the token, through a borrowed struct that skips every other field
  (`serde::de::IgnoredAny`). It never builds a `serde_json::Value` of a forwarded message. A message
  from the editor that the mirror needs (`initialize`, `didOpen`, `didChange`, `didClose`,
  `didChangeConfiguration`, `didChangeWorkspaceFolders`) is parsed in full.
- **The child's stderr is the front's stderr**, so a panic message still reaches the editor's output
  channel. The child's stdout is the pipe to the front. `rule:ide/stdout-belongs-to-the-protocol`
  holds for both processes.
- **The child ends when its stdin closes, whatever it is doing.** `lsp-server`'s reader thread sees the
  end, and every stop point in the loop that already peeks the channel (`crates/nvs-lsp/src/server.rs:990`)
  treats a closed channel as a stop. This is the one rule on every platform: when the front ends in
  any way, the system closes its pipe ends. As a second net, the front kills a child that has not
  ended 2 s after its stdin was closed. No Job Object and no parent-death signal: those differ per
  platform, and the pipe covers every case they cover.

**What the front keeps and replays** (the mirror). It is what the editor sent that is not on disk
(`crates/nvs-lsp/src/document.rs:125`, `crates/nvs-lsp/src/settings.rs:202`):

- the raw `initialize` request, and the `initialized` notification;
- the last `workspace/didChangeConfiguration`, and every `didChangeWorkspaceFolders` in order;
- every open document's URI, language id, version and text. The front applies each `didChange` with the
  function the server uses (`crates/nvs-lsp/src/document.rs:635`, `change_range`), in the position
  encoding the child's first `initialize` answer named (`rule:ide/positions-have-one-home`);
- the dynamic registrations the editor accepted, by registration id;
- the progress tokens a child began and has not ended.

A replacement gets the saved `initialize` (its answer is not forwarded: the editor already has one from
the same build), `initialized`, the configuration, the folders, and one `didOpen` per open document with
its current version. Then the front sends `workspace/semanticTokens/refresh`,
`workspace/inlayHint/refresh` and `workspace/codeLens/refresh` to the editor, each only when the
editor's capabilities allow it, so the editor asks again.

**Messages across a replacement.**

- **One child at a time.** The old child's stdin is closed first, and the new child starts once it has
  ended. The peak is one analysis, never two.
- **Ids and tokens never repeat across children.** The child puts its generation in every id and token
  it makes: `nvs/indexing/<g>.<n>` (`crates/nvs-lsp/src/progress.rs:69`), `nvs/apply-edit/<g>.<n>`
  (`crates/nvs-lsp/src/server.rs:374`). The front rewrites nothing.
- **A registration the editor already accepted is answered by the front.** A replacement's
  `client/registerCapability` for `nvs/watch-files` (`crates/nvs-lsp/src/server.rs:4576`) gets a success
  answer from the front and does not reach the editor. VS Code fails a second registration with the same
  id.
- **A progress the ended child began is ended by the front** with a `$/progress` `end`, so the editor's
  status bar does not keep a spinner.
- **The editor's reply to an ended child's request is dropped.**
- **A message from the editor during a replacement waits**, in order, until the replay is done. A request
  that was in flight when a child crashed gets `ContentModified` (-32801). The editor asks again where it
  matters. A planned replacement waits until no request from the editor is in flight, so it has none.

**When the front replaces the child.** Three triggers, and nothing else:

1. **At the long idle, after editor work.** The child's long idle (`crates/nvs-lsp/src/server.rs:502`)
   saves the records and the index as today, does its own drop as today, and then sends the front
   `nvs/child/longIdle`. The front replaces the child only if the editor sent any message since this
   child's replay ended. Otherwise a replacement would start the next one 10 minutes later, forever. The
   in-process drop stays: it is tested, it is on the floor, and it is the whole mechanism when
   `nvs lsp --analysis` runs alone. It costs milliseconds before the child ends.
   *Why at every long idle, and not only when the heap grew:* the open documents change between two
   long idles, so no exact baseline exists to compare against, and a replacement while the user is away
   costs nothing they wait for. It also returns what the allocator kept and what no counter sees.
2. **Over the ceiling, at rest.** When the child comes to rest after work (the `Returned` state,
   `crates/nvs-lsp/src/server.rs:531`), it reads `budget::process_live_bytes()`. The ceiling is the
   larger of 4 × the live heap at its first rest and that heap + 1 GiB. Over it, the child sends
   `nvs/child/overCeiling` with both figures. The front replaces it once no request from the editor is
   in flight. The heap is read at rest only, never during work, so a large check's real peak never
   triggers it. Before its first rest, a child has no ceiling. After two ceiling replacements in one
   hour, the front does not do a third. It logs an error with the figures instead, because a project
   whose resting memory really is that large would otherwise be replaced in a loop. Both numbers are
   constants with no setting (`rule:programs/memory-comes-back-to-its-baseline` declines a setting for
   its idle times for the same reason).
3. **After a crash.** The child's pipe closes, or it exits, with no `exit` from the editor. The front
   starts a new child at once. After three crashes within three minutes, it starts none until the
   editor next sends `didChange`, `didSave` or `didChangeWatchedFiles`, because the input that crashes
   the checker is usually still open. That edit starts one child, and the three-minute count goes on.
   While no child runs, every request gets `RequestFailed` (-32803) with a message that says the next
   edit starts the analysis again, and the editor gets one `window/showMessage` error.

**Declined:**

- **A replacement on a timer or after a number of requests.** A count of requests says nothing about
  memory, and a timer replaces a healthy child while the user works.
- **Detecting a hung child.** Any time bound would also end a long, real analysis. A hang is a bug for
  the compiler goals, and **Novis: Restart Language Server** still works.
- **The OS memory figure as a trigger.** It moves by pages and by the allocator's choices. The live heap
  is exact. The long-idle replacement covers what the OS figure would add.
- **Starting the new child beside the old one.** It has no gap, but it doubles the peak, and the user is
  away at the long idle.
- **A child per workspace folder or per program.** The server reads only the first folder today
  (`crates/nvs-lsp/src/settings.rs:400`), and more processes would duplicate the shared index.
- **A change to the VS Code extension.** The front is invisible to it. Its default restart stays as the
  net for the front itself.

**What it costs.**

- **Memory:** one more process. Its code pages are the same file's and are shared. Its private heap is
  the mirror: the text of the open documents a second time (kilobytes to a few MB), the saved start
  messages and the registrations. All of it is O(open documents) and none of it grows with work.
- **Latency:** one more pipe hop each way, and one scan of each message's bytes to read its `id` and
  `method`. Stage 4 measures the scan on the largest answer the server sends (semantic tokens of the
  largest file of a registry copy) and records the figure in the rule.
- **A replacement:** one warm start. The child reads every record and the index back from the store, as
  the long idle's read-back does today. At the long idle the user is away. Over the ceiling and after a
  crash, the next answer waits for that warm start.
  *Stage 4's call:* a record skips a file's check, not its parse, so a replacement parses each open
  document once, as a warm start does. `the_replacement_checks_no_file_the_store_has` pins that the
  replacement's counts equal a warm start's with the same document open, and that the document's check
  is 0. Keeping parse trees in the store is declined by `rule:ide/the-index-is-incremental-and-persistent`.
- **The front's own heap is read at its rest after a replacement.** That is when the new child rested, no
  message waits and nothing is outstanding either way (`Front::rest`), so two readings compare to the
  byte. It costs one flag per replacement and nothing when `count.work` is off.

**Tests.** The front's tests start the real binary (`env!("CARGO_BIN_EXE_nvs")`) in
`crates/nvs-cli/tests/lsp_front.rs` and `crates/nvs-cli/tests/lsp_replace.rs`, with one shared stdio
client in `crates/nvs-cli/tests/lsp_client/mod.rs`. They wait on messages, never on time. They move the
idle clock with the existing `nvs/idle` notification (`crates/nvs-lsp/src/server.rs:1619`). Three
test-only hooks are honoured only in a debug build (`cfg(debug_assertions)`), so the release binary has
none:

- `nvs/test/replace` to the front: replace the child now;
- the `nvs/test/crash` request to the child: the child exits at once with code 70. A request and not a
  notification, so the hook is itself in flight when the child ends and gets `ContentModified`, which
  makes the crash test deterministic. An exit and not an abort, so no system crash report runs;
- `initializationOptions.test.ceiling`: a ceiling in bytes in place of the computed one.

The front's live heap is read the way the child's is: through `counting.rs`'s `window/logMessage` line
when `initializationOptions.count.work` is on (`crates/nvs-lsp/src/counting.rs:166`). The front writes
its own line with a different prefix.

**The crash attack and the bench** (stage 5's call):

- **The crash attack is `lsp_replace`'s crash tests, not a file under `tests/hostile/`.** A hostile
  case is a program `nvs run` runs, and none reaches the front. A `.cmd` case could run `nvs lsp` with
  an `.in` feed, but git writes the feed with LF line ends (`.gitattributes`), and LSP framing needs
  CRLF. That run would also write records to the user's data folder. No document crashes the release
  analysis, because one that did would be a checker bug, and the crash hook is debug-only. So
  `a_crashed_child_is_replaced_and_its_requests_get_content_modified` and
  `three_crashes_in_three_minutes_wait_for_the_next_edit` are the attack, as `overshootScan`'s doc
  allows where no `.nvs` program reaches the code. The two hostile cases still attack the checker.
- **No bench file.** A `tool` feature owes no bench (`tools/nv/proofs/collect.ts`, `tool:` row), and a
  `benches/members` program cannot reach the front. The front's cost is linear in a message's bytes:
  one scan of its top-level keys. The rule's *Latency* paragraph records 0.08 ms on 26 KB, about
  3 ms per MB, which is that growth.

**Lanes:** one lane. Stages 2, 3 and 4 all write `crates/nvs-lsp/src/front.rs` and the two test files.
Stage 5 is prose and can run as a side goal once stage 3 has landed.

## Stages

### 1. the rules say what the front does and when it replaces the child

- [x] A new fragment `docs/rules/ide/the-analysis-runs-in-a-child-the-front-replaces.md:1`: the shape,
  the mirror, the messages across a replacement, the three triggers with their constants and reasons,
  the costs, and the Declined list, all from § *Standing decisions*. `rule:ide/` is its topic.
- [x] `docs/rules/programs/memory-comes-back-to-its-baseline.md:91`: the long idle paragraph says that
  `nvs lsp`'s analysis also ends at the long idle after editor work, and cites the new rule. The
  Declined list gains a replacement on a timer.
- [x] `docs/rules/ide/the-extension-runs-a-copy-of-the-binary.md:65`: the Declined item about `nvs lsp`
  re-executing itself stays true (the front is the process the editor tracks). Add one sentence that the
  front's child runs the same copy.
- [x] `docs/rules/ide/stdout-belongs-to-the-protocol.md:1`: one sentence that the child's stdout is the
  pipe to the front, and its stderr is the front's.
- [x] `docs/ground-rules.md` has a line for the new rule.

### 2. nvs lsp is a front that runs the analysis in a child and can replace it

**Split:** one session. The test client (`crates/nvs-cli/tests/lsp_client/mod.rs`) can go to a writing
subagent once the wire module's framing exists. It shares no file with the front.

- [x] `crates/nvs-cli/src/lsp.rs:31`'s `Args` gains the hidden `--analysis` and `--generation <n>`.
  Without `--analysis`, `run` calls `nvs_lsp::front::run`. With it, it calls today's `run_with`, which
  gains the generation.
- [x] `crates/nvs-lsp/src/front/wire.rs:1`: read and write one framed message as bytes, and the borrowed
  header struct (`id`, `method`, the progress token).
- [x] `crates/nvs-lsp/src/front/mirror.rs:1`: the state of § *What the front keeps and replays*, the
  replay as a list of messages, and the position encoding read from the first `initialize` answer.
- [x] `crates/nvs-lsp/src/front.rs:1`: spawn the child, two forwarding threads, the in-flight request
  set, the registration answer, the progress ends, the queue during a replacement, `shutdown` and `exit`,
  and the replace function every trigger calls. The `nvs/test/replace` hook.
- [x] The child side: the generation in `crates/nvs-lsp/src/progress.rs:69`'s token and
  `crates/nvs-lsp/src/server.rs:374`'s apply-edit ids, and a closed channel as a stop at every stop point
  (`crates/nvs-lsp/src/server.rs:990`).
- [x] `crates/nvs-cli/tests/lsp_client/mod.rs:1` and `crates/nvs-cli/tests/lsp_front.rs:1` with the
  tests the check `lsp-front` names. Run them once: `cargo test --test lsp_front`.

### 3. the front replaces the child at the long idle, over its ceiling and after a crash

- [x] The child sends `nvs/child/longIdle` after its long idle (`crates/nvs-lsp/src/server.rs:502`), and
  only when it runs as a child.
- [x] The ceiling: the first rest's live heap kept, the read at each `Returned` rest
  (`crates/nvs-lsp/src/server.rs:531`), `nvs/child/overCeiling` sent once per child, and the
  `initializationOptions.test.ceiling` hook.
- [x] The `nvs/test/crash` hook in the child (debug builds only).
- [x] `crates/nvs-lsp/src/front.rs`: the three triggers, the editor-work flag, the two-per-hour ceiling
  bound, the crash count with its wait for the next edit, `RequestFailed` while no child runs, and one
  `window/logMessage` line per replacement: the reason, the generation, and the ended child's last live
  heap.
- [x] `crates/nvs-cli/tests/lsp_replace.rs:1` with the tests the check `lsp-replace` names. Run them
  once: `cargo test --test lsp_replace`.

### 4. a replacement costs a warm start, and the front grows nothing

- [x] `the_replacement_checks_no_file_the_store_has` in `crates/nvs-cli/tests/lsp_replace.rs`: with
  `count.work` on, a replacement's parse and check counts equal a warm start's on the same tree with the
  same document open, and the open document's check is 0, because the store has its record
  (`crates/nvs-lsp/src/records.rs:1`). A record skips the check, not the parse
  (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`), so the test was named for the check.
  - [x] the test, compared against a warm start sent the same document
  - [x] the check's name and the goal's summary say "checks"
- [x] The front's live-heap line in `crates/nvs-lsp/src/front.rs`, and
  `the_front_grows_nothing_over_ten_replacements`: the front's live heap at rest after the second
  replacement equals the one after the tenth, to the byte, with edits, opens and closes between them.
  - [x] `front::AT_REST`, logged once per replacement when the front is at rest (`Front::rest`)
  - [x] the child reader thread has one name in every generation, and frees its buffer before its end
  - [x] the test, green in about 3 s
- [x] `tools/nv/cmd/lsp-start.ts:1` reads the memory of the front and of its child, and prints both.
  The child's process id comes from the front's replacement log line.
  - [x] the replacement line names `Its process id is <pid>.`
  - [x] before any replacement, the front's one child (`childOf`), since generation 1 has no line
  - [x] `--copies 16` on the release binary: front 11.5 MB private, analysis 873.2 MB
- [x] Measure the scan of the largest answer (§ *What it costs*) with `bun nv lsp-start --copies 16` on
  the release binary, and write the figure into the new rule's cost paragraph.
  - [x] `lsp-start --tokens <t>` times `semanticTokens/full` of `--open`, and `--analysis` runs the
    analysis process with no front
  - [x] 1000 answers of 25,966 bytes: median 0.916 ms through the front, 0.836 ms without it
  - [x] the figure is in the rule's *Latency* paragraph

### 5. the help, the feature proofs and the website

**Split:** the attack and the bench can go to one writing subagent once the help text has landed.

- [x] `crates/nvs-cli/src/lsp.rs:9`'s help: one short paragraph that the server runs its checks in a
  second process, which it starts again after a crash and after 10 minutes without work. Held to
  AGENTS.md § *Text an end user reads*.
- [x] `docs/examples/tools/editor/nvs-lsp/about.md:1`: two or three sentences on the same. What a user
  sees: a crash does not stop the server, and memory is returned after 10 minutes without work.
  `details.md` gets the triggers and the three-crash wait.
- [x] An attack for `nvs lsp`: a document that crashes the analysis each time it is checked. The server
  stays up, answers with an error, and checks again after the next edit. Its shape and path come from
  `bun nv proofs --id` for the feature. *Met by the Rust tests, as § Standing decisions'
  "The crash attack and the bench" says.*
- [x] A bench: one message's time through the front, with its growth by message size. *Declined as a
  `benches/members` file, as the same decision says.*
- [x] `website/src/content/docs/tools/editor/index.mdx:372`: where the page tells the user to restart
  the server, say that a crash restarts the checks on its own. Reread and stamp the page with
  `bun nv site --stamp`.
- [x] `website/src/data/changes.json`: a changed entry for `nvs lsp`.
- [x] `bun nv proofs --owed --goal lsp-analysis-child` names nothing.

### 6. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 5 is done. The help (`crates/nvs-cli/src/lsp.rs:9`), `about.md` and `details.md`
(`docs/examples/tools/editor/nvs-lsp/`), the editor page (`website/src/content/docs/tools/editor/index.mdx`,
under *Settings you may change*) and the first `changes.json` entry say the server starts a second
`nvs` process that does the checking, and replaces it after a crash and after 10 minutes without work.
`details.md` has the three triggers and the three-crash wait. A `reader` did the newcomer review, every
finding is fixed, and the texts are stamped. `site --check stale`, `changes` and `review` are green,
and `proofs --gate --goal lsp-analysis-child` and `proofs --owed` name nothing.

The attack and the bench are a standing decision, "The crash attack and the bench": the crash attack is
`lsp_replace`'s two crash tests, and no bench file is owed or possible.

The sweep's reds are nightly run 47642876237's, on `d5a5f4ef98`, from before this goal: each is in
§ *Backlog* or fixed.

Stages 1 to 4 are done. `nvs lsp` is the front (`crates/nvs-lsp/src/front.rs`, with `front/wire.rs`,
`front/mirror.rs` and, for the child's side, `front/child.rs`), and `nvs lsp --analysis --generation <n>`
is the child (`crates/nvs-cli/src/lsp.rs`).

### Next

Stage 6, a close and not a full gate: `cargo build`, `cargo clippy --all-targets -- -D warnings`, then
this goal's tests by name: `cargo test --test lsp_front` and `cargo test --test lsp_replace`. Then
`bun nv close --goal lsp-analysis-child`, and fix each red it names. Before the goal file is deleted,
move the standing decisions that only this file holds to
`docs/rules/ide/the-analysis-runs-in-a-child-the-front-replaces.md` (the crash attack and the bench
call among them) or to `crates/nvs-lsp/src/front.rs`'s module doc.

No test is expected to go red.

### Backlog

CI reds that are not this goal's work. Each also failed a nightly run before this goal began:

- **Heap growth, Linux, aarch64 and macOS:** `crates/nvs-cli/tests/zero_growth.rs:371` and `:278`
  (every reload, request, failing-request, cancelled and scheduled-job kind) and
  `cold_memory.rs:1061` and `:1101`, and on macOS `crates/nvs-lsp/tests/lsp_zero_growth.rs:149`
  (`a_disk_change_grows_nothing`). The deltas pair up: +1203 in one kind and -1203 in the next,
  +1179/-1179, ±5. So one allocation of about 1.2 KB is in the heap at one rest and not at the next,
  and it lands in a different kind each run. `cold_memory` reads +336 on Windows and aarch64. The
  ignore-case session found `every_request_kind_grows_nothing` green alone in WSL. Run it with the
  verify runner's environment (`NVS_FOOTPRINT_LOG`), and read the playbook's timed-event bullets
  before bisecting. Candidates: the every-minute job clock, the pool idle close
  (`nvs_runtime::pool::close_idle`), and the glibc trim in `alloc::return_freed_memory`.
- **`crates/nvs-codegen/tests/revocable.rs:317`, aarch64 and macOS only:**
  `a_cycle_of_a_map_and_its_member_is_reclaimed_cleanly` holds 550,916 bytes against its 524,288
  ceiling. Find which commit raised it (the contains-index value index is a candidate) and fix the
  growth. Do not raise the ceiling.
- **Miri `nvs-stdlib 16/18`:** `mail::pool::tests::a_connection_the_server_closed_is_replaced_once`
  panics at `crates/nvs-stdlib/src/mail/pool.rs:231` after 70 s under Miri, in push run
  47674895452. It is the second `send` over a new connection. `112fd194dd` (account limits) is the
  last change to the file. In nightly run 47642876237 the same shard instead timed out
  `ext_record::tests::the_resource_classes_stop_at_their_bound_and_the_made_ones_keep_working` at
  300 s, with no Miri error. Nothing has touched `crates/nvs-stdlib/src/ext_record.rs` since, so it may
  come back.
- **`proofs / windows-x86_64 (part 1/2)`, nightly only:**
  `tests/hostile/config/limits-fatal_reserve_time/01-...nvs` used 140 ms against 15 ms, 125 ms
  over, with 115.6 ms explained. This is the first red for this case. Look at whether `used` counts
  the `onLimit` handler's reserve time before `explainedMs` in `tools/nv/proofs/run.ts:414` is
  touched.

Nightly run 47642876237 ran on `d5a5f4ef98`, from before this goal. A reader went through its
Miri reds. Every other one is the `json.rs:8929` retag, the `malloc_trim` call or the
`stream::tests::Consumer` retag, and `192f0c62ee` fixed all three. The `asan` red is fixed by
`b157d6e824`.
