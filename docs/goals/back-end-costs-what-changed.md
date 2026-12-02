---
looper: 1
title: "a reload lowers, emits and places only what the change reached"
summary: "Reached when a reload lowers each source file as its own part of the change graph, emits only the functions whose lowered part or read declarations moved, builds class descriptors as a fold of per-file parts, and under [opcache] incremental places only the files whose code moved while unchanged code is shared between program versions; the program reloaded record counts the functions lowered and emitted and the bytes placed; counted tests hold a body edit's work flat at 110, 220 and 440 files and prove every reused function equal to a fresh compile; and sixty reloads of the 1,400-file tree in development grow no more than the bound after the twentieth, on Windows and on Linux."
context: [crates/nvs-cli/src/script.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file.rs, crates/nvs-codegen/src/lib.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md, docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md]
stages:
  - id: 1
    title: "the rules say a reload lowers, emits and places only what the change reached"
    status: done
    context: [docs/rules/config/opcache-revalidation-is-system-class.md]
  - id: 2
    title: "the counted tests exist and fail on today's code, and the record counts the back end's work"
    status: done
    context: [crates/nvs-cli/tests/incremental_reload.rs, crates/nvs-cli/src/reload.rs]
  - id: 3
    title: "each source file is lowered as its own part of the change graph"
    status: done
    context: [crates/nvs-ir/src/lower/mod.rs, crates/nvs-ir/src/ownership.rs]
  - id: 4
    title: "only the functions whose lowered part or read declarations moved are emitted"
    status: open
    context: [crates/nvs-codegen/src/pool.rs, crates/nvs-ir/src/lower/mod.rs, crates/nvs-ir/src/ownership.rs]
  - id: 5
    title: "class descriptors and declarations are folds of per-file parts"
    status: open
  - id: 6
    title: "under incremental, only changed files are placed, and unchanged code is shared between versions"
    status: open
    context: [crates/nvs-runtime/src/lib.rs]
  - id: 7
    title: "the work stays flat at 110, 220 and 440 files, and memory stays flat over sixty reloads of the large tree"
    status: open
    context: [tools/nv/cmd/serve-mem.ts]
  - id: 8
    title: "the feature proofs and the website"
    status: open
    context: [docs/examples/tools/server/nvs-reload/about.md, website/src/data/changes.json]
  - id: 9
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: record
    stage: 2
    name: "the program reloaded record counts the functions lowered and emitted and the bytes placed"
    run: [cargo, test, --test, incremental_reload]
    tests: [the_reload_record_counts_lowered_emitted_and_placed_work]
    timeout: 1800
  - id: lowered
    stage: 4
    name: "a body edit lowers its own file alone"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_lowers_only_its_own_file, no_unchanged_files_ir_is_held_after_a_reload, a_reload_stats_no_store_entry_and_writes_after_the_swap]
    timeout: 1800
  - id: emitted
    stage: 4
    name: "a body edit emits one function, a signature edit emits the functions that read it, and every reused function equals a fresh compile"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_emits_one_function, a_signature_edit_emits_only_the_functions_that_read_it, every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit]
    timeout: 1800
  - id: descriptors
    stage: 5
    name: "a body edit rebuilds no class descriptor, and a property edit rebuilds only its class's"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_rebuilds_no_class_descriptor, a_property_edit_rebuilds_only_its_classs_descriptor]
    timeout: 1800
  - id: shared
    stage: 6
    name: "under incremental a body edit places one file, two versions share every unchanged file's code, and production places as before"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_places_only_its_own_file, two_versions_share_every_unchanged_files_code, a_shared_file_is_freed_when_its_last_version_ends, a_production_server_places_one_mapping_with_direct_calls]
    timeout: 1800
  - id: flat
    stage: 7
    name: "a body edit's lowered, emitted and placed counts are the same at 110, 220 and 440 files"
    run: [cargo, test, --test, incremental_reload, a_body_edit_costs_the_same_work_at_every_program_size]
    tests: [a_body_edit_costs_the_same_work_at_every_program_size]
    timeout: 1800
  - id: flat-reloads
    stage: 7
    name: "sixty reloads of the large tree grow no more than the bound after the twentieth, on Windows"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --reloads, "60", --edit, method, --warm, "20", --max-growth, "0.75", --max-rise, "300"]
    timeout: 3600
  - id: flat-reloads-linux
    stage: 7
    name: "sixty reloads of the large tree grow no more than the bound after the twentieth, on Linux"
    run: [bun, nv, serve-mem, --linux, --copies, "16", --mode, development, --reloads, "60", --edit, method, --warm, "20", --max-growth, "0.75", --max-rise, "300"]
    timeout: 3600
  - id: proofs
    stage: 8
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, back-end-costs-what-changed]
    timeout: 600
  - id: close
    stage: 9
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, back-end-costs-what-changed]
    timeout: 900
