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
    title: "the record's codec writes a file's check output id-free and reads it into a new interner"
    status: done
    context: [crates/nvs-types/src/partial.rs, crates/nvs-types/src/expr_table.rs, crates/nvs-types/src/ty.rs]
  - id: 4
    title: "nvs check and nvs test seed their graph from each file's record"
    status: done
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/runner.rs, crates/nvs-lsp/src/graph.rs]
  - id: 5
    title: "nvs run and a server start take each file's lowered part and code from the store"
    status: done
    context: [crates/nvs-cli/src/script.rs, crates/nvs-ir/src/lower/reuse.rs]
  - id: 6
    title: "the feature proofs and the website"
    status: open
    context: [docs/examples/tools/cli/nvs-check/about.md, website/src/data/changes.json]
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: warm
    stage: 5
    name: "a second nvs check, nvs test and server start on an unchanged tree of 160 files check, lower and emit no file, and a body edit checks one"
    run: [cargo, test, --test, warm_start]
    tests: [a_second_check_of_an_unchanged_tree_checks_no_file, a_second_test_run_of_an_unchanged_tree_checks_no_file, a_server_start_on_an_unchanged_tree_lowers_and_emits_no_file, a_body_edit_between_two_runs_checks_one_file]
    timeout: 1800
  - id: oracle
    stage: 5
    name: "a warm start reports what a cold one does after every kind of edit, and a damaged record is a miss"
    run: [cargo, test, --test, warm_start]
    tests: [a_warm_start_reports_what_a_cold_one_does_after_every_kind_of_edit, a_damaged_or_foreign_record_is_a_miss]
    timeout: 1800
  - id: proofs
    stage: 6
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, warm-start]
    timeout: 600
  - id: close
    stage: 7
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
- **The record carries the file's whole check output, id-free** (the third session, 2026-12-03, which
  found that diagnostics and reads cannot stand in for a check). Everything after the check reads
  every file's part of the expression table: `nvs check` lowers the whole program for its copy and
  form warnings (`crates/nvs-cli/src/main.rs:1655`) and conceals secret literals from it (`:1675`),
  and `nvs run`, `nvs test` and a server lower every file from it and build the route table from it
  (`crates/nvs-cli/src/script.rs:2399`, `:2511`). A file not walked has no part, so a record of
  diagnostics alone skips a walk only where the whole program hits, and never on a body edit. So the
  record holds the file's `nvs_types::partial::FileOutput`: its expression-table part, rows, tables,
  sites, uses and anonymous-function start. A type is written as its structure and interned into the
  reading process's interner; a span is a byte range in a file named by its canonical path, mapped to
  the reading process's id. A decoded output goes into the `CheckCache` as a kept one, so
  `Graph::check` compares its reads as it compares any other's. The codec covers every field by an
  exhaustive destructuring, so a new field of the table does not compile until the codec writes it;
  no contributor has to remember it. Trade-offs: simplicity spends one codec over the expression table
  and a format version that moves with the checker's types; memory at rest is nothing a cold check
  does not hold; on disk a record is about the size of the file's part in memory, about 10 KB for a
  file of 220 bytes (`crates/nvs-lsp/src/session.rs`'s figure), inside the 256 MiB bound. The lowered
  part goes the same way: each file's stubs (`nvs_ir::lower::reuse`), keyed as `lowering_keys` keys
  them (`crates/nvs-cli/src/script.rs:2591`) with the file's canonical path in place of its id.
  Declined: a record of diagnostics alone with a whole-program fallback, which reaches neither a body
  edit nor any run, test or server start. Fallback: if the codec cannot cover a field in one attempt,
  a file whose output holds that field is a miss, recorded in the record as "not reusable", and the
  field goes to `### Backlog`.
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
- **It costs no memory at rest.** The record is read, used and dropped. On disk it is about the size of
  the file's check output in memory, inside `opcache.file_cache_max_size` (256 MiB).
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

**Lanes.** One lane: stages 4 and 5 touch `main.rs`, `runner.rs` and `script.rs`, which the goals before it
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

### 3. the record's codec writes a file's check output id-free and reads it into a new interner

**Split:** one session; the codec is one crate's, so no subagent.

- [x] `crates/nvs-types/src/partial.rs:166`: `FileOutput::encode` and `FileOutput::decode`, over every
  field by an exhaustive destructuring, the expression-table part's fields
  (`crates/nvs-types/src/expr_table.rs:1761`) the same way. A type is written as its structure
  (`crates/nvs-types/src/ty.rs:37`) and interned on decode; a span as a byte range under a file
  index into a path list the caller gives. Anything that does not decode is `None`.
  - [x] the trait, the writer and reader, and the three macros in `crates/nvs-types/src/record.rs`
  - [x] every nested type's codec in its own module, and the foreign ones in `record.rs`
  - [x] each `&'static str` read back from a closed list, a diagnostic code from `code::ALL`
- [x] A round-trip test in `nvs-types`: check a program of several files, encode each output, decode
  it into a fresh interner, fold, and get the same diagnostics and the same lowered program.
  - [x] `a_recorded_output_read_into_a_new_interner_folds_to_a_whole_check` in
    `crates/nvs-types/tests/partial_check.rs`: no file walked, and the diagnostics and the table's
    canonical text equal a whole check's with the new interner. The table is what lowering reads;
    the lowered and emitted program is compared by stage 5's oracle.
  - [x] a short record, a shifted one and a file missing from the list are each `None`
- [x] The two rules say the record holds the check output: `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md`
  loses "a change to the checker's types is not a format change", and the format version moves with
  the codec.

### 4. nvs check and nvs test seed their graph from each file's record

- [x] `crates/nvs-cli/src/cache/per_file.rs:1`: the `NVSR` payload: the key the rule gives, the
  record's uses and reads, and the encoded output; written once the check ends.
- [x] `crates/nvs-lsp/src/graph.rs:321`: a graph seeded from records: each decoded output goes into
  `checks` with its reads and stamp, so `Graph::check` revalidates it as any other.
- [x] `crates/nvs-cli/src/main.rs:1530`, `crates/nvs-cli/src/runner.rs:424`: `nvs check` and
  `nvs test` keep a lean session seeded from the store. Without a session, `checked` is every file
  (`crates/nvs-cli/src/main.rs:1578`).
- [x] The check and test cases of `crates/nvs-cli/tests/warm_start.rs`, the body edit and the damaged
  record pass, run once by name; the damaged case loses its `#[ignore]`.

### 5. nvs run and a server start take each file's lowered part and code from the store

- [x] `crates/nvs-ir/src/lower/reuse.rs:64`: a file's stubs written and read id-free, into the record.
  - [x] `nvs_types::record`'s `Codec`, `Writer`, `Reader` and macros usable from `nvs-ir`.
  - [x] a codec for a stub `Function`, `Stub`, `Linked`, `effects::Own` and `Class`, by the macros.
  - [x] `Reusable` encodes one file's part, and the entry file's part carries `order` and `lent`.
- [x] `crates/nvs-cli/src/script.rs:2610`: `lowering_keys` names a file by its canonical path, so a
  key holds across processes, and a server start and `nvs run` seed the reusable parts from records.
  - [x] a server's compile seeds its check from records, and writes them after the swap (`49cc8602ee`).
  - [x] `lowering_keys` hashes the canonical path in place of `SourceId::index`.
  - [x] a compile with no `Kept` builds a `Reusable` from the records, and writes each part after the swap.
- [x] The six tests pass, run once by name. The oracle already lost its `#[ignore]` in stage 4.

### 6. the feature proofs and the website

- [ ] `docs/examples/tools/cli/nvs-check/about.md:1`: a second check costs what changed.
- [ ] `website/src/data/changes.json:1`: the entry of § *Standing decisions*.
- [ ] `bun nv proofs --owed --goal warm-start` names nothing.

### 7. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 5 are done. Stage 5 took two sessions (`49cc8602ee`, `c1bd62d7da`), and every case in
`crates/nvs-cli/tests/warm_start.rs` passes, the server's included (`lowered:0` warm).

- **The codec is shared.** `nvs_types::record` (`crates/nvs-types/src/record.rs`) makes `Codec`,
  `Writer`, `Reader`, `encode_with`, `decode_with` and the three macros public and doc-hidden.
  `crates/nvs-ir/src/stored.rs` writes every type a stub reaches. A `Function` with blocks, debug
  tables or candidates, a `ParamChecks` with pending types, and a `Class` with constants,
  attributes, codecs or defaults fail the encode, so that file is lowered in the next process.
- **The parts.** `Reusable::encode_file`, `encode_program`, `from_program`, `add_file` and `holds`
  (`crates/nvs-ir/src/lower/reuse.rs`). The CLI stores them as `NVSR` records with no reads under
  `record::part_key` and `record::program_key` (`crates/nvs-cli/src/cache/per_file/record.rs`).
  `lowering_keys` (`crates/nvs-cli/src/script.rs`) hashes the canonical path.
- **The read and the write** are in `Compiler::compile`: with no `Kept`, `record::reusable` builds
  the parts the store has; after `keep_lowering`, `record::prepare_parts` adds each file lowered
  now and the program's part to `Compiled::records`, which `store_after_swap` writes.
- **The limit**, in the rule and the module doc: a new process has no code-generator records, so a
  start after an edit lowers the whole program once. Only an unchanged tree skips the lowering.

Nightly 47011566395 tested `9967a08c26`, before the fixes now on `main`: `supply chain`
(`c5293170b9`), the `proofs` job's debug viewer shot (`95a071d71e`) and both `nvs-lsp` tests on
Linux (`b366c0bc31`, `ac287f70b1`). Its macOS failure is the reload race in § *Backlog*. No
nightly has run on a later commit yet, so the sweep's five jobs on that run need nothing more.

### Next

Stage 6, one session: the feature proofs and the website, by the items under § *Stages*.

- `bun nv proofs --owed --goal warm-start` names `tools:cli/nvs-check` and `tools:cli/nvs-test`,
  each `reviewed`: their pages are to be reread and stamped. Start at
  `docs/examples/tools/cli/nvs-check/about.md` and `docs/examples/tools/cli/nvs-test/about.md`:
  each says in one plain paragraph that a second run on an unchanged tree checks no file, and a
  body edit checks the edited file. `nvs serve`'s page (`bun nv proofs --id` finds it) gets the
  same sentence for a start. Follow AGENTS.md § *Text an end user reads*.
- `website/src/data/changes.json`: one `changed` entry, as § *Standing decisions* § *Website* says.
- Then `bun nv site --check stale`, `changes` and `review` as `rule:testing/every-change-reaches-the-website` says.

Nothing is expected red.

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
- [ ] `nvs check <folder>` (`crates/nvs-cli/src/main.rs`, `run_check`'s `Some((entry, text))` arm)
  keeps no session: its map carries the folder's generated entry as an overlay, and a session's
  pinned map would replace it. It checks every file, as before this goal. `Program::front_end` shows
  the way: start from the session's map, then overlay.
- [ ] `nvs test --watch` (`watch_program_tests`) keeps its session between passes but no store, so
  its first pass checks every file.
- [ ] Production (`[opcache] incremental` off) computes no lowering keys, so a production start or
  `nvs run` there lowers every file; its code still comes from the store. Its compile keeps no
  code-generator records (`unit_for_kept` with `keep` false), so it has no stubs to write. Closing
  it needs `compile_and_store` to return the records without keeping the code.
