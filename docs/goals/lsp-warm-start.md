---
looper: 1
title: a warm start does only the work a changed tree needs
summary: "Reached when the language server, started on a tree whose index file is valid and nothing changed, parses and checks only what rule:ide/the-index-is-incremental-and-persistent allows, parses no file twice, and peaks no higher than a cold start; a counted test in crates/nvs-lsp/tests/incremental.rs pins it; the growth per edit and the session's type interner are measured, and each one that grows over a long session is bounded and pinned by a test."
context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/tests/incremental.rs, docs/rules/ide/the-index-is-incremental-and-persistent.md]
stages:
  - id: 1
    title: "the cause is found, and a counted test of a warm start fails on it"
    status: open
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/disk_index.rs, tools/nv/cmd/lsp-start.ts]
  - id: 2
    title: "a warm start on an unchanged tree parses and checks what the rule says"
    status: open
    context: [crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/file_key.rs, docs/rules/ide/the-server-is-synchronous.md]
  - id: 3
    title: "the growth per edit and the type interner are measured, and what grows is bounded"
    status: open
    context: [crates/nvs-lsp/src/session.rs, crates/nvs-lsp/src/document.rs, tools/nv/cmd/lsp-start.ts, website/src/data/changes.json]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: warm-start
    stage: 2
    name: "a warm start on an unchanged tree of many programs parses and checks nothing until a document opens, and parses no file twice"
    run: [cargo, test, --test, incremental]
    tests: [a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work, a_warm_start_parses_each_file_at_most_once]
    timeout: 1800
  - id: interner
    stage: 3
    name: "the session's type interner stays within twice its settled size across many settled edits"
    run: [cargo, test, --test, incremental]
    tests: [the_session_interner_stays_bounded_across_settled_edits]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, lsp-warm-start]
    timeout: 900
---

# a warm start does only the work a changed tree needs

## Why

`rule:ide/the-index-is-incremental-and-persistent` says a cold start with a valid index file analyses
the open document's entry and the files that changed, and nothing more. An editor starts this way on
almost every start. Measured on Windows with a release build, on the tree `bun nv lsp-start --copies 6`
writes (486 files, 6 programs):

- **A start with no index file** (`bun nv lsp-start --copies 6 --cold`): `index work: parsed=486
  checked=486 planned=5`, 269 MB private after indexing, 511 MB peak paged.
- **A start that finds the index file, with nothing changed** (`bun nv lsp-start
  .agent-tmp/lsp-start/tree`): `parsed=7215 checked=481 planned=0`, 448 MB private, 1905 MB peak paged.
  Reproduced twice.

So a warm start on an unchanged tree checks 481 files and parses each about 15 times, and peaks almost
four times higher than a cold one. On Linux the platform heap kept that peak for the whole session.

Two more costs were seen and not yet measured to the end. 160 edits that change a public constant other
files read grew private memory from 399 to 481 MB, about 0.5 MB per edit. And the session's type
interner (`crates/nvs-lsp/src/session.rs:118`) is dropped only once it doubles since the last settle,
while `settled()` (`session.rs:233`), called after every compile and every index settle, moves that
baseline up. So across a long session it can only grow; its rate is unknown.

## Standing decisions

The user's call: the goal sits third on the chain, after `allocator-returns-memory`.

The session's calls, unconfirmed by the user, each with its fallback:

- **The rule fragment wins over the doc comment.** `SymbolIndex::load_from`'s doc
  (`crates/nvs-lsp/src/index.rs:719`) says an entry point that indexed a file with an error waits, because
  the class a use could not find may exist now. If that is the cause, the entry waits only when a name it
  failed to find is declared now, which `crates/nvs-lsp/src/file_key.rs` already checks for a file's
  check output. Fallback: such an entry still waits, but its graph is parsed once by one plan and its
  files are checked once.
- **No file is parsed twice in one indexing run.** If the cause is the dispatch at `index.rs:1280`,
  where entries whose graph is known go out as parts without a plan (`planned=0`) and each worker parses
  the whole graph for itself, the parts share one plan's parses, as a cold start's do. Fallback: a known
  graph is planned again, once.
- **The tests count, never time** (`rule:testing/perf-two-mechanisms`). Stage 1's test is written on
  the shape that fails. The existing `a_cold_start_with_a_valid_index_analyses_only_the_open_documents_entry`
  (`crates/nvs-lsp/tests/incremental.rs:1186`) passes on the generated tree, so the new test needs what
  `bun nv lsp-start`'s tree has and that one lacks: several programs each autoloading a library of their
  own, the server's start path (`crates/nvs-lsp/src/server.rs:784` `start_index`) with its workers, or
  files that report an error. Stage 1 finds which. The tree is generated in the test with neutral names
  (`Blog`, `Shop`), never copied from `apps/registry`.
- **The peak is measured, not tested.** "No higher than a cold start" is read from `bun nv lsp-start`'s
  peak figure on Windows and, with goal `allocator-returns-memory`'s `--linux`, on Linux. A memory peak
  differs by machine, so it is a figure in the commit body and in
  `docs/rules/ide/the-server-is-synchronous.md`, not a bound in a test.
- **The interner's baseline moves only when it is rebuilt or the tree first settles,** if stage 3 shows
  it grows across settled edits. Fallback: it is dropped once it has doubled since the last cold
  settle. The existing `the_session_interner_is_rebuilt_once_it_doubles` (`incremental.rs:1067`) keeps
  passing.