---

# a reload lowers, emits and places only what the change reached

## Why

`one-change-graph` makes the front end of a reload cost what a change reaches: a body edit parses and
checks one file. The back end after it still costs the whole program on every reload, so a save on a
project of 1,000 files and 200,000 lines cannot be live in under a second, which the user wants.

- **Every reload lowers the whole program.** `compile` (`crates/nvs-cli/src/script.rs:1870`) calls
  `nvs_ir::lower::lower_program` over every file the program reached (`script.rs:1949`,
  `crates/nvs-ir/src/lower/mod.rs:897`), then the ownership pass over all of its functions
  (`crates/nvs-ir/src/ownership.rs:158`).
- **Every reload emits every function to find which ones changed.** A function's key is a BLAKE3 hash of
  its printed Cranelift IR (`crates/nvs-codegen/src/lib.rs:3523`), so `compile_some`
  (`lib.rs:3208`) emits every function, including the ones it reuses: "a function it already holds costs
  its emit and its key here" (`lib.rs:1526`). Only the Cranelift compile is skipped.
- **Every reload declares every function and builds every class descriptor** (`lib.rs:3310`,
  `lib.rs:1571`).
- **Every reload places the whole program's code again.** `place`
  (`crates/nvs-cli/src/cache/per_file.rs:454`) maps one region and copies every function into it. The
  module doc puts it at 29 MB for 440 files and an estimated 1–2 s at 100 times that size, and defers
  sharing "until a measured program needs it" (`per_file.rs:44`). The rule names both remaining costs
  (`docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:33`).

The counts in `program reloaded` (`crates/nvs-cli/src/reload.rs:1116`) are flat for checking and
compiling already: a body edit checks one file and compiles one function. They say nothing about the
lowering, the emit and the placement, which is why those costs were not visible.

## Standing decisions

**The user's calls.** Reach the best performance for fast code changes and a fast development pace, at
1,000 files and 200,000 lines and more. Memory stays consistent over long periods and does not leak
(the user, 2026-11-30). The goal follows `one-change-graph`, whose graph it extends.

**The skip of an unchanged file's lowering is stage 4's, as a per-function stub record** (the user,
`d26`, 2026-12-02). Stage 3 landed per-file lowering and the store after the swap, and not the skip.
Stage 4 takes the skip with a fresh budget of two sessions. A function whose file is not lowered
again is a stub in the linked program, and the stub carries what every reader of the program reads
of it. Its first item made a `CopyCount` site a relocation, so no reused code reads a number that
depends on another function.

**The stub record gets two more sessions in stage 4, then stage 5 follows** (the user, `d27`,
2026-12-02). The emit skip landed in `d26`'s two sessions. The lowering skip, the per-function stub
record, takes two more, counted from `d27`, and stage 5 comes after them.

**The lowering skip gets two more sessions, then stage 5 follows** (the user, `d28`, 2026-12-02).
`d27`'s two sessions landed the stub type and the stub's effect summary. The rest, mapped in
`### Backlog`, takes two more sessions counted from `d28`. A goal's reached-when and stage 7's
flat test both need a body edit to lower one file.

**The session's calls, unconfirmed by the user, each with its fallback:**

- **The back end joins the change graph.** A source file's lowered part is a graph query whose recorded
  reads are the file's check output and the rows its lowering read (layouts, enums, signatures of what it
  calls). A reload asks for the lowered parts of the program's files, and an unchanged part is not
  lowered again. Fallback: a lowering step that cannot be split per file in one attempt runs once over the
  program when the combined row hash of the program moved, and goes to `### Backlog`.
- **A lowered part is kept only until its functions are emitted.** What stays per file is its function
  keys, the reads that decide them, and the pieces. Lowering one changed file again needs the other files'
  declarations and layouts, never their IR, so no unchanged file's IR is held at rest. Cost of the
  choice: none at rest; a changed file is lowered once per change, as it is now.
