---
looper: 1
title: a new process starts from what the last one proved
summary: "Reached when nvs test, nvs check, nvs run and a server start read each file's recorded reads, diagnostics and function keys from the data folder's store, skip checking, lowering and emitting every file whose reads did not move, and take its code from the store; a cached result equals a fresh one after every kind of edit; a run on an unchanged tree of 160 files checks no file; and the store stays within its eviction bound."
context: [crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file.rs, crates/nvs-lsp/src/graph.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md]
stages:
  - id: 1
    title: "the rules say what the store keeps for a warm start, and why it is trusted"
    status: done
    context: [docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md, docs/rules/ide/the-index-is-incremental-and-persistent.md]
  - id: 2
    title: "the counted tests exist and fail on today's code"
    status: done
    context: [crates/nvs-cli/tests/incremental_reload.rs]
  - id: 3
    title: "each file's record is written to the store and read back by every new process"
    status: open
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/runner.rs, crates/nvs-cli/src/script.rs]
  - id: 4
    title: "the feature proofs and the website"
    status: open
    context: [docs/examples/tools/cli/nvs-check/about.md, website/src/data/changes.json]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: warm
    stage: 3
    name: "a second nvs check, nvs test and server start on an unchanged tree of 160 files check, lower and emit no file, and a body edit checks one"
    run: [cargo, test, --test, warm_start]
    tests: [a_second_check_of_an_unchanged_tree_checks_no_file, a_second_test_run_of_an_unchanged_tree_checks_no_file, a_server_start_on_an_unchanged_tree_lowers_and_emits_no_file, a_body_edit_between_two_runs_checks_one_file]
    timeout: 1800
  - id: oracle
    stage: 3
    name: "a warm start reports what a cold one does after every kind of edit, and a damaged record is a miss"
    run: [cargo, test, --test, warm_start]
    tests: [a_warm_start_reports_what_a_cold_one_does_after_every_kind_of_edit, a_damaged_or_foreign_record_is_a_miss]
    timeout: 1800
  - id: proofs
    stage: 4
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, warm-start]
    timeout: 600
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, warm-start]
    timeout: 900
---

# a new process starts from what the last one proved

## Why

Every new process checks the whole program from nothing. `nvs check`, `nvs test` and `nvs run` start a
process per call, and a server start does the same. The artifact store already skips code generation on
a warm start, but never the front end (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`), and
`back-end-costs-what-changed` keys a function from the change graph, which a new process does not have.
An agent runs `nvs check` and `nvs test` after nearly every edit, so on a project of 1,000 files and more
each call costs a whole-program check where one file changed.

## Standing decisions

**The user's calls.** A new process starts from what the last one proved, and memory is not spent on it
(the user, 2026-11-30, "do all your recommendations"). The goal follows `back-end-costs-what-changed`.

**The session's calls, unconfirmed by the user, each with its fallback:**

- **The record is id-free and lives in the store.** Per source file, keyed by the file's text digest and
  the configuration and extension hash: its recorded reads as paths and digests, its rows' hashes, its
  diagnostics as text with positions, and its function keys. No `SourceId` or `TypeId` is written, so
  nothing in it belongs to one process. It sits in the data folder's store beside the machine code
  (`crates/nvs-cli/src/cache/per_file.rs:1`), under the same header, checksum and eviction.
- **The store is trusted where the index file is not.** The language server's index file lives in the
  project and is untrusted input (`rule:ide/the-index-is-incremental-and-persistent`), so
  `one-change-graph` declines check outputs from it. The store lives in the private data folder, and the
  server already runs machine code from it. A record that fails its checksum, names another environment
  or does not decode is a miss, never an error (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`).
  This reverses `one-change-graph`'s "`nvs check` never reads stored results" for the store alone; the
  index file stays unread by `nvs check` and `nvs serve`.
- **A warm process still parses every file.** It parses each file on every core and cuts its rows, which
  a file's text alone decides. A file whose recorded reads all match is not checked, lowered or emitted:
  its diagnostics come from the record and its code from the store. A file whose reads moved is checked
  as now. Fallback: if a record cannot stand in for a check in one attempt, it skips lowering and
  emitting only, and the check skip goes to `### Backlog`.
- **The equivalence oracle is the safety net.**
  `a_warm_start_reports_what_a_cold_one_does_after_every_kind_of_edit` compares diagnostics and the
  emitted code of a warm and a cold process after each kind of edit. A difference is a missing read,
  never a reason to skip less by hand.
- **It costs no memory at rest.** The record is read, used and dropped. On disk it is a few hundred bytes
  per file, inside `opcache.file_cache_max_size` (256 MiB).
- **Test cost is budgeted.** This goal's new Rust tests add at most 30 s to a debug `cargo test` in
  total. Every tree a test generates has at most 200 files, and lives in memory where the test allows.
  "The same work at every size" is proven by exact counts at two small sizes, 20 and 160 files, because
  a count is exact at any size. A run on the large `--copies 16` tree (`bun nv serve-mem`,
  `bun nv lsp-start`) is a one-time acceptance check of its stage, never a CI step and never
  `floor: true`. This goal's checks need none.

**Declined.** Writing check outputs with their ids: they belong to one process. A daemon that keeps the
graph between `nvs check` calls: a resident process the user did not start, and a local socket that
answers about the source.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`,
and the session ends `BLOCKED <the stage> not landed in two sessions`.

**Lanes.** One lane: stage 3 touches `main.rs`, `runner.rs` and `script.rs`, which the goals before it
change.

**Website.** A `changed` entry: `nvs check`, `nvs test` and `nvs serve` start from the last run's work.

## Stages

### 1. the rules say what the store keeps for a warm start, and why it is trusted

- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:1`: a warm hit skips the
  check of every file whose recorded reads match, with the record's contents and § *Declined*.
