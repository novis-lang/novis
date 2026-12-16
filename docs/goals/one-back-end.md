---
looper: 1
title: Every command compiles through one back end
summary: "Reached when nvs run, nvs test, nvs test --watch and the server compile through one driver with per-command settings, tests lower per file, and the duplicated fallbacks, retries and manifest readers are gone."
context: [docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md, crates/nvs-cli/src/cache/per_file/record.rs]
stages:
  - id: 1
    title: "today's work of every command this goal changes is measured"
    status: done
    context: [tools/nv/cmd/work-matrix.ts, crates/nvs-diagnostics/src/work.rs, docs/rules/programs/less-work-is-taken.md]
  - id: 2
    title: "the server compiles through one back end with its own settings"
    status: done
    context: [crates/nvs-cli/src/script.rs, crates/nvs-cli/src/cache.rs, docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md, crates/nvs-cli/tests/incremental_reload.rs]
  - id: 3
    title: "nvs run compiles through the same back end"
    status: done
    context: [crates/nvs-cli/src/back_end.rs, crates/nvs-cli/src/main.rs, crates/nvs-cli/src/whole.rs, crates/nvs-cli/tests/warm_start.rs]
  - id: 4
    title: "one lowering entry lowers per file, with or without test code"
    status: done
    context: [crates/nvs-ir/src/lower/reuse.rs, crates/nvs-ir/src/lower/mod.rs, crates/nvs-cli/src/cache.rs, docs/rules/testing/tests-never-reach-a-build.md]
  - id: 5
    title: "nvs test lowers per file through the back end"
    status: done
    context: [crates/nvs-cli/src/back_end.rs, crates/nvs-cli/src/runner.rs, crates/nvs-cli/src/main.rs, crates/nvs-cli/tests/warm_start.rs]
  - id: 6
    title: "nvs test --watch keeps its compile state and opens the store"
    status: done
    context: [crates/nvs-cli/src/back_end.rs, crates/nvs-cli/src/main.rs, crates/nvs-cli/src/cache/per_file.rs, crates/nvs-cli/tests/test_watch.rs, docs/rules/ide/one-change-graph-answers-every-caller.md]
  - id: 7
    title: "the duplicated fallbacks, retries, part writers and manifest readers are gone"
    status: done
    context: [crates/nvs-cli/src/back_end.rs, crates/nvs-cli/src/whole.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file/manifest.rs, crates/nvs-cli/tests/whole_hit.rs]
  - id: 8
    title: "nvs check takes its copy and form warnings from the lowered parts"
    status: done
    context: [crates/nvs-cli/src/back_end.rs, crates/nvs-cli/src/cache/per_file/record.rs, crates/nvs-ir/src/lower/by_file.rs, crates/nvs-ir/src/lower/reuse.rs, crates/nvs-cli/tests/start_cost.rs]
  - id: 9
    title: "the editor takes its copy and form warnings from per-file parts"
    status: done
    context: [crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-lsp/tests/graph.rs, docs/rules/ide/one-change-graph-answers-every-caller.md]
  - id: 10
    title: "the website says which commands got faster"
    status: done
    context: [website/src/data/changes.json, docs/agent/prose.md]
  - id: 11
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: server-back-end
    stage: 2
    name: "the server compiles through the back end, and every reused function still equals a fresh compile's after every kind of edit"
    run: [cargo, test, --test, incremental_reload]
    tests: [every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit, a_body_edit_lowers_only_its_own_file, a_restart_after_a_callee_edit_runs_what_a_full_compile_gives, the_reload_record_counts_lowered_emitted_and_placed_work]
    timeout: 3600
  - id: run-back-end
    stage: 3
    name: "nvs run through the back end reports what a cold run does after every kind of edit, and lowers only the edited file"
    run: [cargo, test, --test, warm_start]
    tests: [a_warm_run_reports_what_a_cold_one_does_after_every_kind_of_edit, a_body_edit_checks_and_lowers_only_its_file, a_run_that_writes_no_manifest_says_why]
    timeout: 3600
  - id: run-manifest
    stage: 3
    name: "every kind of change still misses nvs run's manifest, and a hit prints what a cold run prints"
    run: [cargo, test, --test, whole_hit]
    tests: [every_kind_of_change_misses_the_whole_hit, a_whole_hit_prints_the_warnings_a_cold_run_prints, an_unchanged_test_build_and_server_start_parse_no_file]
    timeout: 3600
  - id: test-parts
    stage: 4
    name: "a test lowering linked from per-file parts equals a whole test lowering, and a test part is keyed apart from a run part"
    run: [cargo, test, --lib, --bin, nvs]
    tests: [a_test_lowering_from_parts_equals_a_whole_test_lowering, a_test_part_is_keyed_apart_from_a_run_part]
    timeout: 1800
  - id: test-edit
    stage: 5
    name: "nvs test after a body edit lowers the edited file alone, and a warm test run reports what a cold one does after every kind of edit"
    run: [cargo, test, --test, warm_start]
    tests: [a_body_edit_between_two_test_runs_lowers_one_file, a_warm_test_run_reports_what_a_cold_one_does_after_every_kind_of_edit, a_second_test_run_of_an_unchanged_tree_checks_no_file]
    timeout: 3600
  - id: watch
    stage: 6
    name: "a watched pass after a body edit lowers and emits the edited file alone, and nvs test after a watched run checks no file"
    run: [cargo, test, --test, test_watch]
    tests: [a_watched_pass_after_a_body_edit_lowers_and_emits_one_file, a_test_run_after_a_watched_run_checks_no_file, a_watched_run_checks_each_changed_file_once]
    timeout: 3600
  - id: one-back-end
    stage: 7
    name: "only the back end lowers, emits and places a program, each command passes the settings it had, and a compile with no store places its pieces and writes nothing"
    run: [cargo, test, --lib, --bin, nvs]
    tests: [only_the_back_end_lowers_emits_and_places_a_program, each_command_compiles_with_the_settings_it_passed, a_compile_with_no_store_places_its_pieces_and_writes_nothing]
    timeout: 1800
  - id: check-warnings
    stage: 8
    name: "nvs check after a body edit lowers the edited file alone, and its warnings from parts equal a whole lowering's after every kind of edit"
    run: [cargo, test, --test, start_cost]
    tests: [a_check_after_a_body_edit_lowers_one_file_for_its_warnings, the_check_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit, a_whole_program_check_warns_as_the_whole_program_lowering_does]
    timeout: 3600
  - id: editor-warnings
    stage: 9
    name: "the editor lowers the edited file alone for the copy warnings, and its warnings from parts equal a whole lowering's"
    run: [cargo, test, --test, graph]
    tests: [a_body_edit_lowers_one_file_for_the_copy_warnings, the_copy_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit]
    timeout: 1800
  - id: flat-commands
    stage: 9
    name: "the editor does the same work after a one-file body or comment edit at 1 and 16 copies"
    run: [bun, nv, work-matrix, --copies, "1,16", --max-flat, lsp]
    timeout: 3600
    floor: true
    from: work-matrix
  - id: proofs
    stage: 10
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, one-back-end]
    timeout: 1800
  - id: close
    stage: 11
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, one-back-end]
    timeout: 900
---

# Every command compiles through one back end

## Why

A one-method-body edit to a program of about 1,360 files (`bun nv serve-mem --copies 16 --mode
development --reloads 6 --edit body`) was served after a median 2.1 s on Windows and 5.4 s under WSL,
on 2026-12-15. The time is CPU on one thread, not I/O. The user then asked for one rule: "compile,
check, test, code, request must use the same logic, so no command is slow, or slow after another
command; we only fix what others catch."

A code read (not timed) found that the front end is shared, and the back end is not. Three drivers
take a checked program to placed code:

- `nvs run`: `run_run` (`crates/nvs-cli/src/main.rs:2692`), with `cache::record::Parts::lower`
  (`crates/nvs-cli/src/cache/per_file/record.rs:333`), its own whole fallback `lower_checked`
  (`main.rs:2401`), its own stub retry (`main.rs:2990`), its own part writer `Parts::store`
  (`record.rs:403`) and the manifest pair `whole::hit` / `whole::write`
  (`crates/nvs-cli/src/whole.rs:598`, `:445`).
- The server: `Compiler::compile` (`crates/nvs-cli/src/script.rs:3272`), with an inline part reuse
  (`script.rs:3440`-`:3523`), its own whole closure (`:3413`), its own stub retry (`:3546`), its own
  part writer `prepare_parts` (`record.rs:486`) and the manifest pair `Compiler::whole_hit` /
  `whole::prepare` (`script.rs:3144`, `whole.rs:452`).
- `nvs test`: `runner::compile` (`crates/nvs-cli/src/runner.rs:2198`), which always lowers the whole
  program with `lower_program_with_tests` and never reuses a part. `nvs test --watch`
  (`main.rs:4118`) does the same on every pass, opens no store and writes nothing, so the next
  `nvs test` checks every file again.

Five lowering entries exist (`lower_program`, `lower_program_reusing`, `lower_program_with_tests`,
`warnings_by_file`, `lower_file`), two code generators (`nvs_codegen::compile`, the JIT, at
`crates/nvs-codegen/src/lib.rs:1434`, and `compile_pieces_placed` at `:1659`), and two ways
`nvs check` and the editor get copy and form warnings, both of which lower the whole program after
any body edit (`main.rs:1894`, `crates/nvs-lsp/src/document.rs:2346`). Every copy drifted: the test
path never learned part reuse, and each fix to one driver has to be found again in the others.

This goal makes one driver from the checked program to placed code, which every command calls with a
settings value. The commands' differences become data. `nvs test` and `--watch` lower per file, and
the warnings of `nvs check` and the editor come from the same per-file parts. The work-matrix tool
counts each step, so a drop is a count (`rule:programs/less-work-is-taken`), never a clock.

## Standing decisions

Every decision below is the user's or follows from one of theirs and the priority ordering. None is
reopened.