- **The store is written after the swap, and its entries are known without a `stat`.** Today a compile
  asks the disk whether each source file's entry exists and writes the new ones before it returns
  (`crates/nvs-cli/src/cache/per_file.rs:764`), so a reload pays one `stat` per source file and every
  write, and on Windows every virus scan of a new file, before the new code is live. The compile keeps the
  set of entry keys it knows in memory, 32 bytes per source file, and writes the new entries, the list and
  the hint on the compile pool after the swap. A write that fails costs reuse at the next process start,
  never correctness, as now. `a_reload_stats_no_store_entry_and_writes_after_the_swap` counts the `stat`s
  and the order. As built, the writes run on the thread that compiled, right after the swap's
  record. That thread is the revalidate thread or the request's. No other thread is started, so
  `nvs reload` returns once its writes are made, and a test that reads the store after a reload
  finds them.
- **The ownership pass runs per function on the lowered part.** Where it reads another function's
  summary, that summary is a recorded read with early cutoff, like a row. Fallback: as above.
- **A stub that must be emitted lowers the whole program again.** The code generator returns
  `CodegenError::NotLowered` for it, and the reload lowers every file and compiles once more. A
  stub never carries IR to emit, so a missing read costs one more compile, never wrong code.
  Cost: a second lowering and emit on the rare reload where a stub's record does not hold.
- **Emit only what may have moved; the store key stays the emitted code's hash.** A function is emitted
  and keyed only when its lowered part or a declaration its emit reads moved. Every other function keeps
  its key and its piece from the last compile. The key in the store is unchanged, so no stored piece is
  read under a weaker key. The safety net is the equivalence oracle
  `every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit`: after each kind of edit, every
  reused piece's bytes and relocations equal a fresh whole-program compile's. A difference is a missing
  read, never a reason to widen what is emitted by hand.
- **Declarations and class descriptors are folds of per-file parts**, as `one-change-graph` stage 5 does
  for signatures. A body edit rebuilds neither.
- **Under `[opcache] incremental`, code is placed per source file, and unchanged code is shared.** Each
  source file's functions go into a mapping of their own. A call to a function in the same file stays
  direct. A call to a function in another file loads its address from the program version's call table,
  reached through the runtime context the call already carries, so an unchanged file's bytes are the
  same in every version and its mapping is shared. A mapping is counted by the versions that use it and
  freed when the last one ends. A reload places only the files whose code moved, and builds a new table.
  The stage picks the exact way a call reaches the table, as long as an unchanged file's bytes do not
  change.
- **Production keeps one mapping and direct calls.** `incremental` is `false` in production
  (`rule:config/a-startup-default-is-never-flipped`), and the table's extra load per call between files
  would be on the request path. A production reload is rare, so its placement stays a copy of the whole
  program. The cost in development is one load per call between files; requests in development are not
  the latency the ordering ranks.
- **What it spends, per process:** one table per program version, one pointer per function, and one
  mapping per source file, rounded to a page. On Windows a mapping reserves 64 KiB of address space, so
  1,400 files reserve about 90 MB of address space, of which only the pages written are committed. The
  module doc and the rule state it. Fallback: if a mapping per file costs more committed memory than the
  whole-program copy, files are packed into mappings of about 1 MB, each replaced whole when one of its
  files moves.
- **A version is always one consistent tree.** Shared mappings and reused pieces are keyed by content,
  so two versions never exchange code by accident. Before a swap, every file the program read is still
  compared with the disk, including files whose lowered part or code was reused, so a production deploy
  is exactly as safe as before (`edits-at-speed`). A request takes one version's table at its start and
  keeps it to its end, so it never runs a mix of two versions.
  `the_swap_compares_every_file_the_program_read_with_the_disk_including_reused_results` and
  `bun nv serve-mem --deploys` keep passing at every stage.
- **The counts are the proof.** `program reloaded` gains `lowered` (files), `emitted` (functions) and
  `placed` (bytes), and the tests read them. `rule:programs/less-work-is-taken`.
- **The memory bounds** are `edits-at-speed`'s, on the same tree: `--max-growth 0.75`, and `--max-rise`
  lowered to the measured rise plus a quarter in stage 7. They are never raised.