- [x] `docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md:1`: the record is a
  fourth payload with its own magic.

### 2. the counted tests exist and fail on today's code

- [x] `crates/nvs-cli/tests/warm_start.rs:1`: the six tests of the two checks, on generated trees of 20
  and 160 files under neutral names, each with `#[ignore = "fails until warm-start stage 3"]` except
  the four of `warm`, which run and fail now. Each is run once by name.

### 3. each file's record is written to the store and read back by every new process

- [ ] `crates/nvs-cli/src/cache/per_file.rs:1`: the record payload, written after the swap as the code is.
- [ ] `crates/nvs-lsp/src/graph.rs:1`: a graph can be seeded from records, and a seeded result is
  revalidated as any other.
- [ ] `crates/nvs-cli/src/main.rs:1127`, `crates/nvs-cli/src/runner.rs:424` and
  `crates/nvs-cli/src/script.rs:1870`: `nvs check`, `nvs test`, `nvs run` and a server start seed their
  graph from the store.
- [ ] The six tests lose their `#[ignore]` and pass, run once by name.

### 4. the feature proofs and the website

- [ ] `docs/examples/tools/cli/nvs-check/about.md:1`: a second check costs what changed.
- [ ] `website/src/data/changes.json:1`: the entry of § *Standing decisions*.
- [ ] `bun nv proofs --owed --goal warm-start` names nothing.

### 5. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done; each took one session. Stage 2 landed in `74bb22c703`:

- `crates/nvs-cli/tests/warm_start.rs`: six tests on trees of 20 and 160 parts, `partK.nvs`
  requiring `part{K-1}.nvs`, with `app.nvs` and `app_test.nvs` requiring the last. The four of
  `warm` run and fail on the warm assertion alone: the cold run counts every file (21 at 20 parts),
  and the warm run counts 21 again where `0` (or `1` after a body edit) is owed. The two of
  `oracle` are `#[ignore = "fails until warm-start stage 3"]`. The damaged-record case finds a
  record by the `NVSR` magic at byte 78 of a file under `<data>/cache`, and expects one per file.
- The counts they read. `--count`'s `compile:` line ends with `checked=` (`Checked::checked`,
  `crates/nvs-cli/src/main.rs:1068`), and `nvs run --count` adds `lowered=` and `emitted=`.
  `nvs test --count` is new (`runner::Flags::count`) and prints `nvs check`'s line before the suite
  runs. A server's start writes one `program loaded` record per compiled entry
  (`Compiler::loaded`, `crates/nvs-cli/src/script.rs:1072`; `Reports::loaded`,
  `crates/nvs-cli/src/reload.rs:1152`), with `program reloaded`'s counts. Today a second start
  already emits `0` and reuses every function; it checks and lowers every file.
- `docs/reference/tools/10-cli.md` names `checked`, `lowered` and `nvs test --count`. The help of
  `nvs test --count` is new, so stage 4's `site --check stale` will name the `nvs test` page.

Nightly 47011566395 tested `9967a08c26`, before the fixes now on `main`: `supply chain`
(`c5293170b9`), the `proofs` job's debug viewer shot (`95a071d71e`) and both `nvs-lsp` tests on
Linux (`b366c0bc31`, `ac287f70b1`). Its macOS failure is the reload race in § *Backlog*. No
nightly has run on a later commit yet.

### Next

Stage 3, the record. `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`,
`rule:packaging/an-artifact-is-one-immutable-content-addressed-file`

- [ ] `crates/nvs-cli/src/cache/per_file.rs:1`: the `NVSR` payload, keyed as the rule says, written
  after the swap as the code is.
- [ ] `crates/nvs-lsp/src/graph.rs:340`: a graph seeded from records, revalidated as any other.
- [ ] `crates/nvs-cli/src/main.rs:1542` (the kept session's check), `crates/nvs-cli/src/runner.rs:424`
  and `crates/nvs-cli/src/script.rs:1870`: `nvs check`, `nvs test`, `nvs run` and a server start
  seed their graph from the store. Without a session, `checked` is every file
  (`crates/nvs-cli/src/main.rs:1578`), so a new process needs a seeded session to count less.
- [ ] `crates/nvs-cli/tests/warm_start.rs:1`: the six tests lose their `#[ignore]` and pass, run
  once by name.

Expected red until stage 3 lands: the four `warm` tests in `crates/nvs-cli/tests/warm_start.rs`, in
`cargo test` and in CI.

### Backlog

- [ ] `crates/nvs-cli/tests/incremental_reload.rs:346`: on macOS-aarch64 alone, nightly 47011566395
  failed three tests with `"checked":0` while `compiled` and `written` moved: the body edit, the
  signature edit (whose size changes, so a stamp cannot hide it) and the 20-file size case. The push
  run of the same commit passed them on macOS, so it is a race, not a platform rule. The whole case
  took 0.11 s. The count comes from `session.walked()` in `crates/nvs-cli/src/main.rs:1546`, and a
  file is walked only where `Graph::check` (`crates/nvs-lsp/src/graph.rs:340`) finds a moved read.
  If the next nightly on a later commit shows it again, read which pass checked `a.nvs`: a second
  compile (watcher or timed pass) that checked it before `nvs reload`'s compile would leave the
  reload's record at `0`.