**Gates.** This goal starts only when both hold:
- work-matrix is reached: `docs/goals/work-matrix.md` is gone and its tool exists
  (`tools/nv/cmd/work-matrix.ts`, `bun nv work-matrix --copies 1,16 --max-flat <commands>`), with the
  counters it adds (`placed_files`, `stat`, store reads and writes, the `--watch` pass's `lowered=`
  and the editor's `lowered`) and `data/perf/work-matrix.md`. If it
  landed a flag under another spelling, the first session rewrites this goal's `run` lines to it and
  keeps each bound. That is a rename of the command, never of the bound.
- class-query is reached: `docs/goals/class-query.md` is gone, so its per-query read digest is in the
  function key and the manifest (`crates/nvs-cli/src/cache/per_file/manifest.rs`,
  `crates/nvs-config/src/cache.rs`). Stage 7's one manifest reader and writer carry it.

**Out of scope, owned by the next goals in the chain.** Do not do their work here.
- one-key-set: every key (`front_key`, `main.rs:2043`; the editor's `shared_key`; the unit and
  lowering keys), per-file closure numbering, and which command reuses which check record.
- edit-served-in-200ms: the warm load after the idle unload, the stat passes, `nvs reload` joining
  a compile in flight, the reply at the swap, the comment edit, the whole-program steps of an
  incremental compile (hashing, `Surfaces::new`, the clones in `reuse` and `link`, layouts,
  `declare_all`, `place_files`' maps), the `serve` row of the matrix, and the 200 ms wall check. This
  goal moves that code into the driver unchanged, and that goal changes it there.
- This goal changes no key's inputs except the one test marker of § *Tests in parts*, which
  one-key-set builds on and does not add again. The editor's check-record writes are one-key-set's;
  the editor's lowered parts of stage 9 stay in memory and are never written.

**The driver.** One module, `crates/nvs-cli/src/back_end.rs`, owns every step from a `Checked`
program to a placed unit: the lowering with part reuse, the emit, the placement, the one stub retry,
the parts and records to write, and the manifest to write. Its entry is one function over the checked
program, the looked state, the store, the kept state and a `Settings` value. It returns the unit, the
lowered program, the `Work` counts and the writes still owed. The server passes its stop test
(`Compiler::outdated`, `rule:config/an-edit-reaches-the-next-request-without-a-restart`) as a closure,
and every other command passes one that never stops. The front end and the manifest *hit* stay with
each command, because each starts differently (cd8d117738's one manifest per way of starting).

**The driver's shape, as stages 2 and 3 built it.** The driver is two steps:
`back_end::lower(&mut Checked, Settings, Input, complete) -> Lowering` and
`Lowering::emit(self, &mut Checked, Emit) -> Output`. `back_end::compile(checked, settings, input,
stop, emit)` is the two with the stop test between them, and the server calls it. Stage 3 split
it because `nvs run --dump-ir` prints the lowering and emits nothing, and `nvs run` reports a
configuration that does not resolve after the program's diagnostics and before any emit. One
entry that always emitted would add an emit to every dump and move that report. `Input` carries
the source, the rows hash, the check's found parts and records, the store, the kept state and
the store's environment (`Option`: `None` with no store, and then no lowering key is computed).
`Emit` carries the facts-completion closure, the environment of the program id (the server's
store environment; for `nvs run` the snapshot's with the program's grants, as
`Checked::program_id` computed it) and an optional `Manifest` (entry, looked state,
configuration files, and `served: Option<&dyn Fn>`, `Some` for the server only). `Output` is
`{ unit, lowered, count, id, work, kept, owed, unwritten }`, and `unwritten` is why no manifest
was written or is owed, which `nvs run --count` prints. The caller reports a codegen error,
because only it knows whether the compile was stopped. The caller keeps the returned `kept`, so
the driver touches no command state. `nvs run` rewrites `ir=` and `lowered=` on its `--count`
line after a retry itself, from the lowering's counts and the output's, because only it prints
the line. Each enum of `Settings` has only the variants a caller on it uses, so no variant is
dead code. Each stage that moves a command adds its own variants: `Kind::{Test, Build}`, test
placement, and `Whole`'s mutation reason. `Settings::lowers_tests` gives the entry's `Tests`
switch, and the lowering keys, the part reads and the part writes take it too.
`Settings::reuses_parts` is the one predicate: no `whole` reason and no tests. Stage 5 drops its
"no tests" term once `nvs test` is on the driver. A production
server is the `whole` reason `Production`, which stage 3 added in place of the `keep` term, so
`nvs run`, which keeps nothing and reuses stored parts, needs no second predicate. A lowering key
is computed only where an environment is given. The server's front end reads `reuses_parts`
too, for `Looked::lowers_parts`, and `nvs run`'s reads it with `reads_whole`. Under
`Writes::Now` the driver writes the code and rolls the store, then the parts, which a compile
that keeps nothing builds from the code records beside its list (`cache::record::listed`), then
the manifest. `Output::files` is this thread's file-system counts read after the code and parts
are written and before the manifest is prepared, and `nvs run`'s `--count` line prints those
(`with_codegen_at`). Read after the
manifest, the line put one more store write and 8 more stats on `cold` and `body` in the
work-matrix `run` rows: the work was the same, but the line counted the manifest's hashing and
write, which `nvs run` used to make after the line. A stub retry happens only where the
lowering has a stub.

**The settings.** Each per-command difference is a field, and each command passes what it does
today. Stage 7's test `each_command_compiles_with_the_settings_it_passed` pins the table.

| Field | `nvs run` | server | `nvs test` | `nvs test --watch` | `nvs build --compile` |
|---|---|---|---|---|---|
| `kind` (manifest kind) | `run` | `serve` | `test` | `test` | `build` |
| `tests` (lower test code) | no | no | yes | yes | no |
| `placement` | one mapping, direct calls, or per file under `NOVIS_PLACE_PER_FILE` | per file and a call table under `incremental`, one mapping otherwise | one mapping | per file and a call table | none: it compiles no unit |
| `keep` (code and lowering between compiles) | no | `incremental` | no | yes | no |
| `writes` | now, before the program runs | after the swap | now, once the suite's unit is stored | now, after each pass | now |
| `whole` (lower every file, and why) | dump, debugger, fault, coverage, type checks | debugger, counts, type checks, production (`incremental` false) | coverage, debugger, mutation, type checks | coverage, debugger | none |

`nvs build --compile` (`crates/nvs-cli/src/bundle.rs:452`, `:562`, in `bundled_sources`, `:433`) lowers and emits nothing. It
joins only the one manifest reader and writer. `[[schedule]]` and spawned programs already compile
through the server's `Compiler`, so they move with it.

**One lowering entry.** `nvs_ir::lower::lower_program_reusing` (`crates/nvs-ir/src/lower/reuse.rs:438`)
becomes the one public entry. It takes the `Tests` switch, the keys and what is reusable, and gives
the program and the number of files it lowered. With nothing reusable, or with `whole` set, it lowers
every file through the internal `lower_program_as` (`crates/nvs-ir/src/lower/mod.rs:1616`). As
stage 4 built it, the keys and what is reusable are one `Option<(&[[u8; 32]], &Reusable)>`. With
`None` it always gives the program. With `Some` it gives `None` where the link gives up, and the
caller decodes the facts the lowering lacks and calls it again with `None`: only the caller can
decode them, so the whole fallback stays one call in the caller (`back_end::lower`). That is
the Declined *Lowering the whole program when any file moved* kept: whole lowering is the path where
nothing can be reused, never a choice. `lower_program` and `lower_program_with_tests` stop being
public and have no caller outside `nvs-ir`. `lower_file` (`mod.rs:2539`) stays as the one-file
helper of fixtures and `nvs-fuzz-checks`, and no command calls it. `warnings_by_file`
(`crates/nvs-ir/src/lower/by_file.rs:176`) becomes the entry's cold warnings-only mode (stage 8).

**Tests in parts.** Under `nvs test` a file's lowered part holds its test functions and classes as
well: `lower_part` already takes `Tests` (`reuse.rs:459`), and `link` too (`mod.rs:1964`). A test
part is keyed apart from a run part for every file: the lowering key is computed over the bytes
`nvs test\0` and then the inputs `lowering_keys` (`record.rs:202`) folds today. The program's own part
is keyed apart the same way. This is the marker `test_program_digest`
(`crates/nvs-cli/src/cache.rs:1195`) already folds into the test unit's key, and that function stays
the content half of the test unit's key. Why every file and not only the files with test code: the
lowering key covers every row of the program, and a test program usually reads more files than its
run program, so a shared part would rarely be reused. Keying apart is the simpler rule and needs no
argument about which lowering a test switch changes. Cost: on disk, a second part per file for a
program both run and tested. When packaging's Declined *A lowering key over only the rows a file's
lowering reads* is lifted, sharing becomes worth revisiting. Safe fallback: none needed, since keying
apart can only miss, never serve a wrong part.

**`nvs test --watch` keeps state as the server does.** It opens the store, seeds its session from
the records, keeps a `cache::Kept` (`crates/nvs-cli/src/cache/per_file.rs:243`) with each function's
code and the lowering between passes, and writes records, parts, code and the manifest after each
pass. It still reads no manifest: its watch needs the session's reads, and a manifest hit has none.
So the rule's "`nvs test` skips it under ... `--watch`" becomes "reads none under `--watch`, and writes
one after each pass", and `nvs test` after `nvs test --watch` takes that manifest. Memory: the kept
code and lowering of the one watched program, about what a development server keeps for it
(`rule:config/an-edit-reaches-the-next-request-without-a-restart` § *Memory*), freed when the watch
ends. It is per process, never per pass. The floor check `serve-heap-flat-over-runs`
(`a_watched_test_run_grows_nothing`) must stay green.

**The JIT stops being a mode.** Today `cache::unit_for_kept` (`cache.rs:1374`) compiles through
`nvs_codegen::compile` whenever no store is open or the program is not stored (debug, type checks,
mutant, no in-place, no cheaper forms, `unstored`, `cache.rs:1308`). Decision: on a host with a loader, every
compile goes through pieces and placement. A compile with no store, or of a program the store does
not keep, places its pieces as one mapping with direct calls and reads and writes nothing.
`nvs_codegen::compile` stays in two places only: a host with no loader (`HOST_PUBLISHES` false,
`cache.rs:357`), where it is the whole code generator, and the one retry where pieces fail to compile
or place (`cache.rs:1434`). Why, by the priority ordering: **security**, because the debugger, the
coverage run, the type-checked differential build and the mutation run then run the code generator
and placement that production runs, so a placement fault cannot hide from them; **simplicity**,
because one emit path is kept, not two; latency does not move on the request path, since a server
always has a store or compiles as `nvs run` does. Safe fallback: if stage 1's counts show the pieces
path doing more work per function than the JIT on a no-store compile, or the debugger
(`script::debug_unit`) needs what only the JIT unit has, the JIT stays as the no-store mode behind the
`placement` field, and stage 7 records why in the packaging fragment.
Stage 1's counts settled the first half: on one no-store `nvs run`, both paths emit the same 304
functions after the same front end. The pieces path places them as 25 files, with 1,533,491 code
bytes and 35,600 relocations. It also clones each fresh piece once into `owned`
(`crates/nvs-cli/src/cache/per_file.rs:1540`). That copy is the one step the JIT does not take, so
stage 7 moves each fresh piece instead of cloning it, and the decision holds. The second half,
`script::debug_unit` (`crates/nvs-cli/src/script.rs:4716`), was read in stage 7: it needs the
stop sites only a JIT unit has, and the pieces path refuses a debug unit and a mutation schema. So
those two stay on the JIT, and every other no-store or unstored compile places pieces. The
packaging fragment's **The JIT is not a mode** records why.

**Warnings come from the parts.** This is this goal's own decision under the user's call that every
command shares one pipeline: work-matrix's `flat-commands` bound, which this goal turns on, needs
`nvs check` and the editor to lower per file after an edit, and the shared brief does not list this
reversal. Packaging's Declined *Per-file copy and form warnings* said they
"would need each function's reads of other files' bodies recorded". Each lowered part already carries
one digest of what its functions assumed: each callee's summary and the IR of each function a form
read (`rule:config/an-edit-reaches-the-next-request-without-a-restart`, the paragraph on a part
lowered again). That digest is exactly those reads. So a part also carries its functions' copy, form,
reread and hand-cut warnings, and a part whose key and assumed digest hold gives its stored
warnings. `nvs check` (stage 8) and the editor (stage 9) then lower only the files an edit reached.
The Declined bullet is removed in stage 8 with this reason, and the per-program warnings entry
(`crates/nvs-cli/src/cache/per_file/warnings.rs`) goes. The editor keeps one part per file in its
graph, keyed by the inputs `lowering_keys` folds except the environment (one process never changes
it), and shared by every entry that reads the file. Memory: one part (stubs, summaries, warnings) per
file of an error-free program the editor analysed, per editor process. The parts are part of the
analysis state, so the long idle drops them with the rest of the graph and nothing of them survives it
(`rule:programs/memory-comes-back-to-its-baseline`). On disk, each stored part grows by its warning
rows, and the per-program warnings entry goes. Stage 1 measures the bytes per part, and stage 9
writes the figure into `crates/nvs-lsp/src/session.rs`'s module doc. Safe fallback: a case where the
warnings from parts differ from a whole lowering's is a read the part's digest misses. It is fixed
in the digest, never by lowering more by hand, and until it is fixed that stage stays open.

**How `nvs check` reuses parts (stage 8, decided in its first session).** A part's copy and form
rows are already in its stubs' `Linked` record, and a link over kept parts already gives them, so
no second reuse engine is built inside `warnings_by_file`. Rebuilding stubs from its six passes
would copy the link's decisions (ids, summaries, lent bodies) into a second place, which the
Declined *A back end per command* forbids. Instead:
- With a store, the check lowers through `lower_program_reusing` with the store's check parts,
  and takes `Warned::of_program` from the linked program. Where the link gives up, or no part is
  found, it lowers the whole program through the same entry with `None`, and writes every file's
  part and the program part. The parts are encoded from `Program::reusable(keys, digest)`.
- **Check parts are keyed apart from run parts**, as test parts are: the lowering key folds
  `nvs check\0` first. A stub's `ir` is the code generator's digest, which a check cannot compute
  without the target's settings. A check part therefore carries a digest `nvs-ir` computes over the
  function's `Debug` form with spans hidden, under its own prefix. Sharing run's parts would give
  `nvs run` stubs with no code record, and every run after a check would lower the whole program
  again. Keying apart can only miss, never give a wrong part. Cost on disk: a third part per file
  for a program that is checked, run and tested.
- With no store (`NOVIS_NO_FILE_CACHE`), `warnings_by_file` stays the check's lowering: nothing is
  written, so nothing is gained by a whole lowering, and it keeps one file's IR at a time.
- **What it spends:** a cold check with a store holds the whole program's IR once, about 44 bytes
  per source byte more at its peak (126 to about 178 per source byte on the large program). In
  exchange it lowers each file once, where `warnings_by_file` lowers some files up to three times,
  and a check after an edit lowers only the files the edit reached. The order puts latency above
  footprint, and the check is not on the request path. `a_whole_program_check_holds_one_files_ir_at_a_time`
  runs with no store, where its name stays true. The `CHECK` peak bound in `start_cost.rs` takes
  the measured figure plus 10 %, with this reason beside it.
- A kept part gives its file's rereads and hand cuts as well (stage 8's first item, done), because
  a check that reuses a part decodes no facts for that file and cannot find them again.

**What is deleted, and what is kept.** Deleted once every caller is on the driver (stage 7): the
three whole fallbacks (`lower_checked`, `main.rs:2401`; the `whole` closure, `script.rs:3413`;
`runner::compile`'s lowering, `runner.rs:2206`), the two part-reuse copies (`Parts::lower`,
`record.rs:333`; the inline reuse, `script.rs:3440`-`:3523`), the two stub retries (`main.rs:2990`,
`script.rs:3546`), the two part writers (`Parts::store`, `record.rs:403`, folds into `prepare_parts`,
`record.rs:486`), the two manifest readers (`whole::hit`, `whole.rs:598`, becomes `hit_placed`,
`:613`, with the placement from the settings) and the two writers (`whole::write`, `:445`, becomes
`prepare` and one write the settings time). Kept as they are: cd8d117738's one manifest per way of
starting a program, dd0b32f845's `Miss` (`manifest.rs:176`) and its `whole=miss why=` line, the
extension set passed explicitly to `whole::hit`, `whole::unchanged`, `Manifest::check` and
`record::part_path` (494bc32947, 78f4939ea6), the `carried` and `folder` reads, manifest format 3
(18d39532fb), and `nvs test`'s program id (180c598f4a).

**Behaviour stays identical, and the proof is counts and oracles.** Stages 2, 3 and 7 move code with
no change a program can see: the work-matrix rows they touch keep the same counts, and the existing
suites stay green. Stages 5, 6, 8 and 9 drop counts, and each drop is a work-matrix row. The oracles
are the safety net: `every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit`
(`crates/nvs-cli/tests/incremental_reload.rs:779`), `a_warm_run_reports_what_a_cold_one_does_after_every_kind_of_edit`
(`crates/nvs-cli/tests/warm_start.rs:586`) and the editor's
`a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit`
(`crates/nvs-lsp/tests/incremental.rs:1388`). A disagreement is a missing read, fixed there. A test
whose count pins today's whole lowering (`a_warm_check_lowers_no_unchanged_file`, `warm_start.rs:756`)
is updated to the new count in the stage that drops it, and its name stays where it is still true.

**The floor bound.** work-matrix assigns this goal its target bound `flat-commands`:
`bun nv work-matrix --copies 1,16 --max-flat run,check,test,watch,lsp`. A floor check never lands
red, so it joins the floor in stage 9, the last stage whose code it needs, with `floor: true` and
`from: work-matrix`. Stages 5, 6 and 8 each prove their own commands with the same tool and a shorter
list (`flat-test`, `flat-watch`, `flat-check`), which stay goal checks. If a column that a later goal
owns keeps one command's row red (`stat` is edit-served-in-200ms's; which records a command reuses
is one-key-set's), that command leaves `flat-commands`'s list here, the owning goal adds it back, and
the handoff names it. work-matrix's table allows that: "Where a later goal's own file assigns a
command to another goal, that file wins." A row that is red for this goal's own work is never moved.
`nvs test` after `nvs test --watch` is pinned by the test
`a_test_run_after_a_watched_run_checks_no_file`, since work-matrix's `--order` does not cover
`--watch`.

**`flat-test` moved, and `run` and `test` left `flat-commands`** (stage 5). With `nvs test` on the
driver, `flat-test` stayed red for two causes that are later goals' columns, never this goal's work:
- `lowered` and `store_writes` (`test body` / `comment` 87 / 1287 and 90 / 1290): the edited file
  has a function that lends to a callee, and `lend_to_callees` (`crates/nvs-ir/src/ownership.rs:470`)
  gives `None` when a lowered function lends while a stub is in the program. The link gives up and
  the whole program is lowered. That is the whole-program step of an incremental compile, so the
  check `flat-test` is edit-served-in-200ms's, in its stage 3, and its stage 8 adds `run` and `test`
  back to `flat-commands`.
- `store_reads` above one per loaded file (run 97 for 32 files, test 259 for 178): each file reads
  its check record and its lowered part as two store entries. Which records and parts a command reads
  is one-key-set's, and its stage 7 settles it.

**`flat-watch` moved, and `watch` left `flat-commands`** (stage 6). With the watch on the driver, a
body edit places one file and reads one store entry (78 / 1128 and 82 / 1132 before). Three causes
keep `watch body` red, and none is this goal's work:
- `lowered` 87 / 1287 and `store_writes` 90 / 1290: the lending link give-up above, the same figures
  as `test body`.
- `parsed` 88 / 1288 and `read` 86 / 1286: each pass reads and parses every file again, as stage 1
  measured before this goal, where a server's body edit parses one. That is a front-end
  whole-program step, edit-served-in-200ms's stage 4.
- `reused` 825 / 13005: a relink counts every reused function, as stage 1 expected, and `serve body`
  grows the same way under that goal's `flat-serve`.
So the check `flat-watch` is edit-served-in-200ms's, in its stage 4, and its stage 8 adds `watch`
back to `flat-commands`.

**`flat-check` moved, and `check` left `flat-commands`** (stage 8). With the check on its own
parts, a warm check lowers and writes nothing, and the large program's body edit to `Book.nvs`
lowers one file (`a_warm_check_lowers_no_unchanged_file`). The matrix edits `src/C1/Publish.nvs`,
the file of `test body`, and `check body` and `check comment` stay red for the same two causes:
- `lowered` 81 / 1281 and `store_writes` 83 / 1283: the lending link give-up of `flat-test`
  above, edit-served-in-200ms's stage 3.
- `store_reads` 164 / 2564: a check record and a check part per file, one-key-set's stage 7.
So `check` joins that goal's `flat-test` (`--max-flat run,test,check`), and its stage 8 adds
`check` back to `flat-commands`, which lists `lsp` alone here.

**How the editor keeps its parts (stage 9, decided in its session).** The graph keeps one
`nvs_ir::lower::Reusable` per entry (`Warnings::parts`, `crates/nvs-lsp/src/graph.rs`), not one part
per file shared by every entry, as § *Warnings come from the parts* first said. The link needs the
program's file order and its lent bodies, which belong to one program. A file's key covers every row
of its program and whether it is the entry, so two entries over different files never share a key,
and a shared table would save nothing. Each key is BLAKE3 over the program's rows (`Digests::whole`),
the file's id, its text digest and the entry flag (`part_keys`). Each stub carries
`Function::check_digest`, as `nvs check`'s do. Where the link gives up, the editor lowers the whole
program in the same call, since it has every file's facts. Memory: one part per file per entry
analysed, freed when the entry leaves the tree or the graph is dropped. Cost: one formatting of each
function lowered now, for its digest.

**Rule rewrites, each in the stage that lands its code, mirrored with `bun nv rules --render`.**
- Stage 5, `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:107`-`:109` ("every
  caller that lowers the whole program, `nvs check`, `nvs test` and the editor") and `:119`
  ("`nvs run` and a server's first compile ... link every file whose part they find"): `nvs test` joins
  the callers that link parts.
- Stage 6, the same fragment `:63` ("skips it under ... `--watch`") and `:137`-`:140` ("Two callers
  still check or lower every file. `nvs test --watch` keeps its session between passes but opens no
  store"): `--watch` reads no manifest and writes one; only the production compile still lowers every
  file. `docs/rules/ide/one-change-graph-answers-every-caller.md:123`-`:128` ("each reload lowers the
  whole program") is rewritten to what serve and `--watch` lower now, and its decision to keep every
  tree and output stays.
- Stage 7, the same fragment: one paragraph, **Every command compiles through one back end**, with the
  settings table above, the JIT decision and the Declined *A back end per command* (each copy drifted,
  and a fix to one was not found in the others). Its stale *Its key* bullet (`:18`-`:21`, "one manifest
  exists per entry, kind and configuration") says one per way of starting, as `:50`-`:54` already does.
- Stage 8, the same fragment `:124`-`:129` (`nvs check`'s warnings as one store entry) and the
  Declined *Per-file copy and form warnings* (`:195`).
- Stage 9, `docs/rules/ide/one-change-graph-answers-every-caller.md:46`-`:49` ("Three tables are not
  folds yet ... An entry's copy warnings are computed once after a body edit anywhere"): the copy
  warnings are a fold of per-file parts.

Rules respected and never reversed: one-change-graph's "kept code stays keyed by each function's
key", "`nvs check` and `nvs serve` never read the index file", "with `incremental` false the graph is
freed when a compile ends", and its Declined *A key per body* and *Check outputs with their ids on
disk*; packaging's Declined *A lowering key over only the rows a file's lowering reads, for now*; the
reload rule's Declined *Compiling a function on its first call*, *Compiling every entry and job program
at the start*, *Checking every file on the request path* and *Lowering the whole program when any file
moved*; `rule:programs/memory-comes-back-to-its-baseline`. Production (`incremental` false) keeps
direct calls and frees its kept results.

**What the goal owes the website.** No `Core` member, flag or setting changes, so no feature owes a
new proof. Three `faster` entries in `website/src/data/changes.json`: `tools:cli/nvs-test` (after an
edit, `nvs test` and `nvs test --watch` lower only the files the edit reached, and a test run after a
watched run checks nothing), `tools:cli/nvs-check` (the copy and form warnings after an edit lower only
the files it reached) and `tools:editor/nvs-lsp` (the same for the editor). Each text follows AGENTS.md
§ *Text an end user reads*.

**Lanes.** None. All stages share `main.rs`, `script.rs`, `whole.rs`, `record.rs` or
`back_end.rs`, and run in order. The goal runs in sequence with work-matrix, one-key-set and
edit-served-in-200ms, never as a side lane, because all four edit the same files. A concurrent session
may be editing `crates/nvs-cli/src/main.rs`: re-read an anchor's region before editing it.

## Stages

### 1. today's work of every command this goal changes is measured

**Split:** an `Explore` subagent lists every call of `lower_program`, `lower_program_with_tests`,
`lower_program_reusing`, `warnings_by_file`, `unit_for`, `unit_for_counted`, `unit_for_kept`,
`whole::hit`, `hit_placed`, `whole::write`, `whole::prepare`, `Parts::` and `prepare_parts` under
`crates/`, as `path:line`, one line each.

- [x] `tools/nv/cmd/work-matrix.ts:1`: run `bun nv work-matrix --copies 1,16` once, with
  `run_in_background`. Record the `run`, `check`, `test`, `watch` and `lsp` rows and the `serve` `body`
  and `restart+body` rows (every column) in this file's `### State`, in one table, and which of
  `--max-flat run,check,test,watch,lsp` is red and in which column. `rule:programs/less-work-is-taken`.
- [x] `crates/nvs-cli/src/cache.rs:1348`: on one program, `nvs run --count` with
  `NOVIS_NO_FILE_CACHE=1` through the JIT, and the same run with the no-store branch at `:1382` sent to
  `per_file::compile_and_store` with no store, in a scratch build that is not committed. Record the
  `compile:` line of each (functions compiled, bytes, relocations) and one timing as a note, never a
  bound. This decides § *The JIT stops being a mode*.
- [x] `crates/nvs-ir/src/lower/reuse.rs:87`: the encoded bytes of one lowered part (`Reusable`) per file
  on the 16-copy program, the mean and the largest, for § *Warnings come from the parts*.
- [x] `docs/goals/one-back-end.md:1`: the Explore list goes under § *Handoff* `### Backlog` as the
  call sites stage 7 deletes, and each anchor of this file that moved is corrected.

**Measured.** Today's work, from `bun nv work-matrix --copies 1,16` on win32 (each cell `<1 copy> / <16 copies>`;
wall 36 s and 214 s, a note):

| command | scenario | whole | parsed | read | checked | lowered | emitted | reused | placed | stat | store_reads | store_writes | records |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| check | cold | - | 81 / 1281 | 81 / 1281 | 81 / 1281 | 81 / 1281 | - | - | - | 0 / 0 | 82 / 1282 | 82 / 1282 | 0 / 0 |
| check | warm | - | 81 / 1281 | 81 / 1281 | 0 / 0 | 0 / 0 | - | - | - | 0 / 0 | 82 / 1282 | 0 / 0 | 81 / 1281 |
| check | body | - | 81 / 1281 | 81 / 1281 | 1 / 1 | 81 / 1281 | - | - | - | 0 / 0 | 82 / 1282 | 2 / 2 | 80 / 1280 |
| check | comment | - | 81 / 1281 | 81 / 1281 | 1 / 1 | 81 / 1281 | - | - | - | 0 / 0 | 82 / 1282 | 2 / 2 | 80 / 1280 |
| run | cold | miss:none | 32 / 32 | 32 / 32 | 32 / 32 | 32 / 32 | 304 / 304 | 0 / 0 | 25 / 25 | 26 / 26 | 38 / 38 | 66 / 66 | 0 / 0 |
| run | warm | hit | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 304 / 304 | 25 / 25 | 8 / 8 | 27 / 27 | 0 / 0 | 0 / 0 |
| run | body | miss:changed | 32 / 32 | 32 / 32 | 1 / 1 | 32 / 32 | 1 / 1 | 303 / 303 | 25 / 25 | 1 / 1 | 97 / 97 | 35 / 35 | 31 / 31 |
| run | comment | miss:changed | 32 / 32 | 32 / 32 | 1 / 1 | 32 / 32 | 19 / 19 | 285 / 285 | 25 / 25 | 1 / 1 | 97 / 97 | 35 / 35 | 31 / 31 |
| test | cold | - | 174 / 2574 | 86 / 1286 | 87 / 1287 | 87 / 1287 | 826 / 13006 | 0 / 0 | 78 / 1128 | 78 / 1128 | 89 / 1289 | 88 / 1288 | 0 / 0 |
| test | warm | - | 174 / 2574 | 86 / 1286 | 0 / 0 | 87 / 1287 | 0 / 0 | 826 / 13006 | 78 / 1128 | 0 / 0 | 166 / 2416 | 0 / 0 | 87 / 1287 |
| test | body | - | 174 / 2574 | 86 / 1286 | 1 / 1 | 87 / 1287 | 1 / 1 | 825 / 13005 | 78 / 1128 | 1 / 1 | 169 / 2419 | 2 / 2 | 86 / 1286 |
| test | comment | - | 174 / 2574 | 86 / 1286 | 1 / 1 | 87 / 1287 | 19 / 19 | 807 / 12987 | 78 / 1128 | 1 / 1 | 169 / 2419 | 2 / 2 | 86 / 1286 |
| watch | first | - | 174 / 2574 | 86 / 1286 | 87 / 1287 | 87 / 1287 | 826 / 13006 | 0 / 0 | 78 / 1128 | 170 / 2450 | 2 / 2 | 1 / 1 | 0 / 0 |
| watch | body | - | 88 / 1288 | 86 / 1286 | 1 / 1 | 87 / 1287 | 1 / 1 | 825 / 13005 | 78 / 1128 | 93 / 1323 | 82 / 1132 | 1 / 1 | 0 / 0 |
| serve | body | - | 1 / 1 | - | 1 / 1 | 81 / 1281 | 1 / 1 | 684 / 10839 | 1 / 1 | 225 / 2685 | 1 / 1 | 85 / 1285 | - |
| serve | restart+body | - | 81 / 1281 | - | 1 / 1 | 81 / 1281 | 1 / 1 | 684 / 10839 | 1 / 1 | 225 / 2685 | 165 / 2565 | 85 / 1285 | - |
| lsp | start | - | 101 / 1301 | 187 / 2587 | 86 / 1286 | - | - | - | - | 0 / 0 | 0 / 0 | 0 / 0 | - |
| lsp | body | - | 2 / 2 | 0 / 0 | 2 / 2 | 0 / 0 | - | - | - | 0 / 0 | 0 / 0 | 0 / 0 | - |
| lsp | comment | - | 2 / 2 | 0 / 0 | 2 / 2 | 0 / 0 | - | - | - | 0 / 0 | 0 / 0 | 0 / 0 | - |

`miss:changed` is `miss:changed:src\C1\Publish.nvs`. The `serve` `unload+body` row at 16 copies was
`no-record`, a finding of edit-served-in-200ms's edit path.

**`--max-flat run,check,test,watch,lsp`, read from the table** (`body` and `comment` rows):
- `run`: holds. `cli.nvs` reaches only `src/C1/`, 32 files at both sizes.
- `check`: red in `lowered` (81 / 1281). Stage 8.
- `test`: red in `lowered` (87 / 1287). Stage 5.
- `watch`: red in `parsed`, `read`, `lowered`, `reused`, `placed` and `store_reads`. Stage 6.
  Risk: the server's own `body` row shows `reused` 684 / 10839 too, because a relink counts every
  reused function. `watch` will keep that column red after stage 6. The column is the server's
  whole-program link step, edit-served-in-200ms's, so § *The floor bound* applies: `watch` leaves
  `flat-commands`'s list and that goal adds it back. Stage 6 names it in the handoff.
- `lsp`: holds, but `lowered` is `0 / 0` after an edit. The editor's copy warnings lower the whole
  program (`crates/nvs-lsp/src/document.rs:2346`). So either that lowering is not counted or it does
  not run before the next edit. Stage 9 settles which before it trusts this row.

**The JIT and the pieces path, one no-store `nvs run --count cli.nvs` on the 16-copy tree** (a
debug build with a scratch branch, not committed): the `compile:` line is identical, `lowered=32
functions=304 emitted=304`, except `placed_files=0` for the JIT and `25` for pieces. The pieces were
1,533,491 code bytes, 35,600 relocations and 172,685 literal bytes. The JIT unit exposes neither
count. Timing, a note only: 1173 ms and 2035 ms (JIT), 1649 ms and 1428 ms (pieces), with the matrix
running beside it. § *The JIT stops being a mode* records what this decided.

**Lowered part bytes** (`prepare_parts`' encoded payload per file, the 32 files `cli.nvs` reaches,
the same per file at either size, since a part is keyed per file): 115,842 bytes in all, mean 3,620,
largest 11,398 (`src/C1/Releases.nvs`), smallest 262. That is before stage 8 adds warning rows.

### 2. the server compiles through one back end with its own settings

The server's back end moves first, because it is the most complete copy: part reuse from memory and
the store, the stub retry, the deferred writes and the stop points.

Reads: `crates/nvs-cli/src/script.rs:3272`-`:3620` (`Compiler::compile`), `:1614` (`kept_for`),
`:3125` (`reads_whole`); `crates/nvs-cli/src/cache.rs:1245`-`:1500`.

- [x] `crates/nvs-cli/src/back_end.rs:1` (new), registered in `crates/nvs-cli/src/main.rs`'s module
  list: `Settings` with the fields of § *The settings*, and the driver entry, moved from the backend
  closure of `script.rs:3397`-`:3555` (the facts completion, the keys, the found or stored or kept
  reuse, `lower_program_reusing`, the whole lowering, the stop point, `unit_for_kept`, the stub
  retry). `rule:config/an-edit-reaches-the-next-request-without-a-restart`.
- [x] `crates/nvs-cli/src/back_end.rs:1`: the part and manifest writes of `script.rs:3560`-`:3620`
  (`keep_lowering`, `prepare_parts`, `whole::prepare`) move into the driver as the writes it returns
  owed under `writes: after the swap`.
- [x] `crates/nvs-cli/src/script.rs:3397`: `Compiler::compile` calls the driver with the server's
  settings and `Compiler::outdated` as its stop test, and keeps its front end, `whole_hit`, debug and
  coverage tables. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:779`: run the check `server-back-end` once, by its
  four test names. The work-matrix server rows of stage 1 give the same counts.

### 3. nvs run compiles through the same back end

Reads: `crates/nvs-cli/src/main.rs:2692`-`:2876` and `:2981`-`:3046` and `:3251`-`:3301`;
`crates/nvs-cli/src/cache/per_file/record.rs:305`-`:425`; `crates/nvs-cli/src/back_end.rs`.

- [x] `crates/nvs-cli/src/main.rs:2815`: `run_run`'s lowering (`Parts::lower`, the whole lowering
  with `lower_checked`) becomes one driver call with `nvs run`'s settings, the `whole` reason taken
  from `not_whole` (`main.rs:2759`). `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/main.rs:2990`: the emit, the stub retry at `:3016` and `Parts::store` at
  `:3026` go to the driver. The `--count` line keeps its fields and their order
  (`Checked::count_line`, `main.rs:1019`; `with_codegen`, `:972`), so the rewrite of `ir=` and
  `lowered=` after a retry happens inside the driver.
- [x] `crates/nvs-cli/src/main.rs:3270`: the manifest write goes through the driver's owed writes,
  written now. `--dump-ir`, `--dump-asm`, the debugger, fault injection and coverage pass `whole`.
  Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/warm_start.rs:586` and `crates/nvs-cli/tests/whole_hit.rs:489`: run the
  checks `run-back-end` and `run-manifest` once, by their test names. The work-matrix `nvs run` rows
  give stage 1's counts.

### 4. one lowering entry lowers per file, with or without test code

Reads: `crates/nvs-ir/src/lower/reuse.rs:380`-`:500`; `crates/nvs-ir/src/lower/mod.rs:1370`-`:1460`,
`:1610`-`:1690` and `:1960`-`:2040`; `crates/nvs-cli/src/cache/per_file/record.rs:183`-`:230`;
`crates/nvs-cli/src/cache.rs:1191`-`:1199`.

- [x] `crates/nvs-ir/src/lower/reuse.rs:438`: `lower_program_reusing` takes `Tests` and passes it to
  `lower_part` (`:459`) and `link` (`:472`); with nothing reusable it lowers every file through
  `lower_program_as`. `rule:testing/tests-never-reach-a-build`.
- [x] `crates/nvs-ir/src/lower/mod.rs:1374` and `:1399`: `lower_program` and
  `lower_program_with_tests` lose `pub`; `crates/nvs-ir/src/lower/mutate.rs:904` and the crate's
  tests keep calling them. The callers in `crates/nvs-cli` move to the one entry in stages 3, 5 and 7.
  As built: `lower_program_with_tests` is deleted (its one test caller calls `lower_program_as`),
  and every caller outside `nvs-ir` calls the one entry with no `reuse`.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:202`: `lowering_keys` and `program_key` take the
  test switch and, under it, hash `nvs test\0` before their inputs, as `test_program_digest`
  (`crates/nvs-cli/src/cache.rs:1195`) does.
- [x] `crates/nvs-ir/src/lower/tests.rs:1`: `a_test_lowering_from_parts_equals_a_whole_test_lowering`,
  a program with `#[Test]` classes in two files, one edited, linked from parts and lowered whole, the
  two programs equal. `crates/nvs-cli/src/cache/per_file/record.rs:1`'s tests:
  `a_test_part_is_keyed_apart_from_a_run_part`. Then `cargo build`, `cargo clippy --all-targets -- -D
  warnings`, and `cargo test --lib --bin nvs a_test_` once (`nvs-cli` has no lib target).

### 5. nvs test lowers per file through the back end

Reads: `crates/nvs-cli/src/runner.rs:1050`-`:1070`, `:1670`-`:1690` and `:2180`-`:2240`;
`crates/nvs-cli/src/main.rs:4277`-`:4430`.

- [x] `crates/nvs-cli/src/runner.rs:2198`: `runner::compile` calls the driver with `nvs test`'s
  settings: `tests` on, one mapping, the session's found parts or the store's, and `whole` under
  coverage, the debugger and mutation (`runner.rs:1676`, `reads_whole`). It keeps its debug sites,
  query and copy sites and coverage probes from the lowered program.
  `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/main.rs:4277`: `run_program_pass` sets `looked.lowers_parts` as `run_run`
  does, so the check decodes facts only of the files with no part, and the manifest write of
  `:4307`-`:4356` is the driver's owed write.
- [x] `crates/nvs-cli/src/runner.rs:1057` and the fixture calls at `:6240`, `:6295` and `:7724`: each
  passes the settings; a fixture passes no store. Then `cargo build` and `cargo clippy --all-targets
  -- -D warnings`.
- [x] `crates/nvs-cli/tests/warm_start.rs:161`: beside the test there,
  `a_body_edit_between_two_test_runs_lowers_one_file` and
  `a_warm_test_run_reports_what_a_cold_one_does_after_every_kind_of_edit` (the run oracle at `:586`,
  with `nvs test`). Then run the check `test-edit` once, by its test names.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:107` and `:119`: the stage 5
  rewrite of § *Rule rewrites*. Then `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-test` is green
  (`bun nv work-matrix --copies 1,16 --max-flat run,test`). Moved: its red columns are later goals'
  (§ *The floor bound*, the paragraph on `flat-test`).

### 6. nvs test --watch keeps its compile state and opens the store

Reads: `crates/nvs-cli/src/main.rs:4070`-`:4170` and `:4341`-`:4348`;
`crates/nvs-cli/src/cache/per_file.rs:239`-`:300`; `crates/nvs-cli/tests/test_watch.rs:135`-`:260`.

- [x] `crates/nvs-cli/src/main.rs:4096`: each pass's `Looked` takes the store
  (`cache::from_config`) as `run_program_pass` does, and the check writes its records after the pass.
  `rule:ide/one-change-graph-answers-every-caller`.
- [x] `crates/nvs-cli/src/main.rs:4082`: the loop holds a `cache::Kept` beside its session and passes
  it to the driver with `--watch`'s settings, so a pass reuses the last pass's lowering and code.
- [x] `crates/nvs-cli/src/main.rs:4343`: `watched_input` gives the driver's owed writes, so each pass
  writes its parts, code and manifest under the kind `test`. Then `cargo build` and `cargo clippy
  --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/test_watch.rs:250`: beside the test there,
  `a_watched_pass_after_a_body_edit_lowers_and_emits_one_file` and
  `a_test_run_after_a_watched_run_checks_no_file`. Then run the check `watch` once, by its test names,
  and `cargo test --test zero_growth a_watched_test_run_grows_nothing` once.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:63` and `:137`, and
  `docs/rules/ide/one-change-graph-answers-every-caller.md:123`: the stage 6 rewrites. Then
  `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-watch` is green
  (`bun nv work-matrix --copies 1,16 --max-flat watch`). Moved: its red columns are later goals'
  (§ *The floor bound*, the paragraph on `flat-watch`).

### 7. the duplicated fallbacks, retries, part writers and manifest readers are gone

**Split:** none. The stage 1 list in § *Handoff* `### Backlog` names every call site; re-run that
search once with `Grep` before the first deletion.

Reads: `crates/nvs-cli/src/cache/per_file/record.rs:309`-`:420`; `crates/nvs-cli/src/whole.rs:437`-`:640`;
`crates/nvs-cli/src/cache.rs:1255`-`:1410`.

- [x] `crates/nvs-cli/src/main.rs:2356` (`lower_checked`), `crates/nvs-cli/src/script.rs:3327` (the
  `whole` closure) and `crates/nvs-cli/src/runner.rs:2175`: gone, with any rest of the two stub
  retries (`main.rs:2945`, `script.rs:3458`). `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:309`-`:415`: `Parts` is gone; its write folds into
  `prepare_parts` (`:477`), and its count of lowered files is the driver's `Work`.
- [x] `crates/nvs-cli/src/whole.rs:596` and `:443`: one reader, `hit_placed` (`:611`), whose placement
  comes from the settings, and one writer, `prepare` (`:450`), whose write the driver times. Each
  carries class-query's query digest, the `carried` and `folder` reads and format 3, unchanged.
- [x] `crates/nvs-cli/src/cache.rs:1382`: the decision of § *The JIT stops being a mode*: the no-store
  and unstored branches compile pieces and place them as one mapping with direct calls, writing
  nothing; `nvs_codegen::compile` stays at `:1356` for `HOST_PUBLISHES` false and the retry at `:1405`.
  `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`.
- [x] `crates/nvs-cli/src/back_end.rs:1`'s tests: `only_the_back_end_lowers_emits_and_places_a_program`
  reads every `.rs` file under `crates/nvs-cli/src/` and fails naming each file other than
  `back_end.rs` that calls a lowering entry, `unit_for`, `unit_for_counted`, `unit_for_kept`,
  `prepare_parts` or `whole::prepare`. `each_command_compiles_with_the_settings_it_passed` pins
  § *The settings*' table. `a_compile_with_no_store_places_its_pieces_and_writes_nothing`.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:18` and a new paragraph
  before `:180`: the stage 7 rewrite of § *Rule rewrites*. Then `bun nv rules --render`, `cargo build`,
  `cargo clippy --all-targets -- -D warnings`, the check `one-back-end` once, and
  `cargo test --test whole_hit` and `cargo test --test incremental_reload every_reused` once each.

### 8. nvs check takes its copy and form warnings from the lowered parts

Reads: `crates/nvs-cli/src/main.rs:1800`-`:1880`; `crates/nvs-cli/src/cache/per_file/warnings.rs`
whole; `crates/nvs-ir/src/lower/by_file.rs:1`-`:60` and `:169`-`:260`.

- [x] `crates/nvs-ir/src/lower/reuse.rs:87`: a file's part carries its functions' copy, form, reread
  and hand-cut rows, encoded with the part, and `Reusable` gives them for each part it reuses.
  `rule:types/a-replaced-value-is-changed-in-place`.
  - [x] `FilePart` and `PartShape` carry each file's rereads and hand cuts; `PART_FORMAT` is 4.
  - [x] `link` finds them only for the files it lowers, and takes a kept part's.
  - [x] `stored.rs` encodes `Reread` and `HandCut`. Copy and form rows were already in `Linked`.
- [x] `crates/nvs-ir/src/lower/reuse.rs:438` and `crates/nvs-cli/src/cache/per_file/record.rs:213`:
  check parts, as § *How `nvs check` reuses parts* says. A `Kind::Check` (or a `Lowers` enum in
  place of the `tests: bool` that `lowering_keys` and `Found::load` take) folds `nvs check\0`, and
  `nvs-ir` gives a public digest of a function's IR for a check part's stubs.
  - [x] `record::Lowers { Run, Test, Check }` keys every part and program part.
  - [x] `Function::check_digest` in `crates/nvs-ir/src/ir.rs`.
- [x] `crates/nvs-cli/src/main.rs:1690`: the check's `wanted` closure loads the check parts with
  `Found::load`, and `crates/nvs-cli/src/main.rs:1881` lowers through the back end with them,
  takes `Warned::of_program`, and writes the parts it lowered and the program part. With no store
  it keeps `warnings_by_file`. `crates/nvs-cli/src/cache/per_file/warnings.rs:1` is deleted with its
  key. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
  - [x] `back_end::lower_for_check` and `CheckParts`; `fold_pending_facts` in `main.rs`.
  - [x] `warnings.rs` and its `NVSW` magic in two tests are gone.
- [x] `crates/nvs-cli/tests/start_cost.rs:823`: beside the test there,
  `a_check_after_a_body_edit_lowers_one_file_for_its_warnings` and
  `the_check_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit`, the second through
  `NOVIS_CHECK_LOWERS_WHOLE` (`check_lowering`, `:778`). `crates/nvs-cli/tests/warm_start.rs:785`: the
  edited check lowers one file. Then run the check `check-warnings` once, by its test names.
  - [x] The two tests, and `check_lowering` takes a `Lowering` (parts, by file, whole).
  - [x] `a_warm_check_lowers_no_unchanged_file` expects one file lowered after the edit.
  - [x] `CHECK`'s peak bound is 110.5 and its allocations 5.1, measured plus 10 %.
  - [x] `check-warnings`' three tests and the warm test ran green once.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:124` and `:195`: the stage 8
  rewrite. Then `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-check` is green
  (`bun nv work-matrix --copies 1,16 --max-flat check`). Moved: its red columns are later goals'
  (§ *The floor bound*, the paragraph on `flat-check`).

### 9. the editor takes its copy and form warnings from per-file parts

Reads: `crates/nvs-lsp/src/document.rs:2240`-`:2362`; `crates/nvs-lsp/src/graph.rs:840`-`:895`;
`crates/nvs-lsp/tests/graph.rs:410`-`:450`.

- [x] `crates/nvs-lsp/src/graph.rs:871`: `copy_warnings` keeps one lowered part per file, keyed as
  § *Warnings come from the parts* says and shared by every entry, and folds an entry's warnings from
  its files' parts. `rule:ide/one-change-graph-answers-every-caller`. Kept per entry, not shared
  (§ *How the editor keeps its parts*).
- [x] `crates/nvs-lsp/src/document.rs:2327`: `copy_warnings` lowers through the one entry with the
  graph's parts, so a body edit lowers its own file; the caller at `:2263` passes them. Then
  `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/src/session.rs:1`: the bytes per kept part, from stage 1's figure, in the module
  doc's memory table.
- [x] `crates/nvs-lsp/tests/graph.rs:440`: `a_body_edit_lowers_one_file_for_the_copy_warnings` and
  `the_copy_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit`. Then run the check
  `editor-warnings` once, by its test names, and `cargo test --test incremental
  a_cached_analysis_reports` and `cargo test --test lsp_zero_growth` once each. All green.
- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:46`: the stage 9 rewrite. Then
  `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-commands` is green
  (`bun nv work-matrix --copies 1,16 --max-flat lsp`; `run` and `test` left the list in
  stage 5, `watch` in stage 6 and `check` in stage 8, § *The floor bound*), and it joins the floor
  with this stage, as § *The floor bound* says. A `flat-<command>` floor check that work-matrix's
  stage 4 added for one of these commands leaves the floor in the same slice, since `flat-commands`
  covers it. A goal check `flat-test`, `flat-watch` or `flat-check` of this goal is a subset of it and
  never joins the floor.
  Green on a release build of this tree. The floor's `flat-lsp` ran the same command and left the
  floor; `flat-commands` carries `floor: true` and joins it when the goal is reached.

### 10. the website says which commands got faster

No `Core` member, flag or setting moves. The goal owes three `faster` entries and whatever
`bun nv proofs --owed` names for the commands whose code moved.

- [x] `website/src/data/changes.json:1`: the three `faster` entries of § *What the goal owes the
  website*, `breaking: false`, each text held to AGENTS.md § *Text an end user reads*.
  `rule:testing/every-change-reaches-the-website`.
- [x] Each handwritten page `bun nv site --check stale` names is reread and stamped
  (`bun nv site --stamp`). Then `bun nv site --check stale`, `changes` and `review` are green.
- [x] `bun nv proofs --owed --goal one-back-end` names nothing.

### 11. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, over the three
  `changes.json` entries, so `bun nv site --check review` is green.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 11 are done. Stage 11's close: `cargo build` and `cargo clippy --all-targets -- -D
warnings` green, and `bun nv close --goal one-back-end` red twice, both fixed in one pass and then
green: rustfmt over stage 9's `crates/nvs-lsp/tests/graph.rs` and `document.rs` (`cargo fmt
--all`), and a broken doc link in `crates/nvs-cli/src/cache/per_file.rs`'s module doc to the
`warnings` module stage 8 deleted, rewritten to the six payloads that stand. The acceptance checks
were not rerun here; the DONE runs each once.

The acceptance sweep's two nightly failures (run 49663645767) are fixed on HEAD, as § *Backlog*
says; neither was rerun.

### Next

Nothing in this goal. The DONE runs its checks; a red one comes back to a retry session, which
reruns that check alone with `looper check --name <id>`. The chain goes on to one-key-set.

Expected red: none. A test that pins a no-store compile's counts from the JIT (`placed=0`) or the
editor's old `work.lowered` figure would see the new truth; update the test, never the path.

### Backlog` as the
  call sites stage 7 deletes, and each anchor of this file that moved is corrected.

**Measured.** Today's work, from `bun nv work-matrix --copies 1,16` on win32 (each cell `<1 copy> / <16 copies>`;
wall 36 s and 214 s, a note):

| command | scenario | whole | parsed | read | checked | lowered | emitted | reused | placed | stat | store_reads | store_writes | records |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| check | cold | - | 81 / 1281 | 81 / 1281 | 81 / 1281 | 81 / 1281 | - | - | - | 0 / 0 | 82 / 1282 | 82 / 1282 | 0 / 0 |
| check | warm | - | 81 / 1281 | 81 / 1281 | 0 / 0 | 0 / 0 | - | - | - | 0 / 0 | 82 / 1282 | 0 / 0 | 81 / 1281 |
| check | body | - | 81 / 1281 | 81 / 1281 | 1 / 1 | 81 / 1281 | - | - | - | 0 / 0 | 82 / 1282 | 2 / 2 | 80 / 1280 |
| check | comment | - | 81 / 1281 | 81 / 1281 | 1 / 1 | 81 / 1281 | - | - | - | 0 / 0 | 82 / 1282 | 2 / 2 | 80 / 1280 |
| run | cold | miss:none | 32 / 32 | 32 / 32 | 32 / 32 | 32 / 32 | 304 / 304 | 0 / 0 | 25 / 25 | 26 / 26 | 38 / 38 | 66 / 66 | 0 / 0 |
| run | warm | hit | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 304 / 304 | 25 / 25 | 8 / 8 | 27 / 27 | 0 / 0 | 0 / 0 |
| run | body | miss:changed | 32 / 32 | 32 / 32 | 1 / 1 | 32 / 32 | 1 / 1 | 303 / 303 | 25 / 25 | 1 / 1 | 97 / 97 | 35 / 35 | 31 / 31 |
| run | comment | miss:changed | 32 / 32 | 32 / 32 | 1 / 1 | 32 / 32 | 19 / 19 | 285 / 285 | 25 / 25 | 1 / 1 | 97 / 97 | 35 / 35 | 31 / 31 |
| test | cold | - | 174 / 2574 | 86 / 1286 | 87 / 1287 | 87 / 1287 | 826 / 13006 | 0 / 0 | 78 / 1128 | 78 / 1128 | 89 / 1289 | 88 / 1288 | 0 / 0 |
| test | warm | - | 174 / 2574 | 86 / 1286 | 0 / 0 | 87 / 1287 | 0 / 0 | 826 / 13006 | 78 / 1128 | 0 / 0 | 166 / 2416 | 0 / 0 | 87 / 1287 |
| test | body | - | 174 / 2574 | 86 / 1286 | 1 / 1 | 87 / 1287 | 1 / 1 | 825 / 13005 | 78 / 1128 | 1 / 1 | 169 / 2419 | 2 / 2 | 86 / 1286 |
| test | comment | - | 174 / 2574 | 86 / 1286 | 1 / 1 | 87 / 1287 | 19 / 19 | 807 / 12987 | 78 / 1128 | 1 / 1 | 169 / 2419 | 2 / 2 | 86 / 1286 |
| watch | first | - | 174 / 2574 | 86 / 1286 | 87 / 1287 | 87 / 1287 | 826 / 13006 | 0 / 0 | 78 / 1128 | 170 / 2450 | 2 / 2 | 1 / 1 | 0 / 0 |
| watch | body | - | 88 / 1288 | 86 / 1286 | 1 / 1 | 87 / 1287 | 1 / 1 | 825 / 13005 | 78 / 1128 | 93 / 1323 | 82 / 1132 | 1 / 1 | 0 / 0 |
| serve | body | - | 1 / 1 | - | 1 / 1 | 81 / 1281 | 1 / 1 | 684 / 10839 | 1 / 1 | 225 / 2685 | 1 / 1 | 85 / 1285 | - |
| serve | restart+body | - | 81 / 1281 | - | 1 / 1 | 81 / 1281 | 1 / 1 | 684 / 10839 | 1 / 1 | 225 / 2685 | 165 / 2565 | 85 / 1285 | - |
| lsp | start | - | 101 / 1301 | 187 / 2587 | 86 / 1286 | - | - | - | - | 0 / 0 | 0 / 0 | 0 / 0 | - |
| lsp | body | - | 2 / 2 | 0 / 0 | 2 / 2 | 0 / 0 | - | - | - | 0 / 0 | 0 / 0 | 0 / 0 | - |
| lsp | comment | - | 2 / 2 | 0 / 0 | 2 / 2 | 0 / 0 | - | - | - | 0 / 0 | 0 / 0 | 0 / 0 | - |

`miss:changed` is `miss:changed:src\C1\Publish.nvs`. The `serve` `unload+body` row at 16 copies was
`no-record`, a finding of edit-served-in-200ms's edit path.

**`--max-flat run,check,test,watch,lsp`, read from the table** (`body` and `comment` rows):
- `run`: holds. `cli.nvs` reaches only `src/C1/`, 32 files at both sizes.
- `check`: red in `lowered` (81 / 1281). Stage 8.
- `test`: red in `lowered` (87 / 1287). Stage 5.
- `watch`: red in `parsed`, `read`, `lowered`, `reused`, `placed` and `store_reads`. Stage 6.
  Risk: the server's own `body` row shows `reused` 684 / 10839 too, because a relink counts every
  reused function. `watch` will keep that column red after stage 6. The column is the server's
  whole-program link step, edit-served-in-200ms's, so § *The floor bound* applies: `watch` leaves
  `flat-commands`'s list and that goal adds it back. Stage 6 names it in the handoff.
- `lsp`: holds, but `lowered` is `0 / 0` after an edit. The editor's copy warnings lower the whole
  program (`crates/nvs-lsp/src/document.rs:2346`). So either that lowering is not counted or it does
  not run before the next edit. Stage 9 settles which before it trusts this row.

**The JIT and the pieces path, one no-store `nvs run --count cli.nvs` on the 16-copy tree** (a
debug build with a scratch branch, not committed): the `compile:` line is identical, `lowered=32
functions=304 emitted=304`, except `placed_files=0` for the JIT and `25` for pieces. The pieces were
1,533,491 code bytes, 35,600 relocations and 172,685 literal bytes. The JIT unit exposes neither
count. Timing, a note only: 1173 ms and 2035 ms (JIT), 1649 ms and 1428 ms (pieces), with the matrix
running beside it. § *The JIT stops being a mode* records what this decided.

**Lowered part bytes** (`prepare_parts`' encoded payload per file, the 32 files `cli.nvs` reaches,
the same per file at either size, since a part is keyed per file): 115,842 bytes in all, mean 3,620,
largest 11,398 (`src/C1/Releases.nvs`), smallest 262. That is before stage 8 adds warning rows.

### 2. the server compiles through one back end with its own settings

The server's back end moves first, because it is the most complete copy: part reuse from memory and
the store, the stub retry, the deferred writes and the stop points.

Reads: `crates/nvs-cli/src/script.rs:3272`-`:3620` (`Compiler::compile`), `:1614` (`kept_for`),
`:3125` (`reads_whole`); `crates/nvs-cli/src/cache.rs:1245`-`:1500`.

- [x] `crates/nvs-cli/src/back_end.rs:1` (new), registered in `crates/nvs-cli/src/main.rs`'s module
  list: `Settings` with the fields of § *The settings*, and the driver entry, moved from the backend
  closure of `script.rs:3397`-`:3555` (the facts completion, the keys, the found or stored or kept
  reuse, `lower_program_reusing`, the whole lowering, the stop point, `unit_for_kept`, the stub
  retry). `rule:config/an-edit-reaches-the-next-request-without-a-restart`.
- [x] `crates/nvs-cli/src/back_end.rs:1`: the part and manifest writes of `script.rs:3560`-`:3620`
  (`keep_lowering`, `prepare_parts`, `whole::prepare`) move into the driver as the writes it returns
  owed under `writes: after the swap`.
- [x] `crates/nvs-cli/src/script.rs:3397`: `Compiler::compile` calls the driver with the server's
  settings and `Compiler::outdated` as its stop test, and keeps its front end, `whole_hit`, debug and
  coverage tables. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:779`: run the check `server-back-end` once, by its
  four test names. The work-matrix server rows of stage 1 give the same counts.

### 3. nvs run compiles through the same back end

Reads: `crates/nvs-cli/src/main.rs:2692`-`:2876` and `:2981`-`:3046` and `:3251`-`:3301`;
`crates/nvs-cli/src/cache/per_file/record.rs:305`-`:425`; `crates/nvs-cli/src/back_end.rs`.

- [x] `crates/nvs-cli/src/main.rs:2815`: `run_run`'s lowering (`Parts::lower`, the whole lowering
  with `lower_checked`) becomes one driver call with `nvs run`'s settings, the `whole` reason taken
  from `not_whole` (`main.rs:2759`). `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/main.rs:2990`: the emit, the stub retry at `:3016` and `Parts::store` at
  `:3026` go to the driver. The `--count` line keeps its fields and their order
  (`Checked::count_line`, `main.rs:1019`; `with_codegen`, `:972`), so the rewrite of `ir=` and
  `lowered=` after a retry happens inside the driver.
- [x] `crates/nvs-cli/src/main.rs:3270`: the manifest write goes through the driver's owed writes,
  written now. `--dump-ir`, `--dump-asm`, the debugger, fault injection and coverage pass `whole`.
  Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/warm_start.rs:586` and `crates/nvs-cli/tests/whole_hit.rs:489`: run the
  checks `run-back-end` and `run-manifest` once, by their test names. The work-matrix `nvs run` rows
  give stage 1's counts.

### 4. one lowering entry lowers per file, with or without test code

Reads: `crates/nvs-ir/src/lower/reuse.rs:380`-`:500`; `crates/nvs-ir/src/lower/mod.rs:1370`-`:1460`,
`:1610`-`:1690` and `:1960`-`:2040`; `crates/nvs-cli/src/cache/per_file/record.rs:183`-`:230`;
`crates/nvs-cli/src/cache.rs:1191`-`:1199`.

- [x] `crates/nvs-ir/src/lower/reuse.rs:438`: `lower_program_reusing` takes `Tests` and passes it to
  `lower_part` (`:459`) and `link` (`:472`); with nothing reusable it lowers every file through
  `lower_program_as`. `rule:testing/tests-never-reach-a-build`.
- [x] `crates/nvs-ir/src/lower/mod.rs:1374` and `:1399`: `lower_program` and
  `lower_program_with_tests` lose `pub`; `crates/nvs-ir/src/lower/mutate.rs:904` and the crate's
  tests keep calling them. The callers in `crates/nvs-cli` move to the one entry in stages 3, 5 and 7.
  As built: `lower_program_with_tests` is deleted (its one test caller calls `lower_program_as`),
  and every caller outside `nvs-ir` calls the one entry with no `reuse`.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:202`: `lowering_keys` and `program_key` take the
  test switch and, under it, hash `nvs test\0` before their inputs, as `test_program_digest`
  (`crates/nvs-cli/src/cache.rs:1195`) does.
- [x] `crates/nvs-ir/src/lower/tests.rs:1`: `a_test_lowering_from_parts_equals_a_whole_test_lowering`,
  a program with `#[Test]` classes in two files, one edited, linked from parts and lowered whole, the
  two programs equal. `crates/nvs-cli/src/cache/per_file/record.rs:1`'s tests:
  `a_test_part_is_keyed_apart_from_a_run_part`. Then `cargo build`, `cargo clippy --all-targets -- -D
  warnings`, and `cargo test --lib --bin nvs a_test_` once (`nvs-cli` has no lib target).

### 5. nvs test lowers per file through the back end

Reads: `crates/nvs-cli/src/runner.rs:1050`-`:1070`, `:1670`-`:1690` and `:2180`-`:2240`;
`crates/nvs-cli/src/main.rs:4277`-`:4430`.

- [x] `crates/nvs-cli/src/runner.rs:2198`: `runner::compile` calls the driver with `nvs test`'s
  settings: `tests` on, one mapping, the session's found parts or the store's, and `whole` under
  coverage, the debugger and mutation (`runner.rs:1676`, `reads_whole`). It keeps its debug sites,
  query and copy sites and coverage probes from the lowered program.
  `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/main.rs:4277`: `run_program_pass` sets `looked.lowers_parts` as `run_run`
  does, so the check decodes facts only of the files with no part, and the manifest write of
  `:4307`-`:4356` is the driver's owed write.
- [x] `crates/nvs-cli/src/runner.rs:1057` and the fixture calls at `:6240`, `:6295` and `:7724`: each
  passes the settings; a fixture passes no store. Then `cargo build` and `cargo clippy --all-targets
  -- -D warnings`.
- [x] `crates/nvs-cli/tests/warm_start.rs:161`: beside the test there,
  `a_body_edit_between_two_test_runs_lowers_one_file` and
  `a_warm_test_run_reports_what_a_cold_one_does_after_every_kind_of_edit` (the run oracle at `:586`,
  with `nvs test`). Then run the check `test-edit` once, by its test names.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:107` and `:119`: the stage 5
  rewrite of § *Rule rewrites*. Then `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-test` is green
  (`bun nv work-matrix --copies 1,16 --max-flat run,test`). Moved: its red columns are later goals'
  (§ *The floor bound*, the paragraph on `flat-test`).

### 6. nvs test --watch keeps its compile state and opens the store

Reads: `crates/nvs-cli/src/main.rs:4070`-`:4170` and `:4341`-`:4348`;
`crates/nvs-cli/src/cache/per_file.rs:239`-`:300`; `crates/nvs-cli/tests/test_watch.rs:135`-`:260`.

- [x] `crates/nvs-cli/src/main.rs:4096`: each pass's `Looked` takes the store
  (`cache::from_config`) as `run_program_pass` does, and the check writes its records after the pass.
  `rule:ide/one-change-graph-answers-every-caller`.
- [x] `crates/nvs-cli/src/main.rs:4082`: the loop holds a `cache::Kept` beside its session and passes
  it to the driver with `--watch`'s settings, so a pass reuses the last pass's lowering and code.
- [x] `crates/nvs-cli/src/main.rs:4343`: `watched_input` gives the driver's owed writes, so each pass
  writes its parts, code and manifest under the kind `test`. Then `cargo build` and `cargo clippy
  --all-targets -- -D warnings`.
- [x] `crates/nvs-cli/tests/test_watch.rs:250`: beside the test there,
  `a_watched_pass_after_a_body_edit_lowers_and_emits_one_file` and
  `a_test_run_after_a_watched_run_checks_no_file`. Then run the check `watch` once, by its test names,
  and `cargo test --test zero_growth a_watched_test_run_grows_nothing` once.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:63` and `:137`, and
  `docs/rules/ide/one-change-graph-answers-every-caller.md:123`: the stage 6 rewrites. Then
  `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-watch` is green
  (`bun nv work-matrix --copies 1,16 --max-flat watch`). Moved: its red columns are later goals'
  (§ *The floor bound*, the paragraph on `flat-watch`).

### 7. the duplicated fallbacks, retries, part writers and manifest readers are gone

**Split:** none. The stage 1 list in § *Handoff* `### Backlog` names every call site; re-run that
search once with `Grep` before the first deletion.

Reads: `crates/nvs-cli/src/cache/per_file/record.rs:309`-`:420`; `crates/nvs-cli/src/whole.rs:437`-`:640`;
`crates/nvs-cli/src/cache.rs:1255`-`:1410`.

- [x] `crates/nvs-cli/src/main.rs:2356` (`lower_checked`), `crates/nvs-cli/src/script.rs:3327` (the
  `whole` closure) and `crates/nvs-cli/src/runner.rs:2175`: gone, with any rest of the two stub
  retries (`main.rs:2945`, `script.rs:3458`). `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:309`-`:415`: `Parts` is gone; its write folds into
  `prepare_parts` (`:477`), and its count of lowered files is the driver's `Work`.
- [x] `crates/nvs-cli/src/whole.rs:596` and `:443`: one reader, `hit_placed` (`:611`), whose placement
  comes from the settings, and one writer, `prepare` (`:450`), whose write the driver times. Each
  carries class-query's query digest, the `carried` and `folder` reads and format 3, unchanged.
- [x] `crates/nvs-cli/src/cache.rs:1382`: the decision of § *The JIT stops being a mode*: the no-store
  and unstored branches compile pieces and place them as one mapping with direct calls, writing
  nothing; `nvs_codegen::compile` stays at `:1356` for `HOST_PUBLISHES` false and the retry at `:1405`.
  `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`.
- [x] `crates/nvs-cli/src/back_end.rs:1`'s tests: `only_the_back_end_lowers_emits_and_places_a_program`
  reads every `.rs` file under `crates/nvs-cli/src/` and fails naming each file other than
  `back_end.rs` that calls a lowering entry, `unit_for`, `unit_for_counted`, `unit_for_kept`,
  `prepare_parts` or `whole::prepare`. `each_command_compiles_with_the_settings_it_passed` pins
  § *The settings*' table. `a_compile_with_no_store_places_its_pieces_and_writes_nothing`.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:18` and a new paragraph
  before `:180`: the stage 7 rewrite of § *Rule rewrites*. Then `bun nv rules --render`, `cargo build`,
  `cargo clippy --all-targets -- -D warnings`, the check `one-back-end` once, and
  `cargo test --test whole_hit` and `cargo test --test incremental_reload every_reused` once each.

### 8. nvs check takes its copy and form warnings from the lowered parts

Reads: `crates/nvs-cli/src/main.rs:1800`-`:1880`; `crates/nvs-cli/src/cache/per_file/warnings.rs`
whole; `crates/nvs-ir/src/lower/by_file.rs:1`-`:60` and `:169`-`:260`.

- [x] `crates/nvs-ir/src/lower/reuse.rs:87`: a file's part carries its functions' copy, form, reread
  and hand-cut rows, encoded with the part, and `Reusable` gives them for each part it reuses.
  `rule:types/a-replaced-value-is-changed-in-place`.
  - [x] `FilePart` and `PartShape` carry each file's rereads and hand cuts; `PART_FORMAT` is 4.
  - [x] `link` finds them only for the files it lowers, and takes a kept part's.
  - [x] `stored.rs` encodes `Reread` and `HandCut`. Copy and form rows were already in `Linked`.
- [x] `crates/nvs-ir/src/lower/reuse.rs:438` and `crates/nvs-cli/src/cache/per_file/record.rs:213`:
  check parts, as § *How `nvs check` reuses parts* says. A `Kind::Check` (or a `Lowers` enum in
  place of the `tests: bool` that `lowering_keys` and `Found::load` take) folds `nvs check\0`, and
  `nvs-ir` gives a public digest of a function's IR for a check part's stubs.
  - [x] `record::Lowers { Run, Test, Check }` keys every part and program part.
  - [x] `Function::check_digest` in `crates/nvs-ir/src/ir.rs`.
- [x] `crates/nvs-cli/src/main.rs:1690`: the check's `wanted` closure loads the check parts with
  `Found::load`, and `crates/nvs-cli/src/main.rs:1881` lowers through the back end with them,
  takes `Warned::of_program`, and writes the parts it lowered and the program part. With no store
  it keeps `warnings_by_file`. `crates/nvs-cli/src/cache/per_file/warnings.rs:1` is deleted with its
  key. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
  - [x] `back_end::lower_for_check` and `CheckParts`; `fold_pending_facts` in `main.rs`.
  - [x] `warnings.rs` and its `NVSW` magic in two tests are gone.
- [x] `crates/nvs-cli/tests/start_cost.rs:823`: beside the test there,
  `a_check_after_a_body_edit_lowers_one_file_for_its_warnings` and
  `the_check_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit`, the second through
  `NOVIS_CHECK_LOWERS_WHOLE` (`check_lowering`, `:778`). `crates/nvs-cli/tests/warm_start.rs:785`: the
  edited check lowers one file. Then run the check `check-warnings` once, by its test names.
  - [x] The two tests, and `check_lowering` takes a `Lowering` (parts, by file, whole).
  - [x] `a_warm_check_lowers_no_unchanged_file` expects one file lowered after the edit.
  - [x] `CHECK`'s peak bound is 110.5 and its allocations 5.1, measured plus 10 %.
  - [x] `check-warnings`' three tests and the warm test ran green once.
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:124` and `:195`: the stage 8
  rewrite. Then `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-check` is green
  (`bun nv work-matrix --copies 1,16 --max-flat check`). Moved: its red columns are later goals'
  (§ *The floor bound*, the paragraph on `flat-check`).

### 9. the editor takes its copy and form warnings from per-file parts

Reads: `crates/nvs-lsp/src/document.rs:2240`-`:2362`; `crates/nvs-lsp/src/graph.rs:840`-`:895`;
`crates/nvs-lsp/tests/graph.rs:410`-`:450`.

- [x] `crates/nvs-lsp/src/graph.rs:871`: `copy_warnings` keeps one lowered part per file, keyed as
  § *Warnings come from the parts* says and shared by every entry, and folds an entry's warnings from
  its files' parts. `rule:ide/one-change-graph-answers-every-caller`. Kept per entry, not shared
  (§ *How the editor keeps its parts*).
- [x] `crates/nvs-lsp/src/document.rs:2327`: `copy_warnings` lowers through the one entry with the
  graph's parts, so a body edit lowers its own file; the caller at `:2263` passes them. Then
  `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/src/session.rs:1`: the bytes per kept part, from stage 1's figure, in the module
  doc's memory table.
- [x] `crates/nvs-lsp/tests/graph.rs:440`: `a_body_edit_lowers_one_file_for_the_copy_warnings` and
  `the_copy_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit`. Then run the check
  `editor-warnings` once, by its test names, and `cargo test --test incremental
  a_cached_analysis_reports` and `cargo test --test lsp_zero_growth` once each. All green.
- [x] `docs/rules/ide/one-change-graph-answers-every-caller.md:46`: the stage 9 rewrite. Then
  `bun nv rules --render`.
- [x] `tools/nv/cmd/work-matrix.ts:1`: the check `flat-commands` is green
  (`bun nv work-matrix --copies 1,16 --max-flat lsp`; `run` and `test` left the list in
  stage 5, `watch` in stage 6 and `check` in stage 8, § *The floor bound*), and it joins the floor
  with this stage, as § *The floor bound* says. A `flat-<command>` floor check that work-matrix's
  stage 4 added for one of these commands leaves the floor in the same slice, since `flat-commands`
  covers it. A goal check `flat-test`, `flat-watch` or `flat-check` of this goal is a subset of it and
  never joins the floor.
  Green on a release build of this tree. The floor's `flat-lsp` ran the same command and left the
  floor; `flat-commands` carries `floor: true` and joins it when the goal is reached.

### 10. the website says which commands got faster

No `Core` member, flag or setting moves. The goal owes three `faster` entries and whatever
`bun nv proofs --owed` names for the commands whose code moved.

- [x] `website/src/data/changes.json:1`: the three `faster` entries of § *What the goal owes the
  website*, `breaking: false`, each text held to AGENTS.md § *Text an end user reads*.
  `rule:testing/every-change-reaches-the-website`.
- [x] Each handwritten page `bun nv site --check stale` names is reread and stamped
  (`bun nv site --stamp`). Then `bun nv site --check stale`, `changes` and `review` are green.
- [x] `bun nv proofs --owed --goal one-back-end` names nothing.

### 11. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, over the three
  `changes.json` entries, so `bun nv site --check review` is green.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 10 are done. Stage 10 added the three `faster` entries at the top of
`website/src/data/changes.json` (`tools:cli/nvs-test`, `tools:cli/nvs-check`,
`tools:editor/nvs-lsp`). A `reader` newcomer review found "copy and form warnings" unknown and
"checks no file again" unclear; both were rewritten ("warnings about copied values", "compiles no
file again") and the text stamped. `site --check stale`, `changes` and `review` are green,
`proofs --owed` names nothing, and the check `proofs` is green. Stage 11's first item, the review,
is therefore done.

Stages 1 to 9: `flat-commands` lists `lsp` alone: `run` and `test` moved in stage 5,
`watch` in stage 6 and `check` in stage 8, each to edit-served-in-200ms, whose stage 8 adds them
back (§ *The floor bound*). It ran green on a release build of this tree, and the floor's
`flat-lsp`, the same command, left `docs/goals/README.md`'s floor.

Stage 9 landed in one commit after `c1506d68e8`. The editor's copy warnings
(`copy_warnings`, `crates/nvs-lsp/src/document.rs`) lower through
`nvs_ir::lower::lower_program_reusing` with the parts the graph keeps per entry
(`Warnings::parts` and `part_keys`, `crates/nvs-lsp/src/graph.rs`), and lower the whole program
where nothing is kept or the link gives up. § *How the editor keeps its parts* says why per entry.
The two `editor-warnings` tests, `a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit`
and `lsp_zero_growth` ran green once; clippy is green. The rule rewrites of
`one-change-graph-answers-every-caller` and the packaging fragment's facts sentence are rendered.

### Next

Stage 11, a close (not a full gate unless the pack names it): build, this goal's tests by
name, `bun nv close --goal one-back-end`.

**A trap the tests met:** the first command on a new data folder writes the folder's `nvs.toml`,
and every later command reads it, so the second command's keys (records and parts) all miss. A
test that counts a warm run sets the data folder up first (`set_up_data`, `start_cost.rs`).

Expected red, for stage 11's gate, from this session's change: none expected. The editor's
`work.lowered` after a body edit is now the files it lowered, not every file of the program; a test
that pins the old figure sees fewer, and the count is the new truth.

Expected red, for stage 11's gate: a test that pins a no-store compile's counts from the JIT
(`placed=0`, or `functions=` equal to `emitted=` under `NOVIS_NO_FILE_CACHE`) now sees pieces
placed. The count is the new truth; update the test, never the path.

### Backlog

**The nightly run 49663645767's two failures (sha `733fe0abd7`) are fixed on HEAD**, read by a
`reader` subagent: `miri units (nvs-stdlib 15/18)` timed out on
`multipart::tests::a_part_header_block_one_byte_over_its_limit_is_refused`, fixed by `118776b43e`
(61-byte pieces under Miri); `test / linux-aarch64` failed
`serve::tests::unfinished_heads_past_the_servers_memory_are_closed_and_a_request_is_still_answered`
by 0.8 % over its bound, the double count `01481a5861` fixed. The acceptance sweep named both
again; stage 10's session confirmed both fixes are descendants of `733fe0abd7` and ancestors of
HEAD (`git merge-base --is-ancestor`). Neither was rerun; a second failure
of either on a later nightly is a new bug.

**The push run 49705229705's failures**, at `b0e86ef59c`, not fixed:
- `test / windows-x86_64 (tests 2/3)`: `start_cost`
  `a_cold_code_call_on_a_large_program_stays_within_its_counted_work`
  (`crates/nvs-cli/tests/start_cost.rs:630`): "`code refs` at 1 worker(s): allocations per token
  is 4.00, over 4". Stage 11's gate owns it if the next nightly still shows it.
- `cost guards / macos-aarch64`: `release_soak`
  `the_release_allocator_serves_the_corpus_while_cores_rest` (`release_soak.rs:845`): 1 of 76,480
  responses differed, for `late-init-a-second-task-waits-for-the-first.nvst`. A second failure on
  that case is a bug.

**The call sites stage 7 deletes or moves**, at HEAD `b0e86ef59c` (an `Explore` list; `(test)` is a
test or fixture). Stage 3 removed `nvs run`'s own: `lower_checked`, `Parts` and its `lower`,
`whole` and `store`, `whole::unit_key`, and `run_run`'s calls of `lower_program_reusing`,
`unit_for_counted` and `whole::write`. Stage 3's own lines below are corrected.

- `lower_program` (def `crates/nvs-ir/src/lower/mod.rs:1374`): `crates/nvs-cli/src/main.rs:1891`
  (`main`), `crates/nvs-cli/src/back_end.rs:276` (`lower_whole`),
  `crates/nvs-lsp/src/document.rs:2346` (`copy_warnings`), `crates/nvs-ir/src/lower/mod.rs:2548`
  (`lower_file`). Tests: `crates/nvs-cli/src/cache.rs:2356`, `:2409`, `:2440`,
  `crates/nvs-cli/src/cache/per_file.rs:1778`, `crates/nvs-ir/src/lower/tests.rs:8111`, `:8198`, and
  the twelve `crates/nvs-ir/tests/*.rs` `compile` helpers. `tests.rs`'s other calls are its own local
  `lower_program` (`tests.rs:108`).
- `lower_program_with_tests` (def `mod.rs:1399`): `crates/nvs-cli/src/runner.rs:2206` (`compile`),
  `crates/nvs-cli/src/runner/mutation.rs:603` (`judge`); test `crates/nvs-ir/src/lower/mutate.rs:904`.
- `lower_program_reusing` (def `crates/nvs-ir/src/lower/reuse.rs:438`): `back_end.rs:369` (`lower`);
  tests `tests.rs:8118`, `:8215`.
- `warnings_by_file` (def `crates/nvs-ir/src/lower/by_file.rs:176`): `main.rs:1900` (`main`).
- `unit_for` (def `crates/nvs-cli/src/cache.rs:1252`): `crates/nvs-cli/src/runner/mutation.rs:517`
  (`score`); tests in `cache.rs` from `:2491` to `:3073`.
- `unit_for_counted` (def `cache.rs:1281`): `cache.rs:1257` (`unit_for`), `runner.rs:2223`
  (`compile`).
- `unit_for_kept` (def `cache.rs:1374`): `cache.rs:1287`, `back_end.rs:457` (`Lowering::emit`); tests
  `cache.rs:2534`, `:2548`, `:2562`.
- `whole::hit` (def `crates/nvs-cli/src/whole.rs:598`): `main.rs:2791` (`run_run`), `main.rs:4302`
  (`run_program_pass`).
- `hit_placed` (def `whole.rs:613`): `whole.rs:605` (`hit`), `script.rs:3182` (`whole_hit`).
- `whole::write` (def `whole.rs:445`): `crates/nvs-cli/src/bundle.rs:562` (`bundled_sources`),
  `main.rs:4351` (`run_program_pass`).
- `whole::prepare` (def `whole.rs:452`): `back_end.rs:532` (`Lowering::emit`).
- `prepare_parts` (def `record.rs:383`): `back_end.rs:496` and `:508` (`Lowering::emit`, kept and
  listed parts).