- **Test cost is budgeted.** This goal's new Rust tests add at most 30 s to a debug `cargo test` in
  total. Every tree a new test generates has at most 200 files, and lives in memory where the test
  allows. `a_body_edit_costs_the_same_work_at_every_program_size` already exists and keeps its sizes,
  110, 220 and 440 files. "The same work at every size" is proven by exact counts between small sizes,
  because a count is exact at any size. `benches/scaling/compiler/reload.nvs` keeps its `max`. The large tree is
  measured by `bun nv serve-mem` alone. Every run on the large `--copies 16` tree, `flat-reloads` and
  `flat-reloads-linux` among them, is a one-time acceptance check of its stage. It is never a CI step
  and never `floor: true`.

**Declined, for the rule's list in stage 1:**

- **A function key computed from the lowered IR in place of the emitted code.** It would key stored code
  by a hash that might miss a read, and a wrong key serves wrong code. The graph decides what is emitted,
  and the emitted code stays the key.
- **The call table in production.** It costs a load per call between files on the request path for a
  reload that happens a few times a day.
- **Patching call sites of shared code.** The old version may still run that code.

**What stops it.** One attempt per item and two sessions per stage, counted in `### State`. A stage that
cannot make its checks pass in two sessions keeps its tests ignored, writes its findings in `### State`,
and the session ends `BLOCKED <the stage> not landed in two sessions`. A part that takes its fallback
goes to `### Backlog` with what blocked it.

**Lanes.** Stage 1 is docs alone. Stages 3 to 6 share `crates/nvs-cli/src/script.rs` and
`crates/nvs-codegen/src/lib.rs` and run in order. Stage 3 needs `crates/nvs-lsp/src/graph.rs` from
`one-change-graph` stage 4. Stage 7 needs `bun nv serve-mem --copies` from `edits-at-speed` stage 1.

**Website.** A `changed` entry: `nvs serve` reloads a large program in the time its change takes.

## Stages

### 1. the rules say a reload lowers, emits and places only what the change reached

- [x] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:33`: the lowering, the
  emit and the placement cost what the change reached, and the `stat`s are the one cost left that grows.
- [x] `docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md:1`: placement per file
  under `incremental`, the call table, shared mappings, what they spend, and § *Declined* above.

### 2. the counted tests exist and fail on today's code, and the record counts the back end's work

- [x] `crates/nvs-cli/src/script.rs:240` and `crates/nvs-cli/src/reload.rs:1116`: `Rechecked::Swapped`
  and the record carry `lowered`, `emitted` and `placed`.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:311`: `the_reload_record_counts_lowered_emitted_and_placed_work`.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:267`: the three `lowered` tests and the `emitted`, `descriptors` and
  `shared` tests, each with `#[ignore = "fails until back-end-costs-what-changed stage <n>"]`.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:352`: `a_body_edit_costs_the_same_work_at_every_program_size`
  runs at 110, 220 and 440 files and compares `lowered`, `emitted` and `placed` too. It is ignored until
  stage 6.

### 3. each source file is lowered as its own part of the change graph

- [x] `crates/nvs-ir/src/lower/mod.rs:897`: `lower_program` becomes per-file parts and a link step.
  - [x] `lower_part` lowers one file into a `FilePart`, and `link` joins the parts in the old order.
  - [x] A linked `Program` counts its files in `nvs_ir::ir::held_files`.
- [x] `crates/nvs-cli/src/cache/per_file.rs:764`: the known entry keys in memory, and the writes on the
  compile pool after the swap.
  - [x] `Kept` holds the entry keys, and `prepare` asks the disk only without kept code (`probed`).
  - [x] `Pending` is written by `Compiler::store_after_swap` after the swap's record, which logs
    `program stored`.
  - [x] The record carries `probed` and `held`.
- [x] `no_unchanged_files_ir_is_held_after_a_reload` and
  `a_reload_stats_no_store_entry_and_writes_after_the_swap` run and pass. The skip of an unchanged
  file's lowering, and `a_body_edit_lowers_only_its_own_file` with it, moved to stage 4 (`d26`).

### 4. only the functions whose lowered part or read declarations moved are emitted

Its emit half used the two sessions from `d26`'s answer. Its lowering half has two more from
`d27`'s.

- [x] `crates/nvs-codegen/src/emit.rs:1965`: a `CopyCount` site's id is the function's
  `BaseKind::Copy` base plus its rank, a relocation (`Program::copy_site_rows`).
  - [x] `Base::all` counts each function's copy sites, and `script::copy_sites` lists rows in
    that order.
  - [x] `a_function_keeps_its_bytes_when_an_earlier_function_keeps_more_copies` passes.