- **The growth per edit is fixed only if it is Novis's.** Stage 3 measures it after
  `allocator-returns-memory` landed. If live memory is flat and only the allocator's figure grows, it is
  recorded in the rule and left. If live memory grows, its owner is found and freed.

**What stops it.** One attempt per item and two sessions per stage. If stage 1 has not found the cause
after two sessions, the counted test still lands, ignored as below, the findings go to `### State`, and
the session ends `BLOCKED cause of the warm start's work not found in two sessions`. An item that cannot
land in one attempt goes to `### Backlog` with what blocked it.

**Lanes.** It runs after `allocator-returns-memory`, which is the gate for stage 3: `Cargo.toml` names
`mimalloc`. Stages 1 and 2 touch only `crates/nvs-lsp/` and could run as a side goal beside it. Both goals
write `docs/rules/ide/the-server-is-synchronous.md`, so that file's edits go one after the other.

**Website.** One `fixed` entry for `nvs lsp`: the language server starts on an unchanged project without
analysing it again. It goes in stage 3.

## Stages

### 1. the cause is found, and a counted test of a warm start fails on it

**Split:** none. The reading is one thread through `index.rs` and `server.rs`.

- [ ] Reproduce once: `bun nv lsp-start --copies 6 --cold`, then `bun nv lsp-start
  .agent-tmp/lsp-start/tree`, and read the two `index work:` lines. `bun nv relink --build` first if the
  release binary is older than `crates/`.
- [ ] Find which entries wait after `crates/nvs-lsp/src/index.rs:787` (`loaded`) and why, and how they
  are dispatched at `index.rs:1280`. Write the cause in two or three sentences in `### State`.
- [ ] `crates/nvs-lsp/tests/incremental.rs:1183`: `a_warm_start_on_an_unchanged_tree_of_many_programs_does_no_work`
  and `a_warm_start_parses_each_file_at_most_once`, on a generated tree with the failing shape, through
  the path the server takes. The first asserts `parsed == 0` and `checked == 0` once every waiting entry
  settles with no document open. The second opens one document and asserts that `parsed` is at most the
  number of files the tree has. Both carry `#[ignore = "fails until lsp-warm-start stage 2"]`, and
  `cargo test --test incremental -- --ignored a_warm_start` runs once and shows both fail.
  `rule:ide/the-index-is-incremental-and-persistent`

### 2. a warm start on an unchanged tree parses and checks what the rule says

- [ ] The fix, at the site stage 1 named (`crates/nvs-lsp/src/index.rs:787` or `:1280`), as
  § *Standing decisions* says. Both tests lose their `#[ignore]` and pass.
- [ ] `crates/nvs-lsp/src/index.rs:719`: `load_from`'s doc says which entries wait, as the code now does.
- [ ] `bun nv lsp-start .agent-tmp/lsp-start/tree` after a cold start: `parsed=0 checked=0`, and the peak
  is no higher than the cold start's. Both figures go in the commit body.
- [ ] `docs/rules/ide/the-index-is-incremental-and-persistent.md:5` is reread. It changes only if an
  entry with an error still waits, and then it says when.

### 3. the growth per edit and the type interner are measured, and what grows is bounded

Gate: `Cargo.toml` names `mimalloc` (`allocator-returns-memory` landed).

- [ ] `bun nv lsp-start --copies 6 --edits 160 --kind public`, on Windows and with `--linux`: private
  memory before and after, and the growth per edit. Then whether the live bytes grow, read from the
  allocator's statistics or a heap profile.
- [ ] `crates/nvs-lsp/tests/incremental.rs:1067`: `the_session_interner_stays_bounded_across_settled_edits`
  makes many public edits with a settle after each, and asserts that `Documents::interner_len`
  (`crates/nvs-lsp/src/document.rs:204`) stays within twice its size after the first settle. Run once
  by name. If it fails, `crates/nvs-lsp/src/session.rs:233` (`settled`) and the drop at `session.rs:149`
  change as § *Standing decisions* says.
- [ ] If live bytes grow per edit, the owner is found and freed, with a test that counts it.
- [ ] `docs/rules/ide/the-server-is-synchronous.md:41`: the warm start's figures and the figures per
  edit beside the cold start's.
- [ ] `website/src/data/changes.json:1`: one `fixed` entry for `nvs lsp`, written to AGENTS.md § *Text
  an end user reads*. Then `bun nv site --check stale`, `changes` and `review` green.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Nothing is built, and the cause is not known. § *Why*'s figures are from `bun nv lsp-start` on Windows.

The live bytes per edit are already measured, on Linux under jemalloc's heap profile (`LD_PRELOAD` of
the distro's `libjemalloc.so.2`, `MALLOC_CONF=prof:true,lg_prof_sample:16,lg_prof_interval:27`), on
the `--copies 6` tree. Each dump's stacks were scaled as `jeprof` scales them. Over 300 `public` edits
and over 300 `member` edits, the live heap at the quiet points between analyses stayed at 133-136 MB
from the first edit to the last. A line fitted over the `public` run grew 1.8 MB in all. Resident
memory under jemalloc grew 0.1 MB per edit. So the private growth per edit on Windows is the heap
keeping freed pages, and stage 3's live-bytes item has its answer. These edits added no types the
interner lacked, so its bound still needs stage 3's test. A start that found the index file peaked at
1994 MB resident on Linux, against 705 MB for a cold start, so the start-up bug shows on Linux too.

### Next

Stage 1, `crates/nvs-lsp/src/index.rs`, `crates/nvs-lsp/src/server.rs` and
`crates/nvs-lsp/tests/incremental.rs`: reproduce, find the cause, write the two counted tests.

### Backlog