- [ ] `crates/nvs-ir/src/lower/mod.rs:1453` (`link`): a stub record per function of an unchanged
  file stands in for its IR. It carries each count `Base::all` reads, its `MethodShape`, its copy
  and query site rows, its file, and its synthesized classes.
  - [x] `nvs_ir::ir::Stub` and `Function::to_stub`: the digest, the query and copy rows and the
    extension classes. The site walks read a stub, and the code generator keeps a stub's key or
    returns `CodegenError::NotLowered`
    (`a_stub_whose_record_holds_keeps_its_key_and_one_that_does_not_needs_lowering`).
  - [x] `link` takes a file's stubs in place of its part, with its synthesized classes
    (`lower_program_reusing`, `Program::reusable`, `crates/nvs-ir/src/lower/reuse.rs`).
  - [x] the summary fixed point and the copy rows take a stub's records.
    - [x] the fixed point solves each summary from `effects::Own`, the parts the ownership pass
      recorded on `Program::effects`, and `Program::stub` puts them on the stub
      (`a_stub_keeps_every_functions_effect_summary`).
    - [x] the copy rows and the forms rows take a stub's records (`ir::Linked`,
      `a_file_under_the_same_key_is_linked_from_its_stubs_as_a_fresh_lowering_links_it`).
- [x] `crates/nvs-ir/src/ownership.rs:162`: `run` reads a stub's summary from its record, and a
  link whose stub read a moved summary, or whose lent body's callee was lowered, gives `None`
  (`reuse::still_holds`).
- [ ] `crates/nvs-cli/src/script.rs:2369` (the `lower` closure): a part's fingerprint, kept in
  `Kept`, decides which files are lowered again. `Compiled::lowered` counts them.
- [x] `crates/nvs-codegen/src/lib.rs:3238`: `compile_some` emits only the functions whose lowered IR
  or read declarations moved, and takes every other function's key and piece from the last compile.
  - [x] `pieces::Record` (`crates/nvs-codegen/src/pieces.rs:215`): the IR digest with spans
    hidden, the key, and each read of `emit::Reading` with its answer.
  - [x] `UnitBuilder::kept_record` (`lib.rs:3607`) asks every read again and skips the emit.
  - [x] `a_function_whose_record_holds_is_not_emitted` (`crates/nvs-codegen/tests/pieces.rs`)
    passes, each kept key equal to a fresh emit's.
- [x] `crates/nvs-cli/src/cache/per_file.rs:757`: `compile_and_store` hands `Kept`'s records to the
  codegen, and `Kept` holds the records and the literals.
- [ ] `a_body_edit_lowers_only_its_own_file` loses its `#[ignore]` and passes, run once by name
  with the oracle. The two `emitted` tests pass, run with the oracle.

### 5. class descriptors and declarations are folds of per-file parts

- [ ] `crates/nvs-codegen/src/lib.rs:1571` and `lib.rs:3310`: each file's descriptors and declarations
  are a part with its own hash, and the fold runs again only where a part moved.
- [ ] The `descriptors` tests lose their `#[ignore]` and pass, run once by name.

### 6. under incremental, only changed files are placed, and unchanged code is shared between versions

- [ ] `crates/nvs-cli/src/cache/per_file.rs:454`: `place` maps per file under `incremental`, writes the
  version's call table, and shares the mapping of every file whose code did not move. Its module doc says
  what it spends.
- [ ] `crates/nvs-codegen/src/lib.rs:3447`: a call to a function in another file goes through the table
  under `incremental`, and stays direct otherwise.
- [ ] The `shared` tests and `a_body_edit_costs_the_same_work_at_every_program_size` lose their
  `#[ignore]` and pass, run once by name.

### 7. the work stays flat at 110, 220 and 440 files, and memory stays flat over sixty reloads of the large tree

- [ ] Run `flat` once by name, and it passes at 110, 220 and 440 files.
- [ ] Run `flat-reloads` on Windows and `flat-reloads-linux` in WSL. Lower `--max-rise` in both to the
  measured rise plus a quarter, and put the figures and each reload's wall time in the commit body.
- [ ] Where a bound fails, the owner is found through `serve-mem`'s thread and heap lines and fixed.

### 8. the feature proofs and the website

- [ ] `docs/examples/tools/server/nvs-reload/about.md:1`: a reload's cost follows the change.
- [ ] `website/src/data/changes.json:1`: the entry of § *Standing decisions*.
- [ ] `bun nv proofs --owed --goal back-end-costs-what-changed` names nothing.

### 9. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, so `bun nv site --check review`
  is green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 3 are done. Stage 4's emit half landed in `d26`'s two sessions. Its lowering half
used `d27`'s two sessions and the first of `d28`'s two. One session is left, and stage 5 comes
after it.

The `nvs-ir` half of the lowering skip landed (`379598475e`). `Program::reusable(keys, ir)`
takes each file's stubs under the caller's key, with the stubs of the lent bodies.
`lower_program_reusing(.., keys, &reusable)` lowers each file whose key is not kept, links the
rest from stubs, and returns the program with the count of files lowered. It returns `None` when
the program must be lowered whole. `crates/nvs-ir/src/lower/reuse.rs`'s module doc lists each
case. The forms pass and the ownership pass skip a stub and keep its rows in function order
(`ir::Linked`). A stub's copy sites get the new row ids. `reuse::still_holds` checks each summary
a stub read from a lowered file.

Only the reload's lower step in `nvs-cli` is left, so `a_body_edit_lowers_only_its_own_file`
stays ignored. Passing: `a_file_under_the_same_key_is_linked_from_its_stubs_as_a_fresh_lowering_links_it`
(new), and every test the last handoff named. Run 46735696529's nightly failures are fixed at
HEAD. `bun nv links` is green, and `50d6fc8a09` fixed the `docs` job. The aarch64 failure was
`a_spawned_childs_reads_suspend_the_coroutine_and_free_the_core`, an order race. `7df06f482b`
and `6f007f09c5` rewrote that test, and it was not run here.

### Next

The last session of `d28`'s two, in this order. No test is expected to go red. A full `cargo test`
of `nvs-ir` has not run over `379598475e`. It changed `forms::run` and `ownership::run` for every
program, so the next gate may name an `nvs-ir` test.

- [ ] `crates/nvs-lsp/src/graph.rs:164` (`Digests`): a `pub fn rows(&self) -> Option<[u8; 32]>` on
  the graph gives `digests.whole` without taking it. `crates/nvs-cli/src/main.rs:1509` reads it
  from the session after `check_all`, and `Looked` carries it to `script.rs`.
- [ ] `crates/nvs-cli/src/script.rs:2380` (the `lower` closure): each file's key is BLAKE3 over
  the rows hash, the file's `SourceId` index, its text digest (`cache::unit_digests`) and whether
  it is the entry. Under `incremental`, outside debug, coverage and tests, and with a rows hash,
  call `lower_program_reusing` with `Kept`'s `Reusable`. `Compiled::lowered` is its count, and
  `files.len()` otherwise.
- [ ] `crates/nvs-cli/src/cache/per_file.rs:166` (`Kept`): it holds a `nvs_ir::lower::Reusable`,
  built after the compile by `program.reusable(&keys, |name| records.ir_of(name))`.
  `nvs_codegen::pieces::Records` may need a lookup of a function's `ir` by name. A compile with
  stubs that fails, `CodegenError::NotLowered` among the causes, lowers the whole program and
  compiles once more.
- [ ] `crates/nvs-cli/tests/incremental_reload.rs:515`: `a_body_edit_lowers_only_its_own_file`
  loses `#[ignore]` and passes, run once by name with the oracle and both `emitted` tests.

### Backlog

- **A lowered function that lends** (`ownership::lend_to_callees`) gives `None` while any stub is
  in the program. Every reload then lowers the whole program. If a delegation forward or an
  exception constructor lends, that happens on every reload of a program that has one. Its fix:
  such a site reuses the lent body stub of the same callee and parameter.
- **The forms pass** reads a stub's effect parts from after the forms rewrites, where a fresh
  link reads them from before. A filter rewritten to its fast form calls the same callback, so the
  two agree. The oracle is what checks this.
- **Lowering reads other than rows**: a file's key covers its text and every row of the program.
  A lowering read of a fact the checker takes from another file's body, such as
  `read_may_find_unset`, is not in it. The oracle catches such a read on the kinds of edit it covers.
- **`rereads::find` and `hand_cuts::find`** walk every file's syntax tree on each link. They are
  not lowering, but they are O(program) per reload.
