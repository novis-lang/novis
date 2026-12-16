---
looper: 1
title: A one-file edit is served within 200 ms
summary: "Reached when a one-file edit of a 16-copy program in development mode, a comment edit included, is served within 200 ms of the save on Linux, with the watcher alone and with an `nvs reload` on save; every reload step's work is the same at 1 and 16 copies under `nvs serve`, `nvs test --watch` and the editor; a reload joins a compile of the disk it sees; and the first request after the idle unload is served within 400 ms by a load that reads what the next edit needs from the store and keeps nothing across the idle."
context: [crates/nvs-cli/src/script.rs, docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md]
stages:
  - id: 1
    title: "every reload step is counted and timed at 1 and 16 copies, and serve-mem times a save to the request that runs it"
    status: done
    context: [tools/nv/cmd/serve-mem.ts, crates/nvs-cli/src/phases.rs, crates/nvs-diagnostics/src/work.rs, crates/nvs-cli/src/reload.rs, docs/rules/testing/perf-two-mechanisms.md, docs/rules/programs/less-work-is-taken.md]
  - id: 2
    title: "a reload joins a compile of the disk it sees, a round stats each file once after the compile, and the reply comes at the swap"
    status: done
    context: [crates/nvs-cli/src/reload_endpoint.rs, docs/rules/config/a-reload-command-checks-now-and-waits.md, crates/nvs-cli/tests/reload_command.rs, crates/nvs-cli/tests/incremental_reload.rs]
  - id: 3
    title: "a comment edit lowers its own file and emits only the function that holds it"
    status: open
    context: [crates/nvs-ir/src/ir.rs, crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/source.rs, crates/nvs-cli/src/cache/per_file/record.rs, docs/rules/errors/a-record-names-where-it-was-produced.md, crates/nvs-cli/tests/incremental_reload.rs]
  - id: 4
    title: "the front end's whole-program steps run per changed file"
    status: open
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file/record.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-lsp/src/file_key.rs, docs/rules/ide/one-change-graph-answers-every-caller.md]
  - id: 5
    title: "layouts, descriptors, declarations and the lowering's reuse are folds per changed file"
    status: open
    context: [crates/nvs-codegen/src/lib.rs, crates/nvs-ir/src/lower/reuse.rs, crates/nvs-ir/src/lower/mod.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md]
  - id: 6
    title: "placement shares every reused piece and updates its maps and call table per changed file"
    status: open
    context: [crates/nvs-cli/src/cache/per_file.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md]
  - id: 7
    title: "the load after the idle unload reads what the next edit needs from the store, once"
    status: open
    context: [crates/nvs-cli/src/whole.rs, crates/nvs-cli/src/cache/per_file/record.rs, crates/nvs-cli/src/cache/per_file.rs, docs/rules/programs/memory-comes-back-to-its-baseline.md, docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md, crates/nvs-cli/tests/cold_memory.rs]
  - id: 8
    title: "the flat bounds join the floor, and the wall checks hold at 16 copies on Linux"
    status: open
    context: [tools/nv/cmd/serve-mem.ts, docs/rules/testing/perf-two-mechanisms.md, crates/nvs-cli/tests/incremental_reload.rs, benches/scaling/compiler/reload.nvs]
  - id: 9
    title: "the website says a reload in development is faster"
    status: open
    context: [website/src/content/docs/guides/production/deploy.mdx, website/src/data/changes.json, docs/examples/tools/server/nvs-reload/about.md, docs/agent/prose.md]
  - id: 10
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: join
    stage: 2
    name: "a reload joins a compile of the disk it sees, stops one of a disk that moved since, and replies at the swap once the save is served"
    run: [cargo, test, --test, reload_command]
    tests: [a_reload_joins_a_compile_of_the_disk_it_sees, a_reload_stops_a_compile_of_a_disk_that_moved_since, a_reload_right_after_a_save_replies_once_the_save_is_served, a_reload_replies_before_the_store_is_written]
    timeout: 1800
  - id: stats
    stage: 2
    name: "a watched edit stats each loaded file and listed directory once, after the compile, and that compare still finds a write the watcher missed"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_watched_edit_stats_each_loaded_file_and_listed_directory_once, a_write_the_watcher_missed_is_found_by_the_compare_before_the_swap]
    timeout: 1800
  - id: comment
    stage: 3
    name: "a comment edit lowers one file and emits one function, and a record still names the line its statement is on now"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_comment_edit_lowers_only_its_own_file, a_comment_edit_emits_only_the_function_that_holds_it, a_record_after_a_comment_edit_names_the_line_it_is_on_now, every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit]
    timeout: 1800
  - id: flat-test
    stage: 3
    name: "nvs run, nvs test and nvs check after a one-file body or comment edit do the same work at 1 and 16 copies"
    run: [bun, nv, work-matrix, --copies, "1,16", --max-flat, "run,test,check"]
    timeout: 3600
  - id: flat-watch
    stage: 4
    name: "a watched pass after a one-file body or comment edit does the same work at 1 and 16 copies"
    run: [bun, nv, work-matrix, --copies, "1,16", --max-flat, watch]
    timeout: 3600
  - id: front
    stage: 4
    name: "a body edit resolves no entry, reads no grants, checks no package, hashes only its own file and builds only its own file's surfaces"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_resolves_no_entry_and_checks_no_package, a_body_edit_hashes_only_the_file_it_changed, a_body_edit_builds_the_surfaces_of_its_own_file_alone]
    timeout: 1800
  - id: back
    stage: 5
    name: "a body edit rebuilds no class layout, declares only what it emits and their callees, and clones no reused lowered part"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_rebuilds_no_class_layout, a_body_edit_declares_only_the_functions_it_emits_and_their_callees, a_body_edit_clones_no_reused_lowered_part]
    timeout: 1800
  - id: placed
    stage: 6
    name: "a body edit copies no reused piece and rebuilds only its own file's name maps and call-table rows"
    run: [cargo, test, --test, incremental_reload]
    tests: [a_body_edit_copies_no_reused_piece, a_body_edit_rebuilds_only_its_own_files_maps_and_call_table_rows]
    timeout: 1800
  - id: warm
    stage: 7
    name: "after the idle unload, the first check reads no file, the first edit reads each stored part at most once, and the heap at rest is still the baseline"
    run: [cargo, test, --test, cold_memory]
    tests: [the_first_check_after_an_unload_reads_no_file, the_first_edit_after_an_unload_reads_each_stored_part_at_most_once, after_the_long_idle_the_live_heap_is_back_at_the_baseline]
    timeout: 1800
  - id: flat-serve
    stage: 8
    name: "under nvs serve, a one-file body or comment edit does the same work at 1 and 16 copies"
    run: [bun, nv, work-matrix, --copies, "1,16", --max-flat, serve]
    timeout: 3600
    floor: true
    from: work-matrix
  - id: served-watched
    stage: 8
    name: "on Linux, a one-file edit of a 16-copy program in development is served within 200 ms of the save, with the watcher alone"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --edit, comment, --served, "10", --max-served, "200", --linux]
    timeout: 3600
  - id: served-reloaded
    stage: 8
    name: "on Linux, the same edit is served within 200 ms of the save when an editor runs nvs reload on save"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --edit, comment, --served, "10", --reload-on-save, --max-served, "200", --linux]
    timeout: 3600
  - id: first-after-idle
    stage: 8
    name: "on Linux, the first request after the idle unload of a 16-copy program is served within 400 ms"
    run: [bun, nv, serve-mem, --copies, "16", --mode, development, --after-idle, "3", --max-first, "400", --linux]
    timeout: 3600
  - id: rules
    stage: 8
    name: "every rule citation resolves after the rewrites"
    run: [bun, nv, rules, --check]
    timeout: 600
  - id: proofs
    stage: 9
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, edit-served-in-200ms]
    timeout: 1800
  - id: close
    stage: 10
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, edit-served-in-200ms]
    timeout: 900
---

# A one-file edit is served within 200 ms

## Why

A developer saves one file and wants the next request to run it. On 2026-12-15, `bun nv serve-mem
--copies 16 --mode development --reloads 6 --edit body` (about 1,360 files) took a median 2.1 s per
`nvs reload` after one method-body edit on Windows (3.1 s for the first), and 5.4 s under `--linux`
(WSL). On Linux about 4.2 s of each round was CPU on the revalidate thread and 1.4 s on the reload
thread: work on one thread, not I/O. The record still said one file checked and one function
emitted, so the cost is in the steps the record does not count.

A read of the code (not timed) found those steps. Each runs over the whole program on every
incremental compile: `resolve_entry`, `Grants::read` and `package::check`; every file hashed about
three times; four `stat` passes; `Surfaces::new`; a clone of every lowered part in `Reusable::reuse`
and `link`; `declare_all` and `Descriptors::with`; every piece cloned with its code, the string maps
and the call table rebuilt in `place_files`, and `Kept::of`; the store writes and `rewatch` inside
the `nvs reload` reply. A comment edit emits every function below it, because a backtrace line is a
literal in the IR digest, and a comment edit was seen to lower many files, which nothing explains
yet. `nvs reload` raises `wanted`, so an editor's reload-on-save stops the watcher's compile of the
same disk and compiles again. After the idle unload, the warm load keeps no stamps and no lowering,
so the first check reads every file and the first edit reads every stored lowered part.

This goal is the last of four. `work-matrix` counts every command's work, `one-back-end` leaves one
back-end driver that `nvs run`, `nvs serve`, `nvs test` and `nvs test --watch` share, and
`one-key-set` gives them one set of keys. This goal makes that one pipeline fast, so each speedup
reaches `nvs run`, `nvs test --watch` and the editor, not only the server.

## Standing decisions

Each decision is the user's call (marked) or follows from one under the priority ordering. None is
reopened.

**Acceptance (the user's call).** Counts prove each step, and a wall check proves the sum. The 200 ms
wall check is the goal's acceptance only, never a floor check: a clock is not a regression guard
(`rule:testing/perf-two-mechanisms`). The counts join the floor.

**Gate on the goals before it.** No stage starts until `docs/goals/work-matrix.md`,
`docs/goals/one-back-end.md` and `docs/goals/one-key-set.md` are gone (a reached goal's file is
deleted), the chain in `docs/goals/README.md` starts at this goal, and what they land exists: the tool
`bun nv work-matrix` (`tools/nv/cmd/work-matrix.ts`) with its `steps:` line
(`crates/nvs-cli/src/steps.rs`), the one driver `crates/nvs-cli/src/back_end.rs`, and the floor checks
`flat-commands` and `order`. Every anchor below was read before those goals ran, so a
session re-finds each with `bun nv peek --locate <symbol>` before it edits; the symbol names are the
anchors that hold. Where one-back-end merged a function into the one driver, the item applies to the
merged function.

**Measure first (the user's rule).** Every work item is counted at 1 and 16 copies with work-matrix's
tool and the debug phase breakdown (`crates/nvs-cli/src/phases.rs`), and timed with work-matrix's
`steps:` line (`NOVIS_STEP_TIMES`), before its code changes. Stage 1 does this for all of them at once. An item whose count is already flat and whose time
is under 5 ms of a 16-copy round is dropped, and stage 1 says so in § *Handoff*. A count is the proof
that an item landed (`rule:programs/less-work-is-taken`); a timing only finds the item.

**What "flat" means** is work-matrix's `--max-flat` bound, unchanged: a long-lived process's `body`
and `comment` rows keep every column equal at 1 and 16 copies, except `stat`, which is at most one
per loaded file and per listed directory (the compare before the swap, which keeps a deploy atomic).
The `restart` and `unload` rows are not judged by it: the load reads and hashes every file the
manifest names (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`: a hit never trusts a
size or a modification time), and the `first-after-idle` wall check bounds that load.

**The floor checks, as work-matrix named them.** work-matrix assigns this goal `flat-serve`,
`bun nv work-matrix --copies 1,16 --max-flat serve`, and it joins the floor with `floor: true` and
`from: work-matrix` in stage 8, the stage whose code makes it green. `nvs test --watch` and the editor
are already in the floor through one-back-end's `flat-commands`
(`--max-flat run,check,test,watch,lsp`), so every speedup of this goal must keep that check green, and
this goal adds no second check for them. If one-back-end's handoff moved `watch` or `lsp` out of
`flat-commands` for a column this goal owns, the stage that makes the row flat adds it back to that
check's list. If work-matrix landed a flag under another spelling, stage 8 rewrites this check's `run`
to it and keeps the bound (`docs/agent/loop-authoring.md` § 3).

**New counts join the line where they turn flat.** A step this goal's tests count and no existing kind
counts (a hash, an entry resolve, a package check, a surfaces build, a class layout, a declaration, a
cloned part) becomes a new kind of the one counter, `nvs_diagnostics::work`, printed after the
existing kinds. It joins the `compile:` line and the server's records, and so work-matrix's columns,
in the stage whose code makes it flat. A floor check then never turns red because a column appeared.
Stage 1 measures these steps with the debug phase breakdown and the `steps:` line, and adds no counter.

**The wall check (the user's call: 200 ms, 16 copies, Linux).** "Served" is the save to the first
request that runs the new code. `bun nv serve-mem` gains it in stage 1:

- `--edit comment` adds one comment line inside the method the ready path runs, above the line that
  gives the answer, and changes that answer. So every function below the comment moves by one line,
  and the response shows when the edit is served. work-matrix's `comment` edit changes no answer, so
  this is a second edit, not a copy; it reuses that tool's tree writer and anchor style.
- `--served <n>` makes n rounds after one warm round. A round writes the file, takes the time when the
  write's close returns, and sends requests back to back on one keep-alive connection until a response
  shows the edit. It prints each round and the median.
- `--reload-on-save` also runs `nvs reload` right after the write, as an editor's on-save hook does,
  and prints when its reply came.
- `--max-served <ms>` exits 1 when the median is above it. The median is judged because one slow round
  on a loaded machine is noise, not a change of kind. The maximum is printed.
- `--after-idle <n>` makes n rounds of: move the idle clock past the long idle with the probe line
  `idle 1` (`rule:config/a-reload-command-checks-now-and-waits`), wait for the `program unloaded`
  record, then time one request. `--max-first <ms>` exits 1 when the median is above it.
- Noise follows `rule:testing/perf-two-mechanisms`: each attempt sits between two yardstick readings
  and is labelled `noisy` or `steady`. A figure past its bound is measured again, up to three
  attempts, and only the last is judged. The tool builds the release binary itself, as it does today.

**Windows is a reported figure, not a target** (the user named Linux). Linux is where servers run, and
a Windows wall time moves with the file system's filter drivers more than with Novis's work. The counts
are the same on every platform, so a step this goal removes is removed on Windows too. Stage 8 runs the
two `--served` checks without `--linux` and records the medians in the rule as a note beside the Linux
figure, never as a bound. Fallback: if the Windows median is more than twice the Linux one, the stage
names its largest step in the note, so a later goal can take it.

**A reload joins a matching compile (the user's call).** `nvs reload` takes its own look at the disk
(one `stat` per loaded file and listed directory, because a watcher can drop events). Where a compile
of that program is in flight and the files it read match that look, the reload waits for that compile
and its compare, and replies from it. Where the disk differs, it stops that compile (`want_for` on the
path) and starts its own. It never raises the global `wanted` for that. The compare before the swap
stays as it is. This rewrites the sentence "every `nvs reload` that arrives raises it" in
`rule:config/an-edit-reaches-the-next-request-without-a-restart` and the paragraph "A reload during a
check stops it" in `rule:config/a-reload-command-checks-now-and-waits`. The Declined bullet "Letting
the running compile finish and throwing it away" gains its limit: a compile of the disk the caller
sees is never thrown away, so nothing is paid twice. The reply's guarantee stays: it comes from a
compare that began after the reload arrived. Fallback: if the flight cannot record what it read before
its compare, the reload joins only a compile whose compare has not begun, and that compare is its look.

**Four `stat` passes become one per round.** Today a round runs `revalidate_trace`, `unsettled`,
`looks` and `moved`. A round that a watcher event or a joined reload starts takes one `stat` per
loaded file and per listed directory, after the compile: the compare before the swap. A write that
event missed is found there, and that program is compiled again in the same round, so the watcher is
never trusted alone. A timed pass with no event keeps one finding pass before its compile, since
nothing else names what moved. A reload adds its own look (above). The rule's sentence "That compare
is what keeps a deploy atomic, so it stays" stays true.

The evented pass narrows under `validate = "hash"` too (stage 2's decision). The event, not a
stamp, decides what is left out before the compile, and under `hash` the compare after it reads
every file, so a coarse clock still cannot serve stale code. The narrowing covers only the trace
the last check confirmed: another trace kept for the same entry content, a retake after a missed
write, and a path with a digest and no stamp are checked whole. The event carries the paths as the
traces spell them, beside each watched key, so the round resolves no path. Cost: one more path per
watched file in the watcher's filter.

**The reply comes at the swap.** This goal's own decision: the store writes and `rewatch` sit inside
the `nvs reload` reply today, and a caller waits only for the new code to serve. The rule's "The store
is written after the swap" already says a failed write costs only reuse, so moving the writes past the
reply changes no result. Fallback: if a test shows a caller that reads the store right after the reply,
the reply waits for the writes again and the stage records why. `revalidate_now` replies once each
program it checked has swapped or failed. `store_after_swap` and `rewatch` run after the reply, on the compile pool. A store write that
fails still costs only reuse at the next start. `rewatch` replaces the watch set only when the set of
watched directories moved, which a body or comment edit never does. Cost: a file saved in a directory
the swap newly reached, in the moment before `rewatch` ends, waits for the next timed pass or reload.

**A comment edit emits one function.** This is this goal's own decision, not one of the user's calls:
the user's acceptance is a comment edit served within 200 ms, and today that edit emits every function
below it. A site's line is stored relative to its function's first line.
The function's first line goes into a per-file line table outside the code: one `u32` per function,
filled at placement, beside the file's mapping. On a host with no loader, where one-back-end keeps
`nvs_codegen::compile` as the whole code generator, that compile fills the table. So a line shift above a function leaves its code and
its key as they were. Every reader of a site's line, the record's envelope, `Throwable`'s `location`,
the backtrace, coverage and the debugger, reads the first line plus the relative line, so each still
names the line the statement is on now. This rewrites "filled by the producer from a constant the
compiler already knows" in `rule:errors/a-record-names-where-it-was-produced`: the file and member
stay constants, and the line is a constant plus one table read. Cost: one `u32` per function per
placed file, in every mode, production included, since the table lives beside the file's code and is
freed with it; and one load and one add at the call that produces a record, on no other path. Fallback:
if the code cannot reach its file's table without a relocation that names the line, the function's
first line moves into the key's recorded reads instead, so a line shift re-places the function but
never emits it again.

How the line table is built (stage 3's own decision, under *Latency* and *Simplicity*):

- **The base line is the line of the function's first site**, `SitePart::first_line`, and a site
  keeps a signed `offset` from it. The frame has no declaration position, and any line that moves
  with the function works. A statement lowered after a later one, such as a loop condition, gets a
  negative offset. Landed in this stage's first slice.
- **The table is the program version's call table.** Each function gets a slot
  `nvs_slot_line_<function>`, whose word is its base line. The placer fills it, beside the function
  slots it fills already, so no second table and no second relocation kind exist. Code reaches it
  the way it reaches a function slot: the table from the context, and the slot's offset as a
  relocation that names the slot, never the line.
- **The site blob carries the slot's offset and the line offset.** A data relocation against the
  slot writes the offset into the blob. Each reader of a blob (`nvs_runtime::source`'s callers in
  `throwable.rs`, `revoke.rs`, `owned.rs` and `nvs-stdlib`'s `log`, `debug`, `metrics` and
  `reflect`) takes the context and adds the word. A backtrace frame's label carries the label, the
  file, the slot and the offset, and `nvs_trace_push` writes the line.
- **Code with no call table bakes the absolute line**, as today. That is `nvs_codegen::compile`'s
  direct calls, production's mode, where no code is reused, so it pays nothing for this. The cost
  is one 8-byte slot per function in a server under `incremental` and in `nvs test --watch`, freed
  with the version, in place of one `u32` per function in every mode.
- **`SitePart::first_line` leaves the IR digest in the same slice** that makes codegen emit the
  relative form, and not before: until then the code bakes the absolute line, and the digest must
  cover it. A stub carries its functions' base lines, so the placer has them for a file not lowered
  this round. That changes the stored part's format.

**Why a comment edit lowered many files is found, then fixed at the cause.** Stage 3 first names the
read that moved for each file a comment edit lowered (the debug phase breakdown and the lowering
query's recorded reads). The likely cause is a row or a summary that carries an absolute position,
such as a span in a signature row, so the edited file's readers see a moved read. The fix keeps
positions out of what the lowering reads, never a wider cutoff by hand
(`rule:ide/one-change-graph-answers-every-caller`).

**Whole-program steps become per-file folds or structures updated per changed file.**

- `resolve_entry`, `Grants::read` and `package::check` keep their result per program and run again
  only when a `require`, an autoload probe, a listed directory or a `package.toml` moved.
- Each file is hashed once per round. `unit_digests`, `program_source` and `lowering_keys` take the
  digest the read already made.
- `Surfaces::new` is kept per program and updated for the files whose rows moved.
- Class layouts and descriptors are folds of per-file parts, as the reload rule already says of
  descriptors. `declare_all` declares only the functions the round emits and their callees.
- `Reusable::reuse` and `link` share the reused parts (`Arc`) and clone none. No piece is cloned with
  its code: placement shares it.
- `place_files`' string maps and the call table are kept per program and updated for the changed files.
  `Kept::of` is updated in place for those files.

Production (`incremental` false) keeps its direct calls and frees every kept result when a compile
ends, so none of these is kept there. Each item changes one-back-end's driver
(`crates/nvs-cli/src/back_end.rs`) or the code it calls, never a command's own copy, so the server,
`nvs run`, `nvs test` and `nvs test --watch` all take the speedup.

**What each kept structure spends** (memory is last in the priority ordering, and is said). All of it
is per program and kept only where one-back-end's driver keeps (its `keep` setting: a server under
`incremental`, and `nvs test --watch`), plus the editor's surfaces in its graph. It is freed at the
long idle, when a watch ends and when `incremental` is false, and never grows with edits. The one
exception is the per-file line table, which lives with the code in
every mode and is freed with it. The stage that lands each one measures its bytes at 16 copies and writes them
into the reload rule's *Memory* bullet:

| Kept per program | Shape |
|---|---|
| the entry's resolution, grants and package result | one path per loaded file, and one grant table |
| the surfaces | one row per member and class, as `nvs check` builds once |
| per-file layout and descriptor parts | one part per class, replacing the copy built per round |
| the name maps and call table per file | one entry per function, both already built per round |
| the shared reused parts and pieces | less than today, which holds a clone of each |
| the per-file line table | one `u32` per function |

`bun nv serve-mem --copies 16 --mode development --reloads 20 --warm 5 --max-growth 1` stays green
after each stage that keeps something new.

**The load after the idle unload (the user's call).** The idle unload stays, and nothing survives the
long idle (`rule:programs/memory-comes-back-to-its-baseline`, lines 113-119, stays true). The load
reads from the store what the next edit needs, so the next edit does not read it again:

- **Stamps.** The hit reads and hashes every file it names, as it must. It takes each file's stamp on
  the open handle before the read, so the trace it builds has stamps, and the first check compares
  stamps and reads no file. A stamp taken before the read can only be older than the bytes, so a write
  in between moves the stamp and is read at the next check, never missed. The stored digests decide the
  hit, as now.
- **Lowered parts.** The first edit after the load reads each stored part it reuses at most once,
  on the compile pool, never on the first request's path. Where the load view already holds what
  `Reusable` needs, it reads none.
- **Target (the user's figure):** the first request after the idle unload of a 16-copy program is
  served within 400 ms on Linux. Fallback if the hit's read and hash of every file alone is above it:
  that cost is the rule's, and stage 7 records it and takes every other step out of the request.

The `a-warm-hit-skips-codegen-not-the-front-end` rule gains one sentence on the stamps a server's hit
takes; its "never trusts a size or a modification time" stays.

**Rules each stage rewrites, in the stage that lands the change**, each mirrored with `bun nv rules
--render` in the same commit:

- Stage 2: `rule:config/an-edit-reaches-the-next-request-without-a-restart` (the `wanted` paragraph,
  "One cost still grows with the program", "The store is written after the swap", and the Declined
  bullet above), and `rule:config/a-reload-command-checks-now-and-waits` (the reply at the swap, the
  joined compile, and its title in `data/rules/config/a-reload-command-checks-now-and-waits.json`).
- Stage 3: `rule:errors/a-record-names-where-it-was-produced` and the reload rule's "A body edit checks
  one file" paragraph, which gains the comment edit.
- Stages 4 to 6: the reload rule's *Memory* bullet, one row per kept structure, and
  `rule:ide/one-change-graph-answers-every-caller` where the surfaces are kept.
- Stage 7: `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` (the stamps) and
  `rule:programs/memory-comes-back-to-its-baseline` (what the load reads).
- Stage 8: the reload rule records the 200 ms and 400 ms figures, Linux and Windows, as notes.

**Rules this goal never reverses:** kept code stays keyed by each function's key; `nvs serve` and
`nvs test --watch` keep every file's tree and output; `nvs check` and `nvs serve` never read the index
file; with `incremental` false the graph is freed when a compile ends; the Declined "A key per body",
"Check outputs with their ids on disk", "A lowering key over only the rows a file's lowering reads,
for now", "Compiling a function on its first call", "Compiling every entry and job program at the
start", "Checking every file on the request path" and "Lowering the whole program when any file
moved". Nothing is added to a request's path, and no counter goes on one for a test.

**Lanes.** Every stage runs in order on `main`, and none runs as a side goal: the four goals of this
family all edit `main.rs`, `script.rs`, `whole.rs`, `manifest.rs`, `cache/per_file*.rs` and
`document.rs`. Stages 5 and 6 share no file, but stage 6's placement reads what stage 5's folds give.

## Stages

### 1. every reload step is counted and timed at 1 and 16 copies, and serve-mem times a save to the request that runs it

**Does:** the tool options of § *The wall check*, then one table: for each work item of § *Why*, its
count at 1 and 16 copies under `nvs serve`, `nvs test --watch` and the editor, and its time in a
16-copy round on Linux and Windows. Nothing in the server changes.

**Split:** none. The measuring runs are long but read little.

- [x] Gate: § *Gate on the goals before it* holds, and the chain starts at this goal
  (`docs/goals/README.md:3`). Each anchor below is found again with `bun nv peek
  --locate` before it is used.
- [x] `tools/nv/cmd/serve-mem.ts:1` and `:1193`: `--edit comment`, `--served`, `--reload-on-save`,
  `--max-served`, `--after-idle` and `--max-first` per § *The wall check*, with the yardstick and the
  three attempts of `rule:testing/perf-two-mechanisms`. Its header comment says what each does.
- [x] `crates/nvs-cli/src/phases.rs:1` and `crates/nvs-cli/src/reload.rs:1232`: where the debug phase
  breakdown has no phase for a reload step (`stat` passes, resolve, grants, package check, hashing,
  surfaces, layouts, declare, reuse, link, placement, store writes, rewatch), add it to the existing
  phases, debug build only, and to work-matrix's `steps:` line (`crates/nvs-cli/src/steps.rs`). No
  kind is added to `nvs_diagnostics::work` here (§ *New counts join the line where they turn flat*).
- [x] Counts: work-matrix's tool at 1 and 16 copies, for a body edit and a comment edit, under
  `nvs serve`, `nvs test --watch` and the editor. Each count that grows with copies is a row.
- [x] Times: `bun nv serve-mem --copies 16 --mode development --edit comment --served 10` with and
  without `--reload-on-save`, on Linux (`--linux`) and Windows, and `--after-idle 3`, with each
  step's share of a round from a profile of the release server in WSL (`perf record -g` where WSL has
  `perf`; otherwise the per-thread CPU seconds serve-mem prints and a scratch timing build under
  `.agent-tmp/`, deleted after). `rule:programs/less-work-is-taken`.
- [x] § *Handoff* `### State` holds the table: item, count at 1 and 16 copies, time at 16 copies on
  each platform, and the stage that takes it. An item flat and under 5 ms is dropped there. The
  tables are in § *Measured* below, since `### State` takes 20 lines.

**Measured.** The wall checks, 16 copies, one attempt each. Linux is `--linux --steps`, Windows
without it:

| check | Linux median / max | Windows median / max |
|---|---|---|
| `--edit comment --served 10`, the watcher alone | 1299 / 2138 ms, steady | 2141 / 2628 ms, noisy |
| the same with `--reload-on-save` | 2461 / 4037 ms, steady | 6678 / 12004 ms, steady |
| `--after-idle 3` | 861 / 1763 ms, noisy | 1239 / 1392 ms, noisy |

Every work item. Counts are work-matrix's, `1 / 16` copies, on Windows (`--only serve,watch,lsp`).
Linux is the median step of a `--served` round with the watcher alone. Windows is the release
server's `serve comment at 16` line of `work-matrix --steps`. A time in ms.

| item | count, 1 / 16 | Linux | Windows | stage |
|---|---|---|---|---|
| four `stat` passes | `stat`: serve body 225 / 2685, comment 267 / 2727; watch body 92 / 1322 | 15.1 (`round: stat`) | - | 2 |
| a reload stops the watcher's compile and compiles again | 2 compiles per round with `--reload-on-save` (22 `steps:` lines in 11 rounds) | 2461 against 1299 | 6678 against 2141 | 2 |
| store writes inside the reply | `store_writes`: serve body 86 / 1286, watch body 91 / 1291 | 15.6 (`after`) | - | 2; the count follows the lowering, stage 3 and 5 |
| `rewatch` inside the reply | not counted | 11.7 | - | 2 |
| a round's compile that no step times | - | about 300 (`compile` 1261, the steps about 950) | - | 2 times it first |
| a comment edit emits below it | `emitted`: comment 19 / 19, body 1 / 1 | `codegen` 177 | 1354 | 3 |
| every file lowered | `lowered`: serve body and comment 81 / 1281, watch body 87 / 1287 | `lower` 50 | 719 | 3 finds why, 5 the reuse |
| the watched pass reads and parses every file | watch body: `parsed` 88 / 1288, `read` 86 / 1286; serve 1 / 1 | `front` 300 | 498 | 4 |
| `resolve_entry` | not counted | 105.5 | 224 | 4 |
| `Grants::read`, `package::check` | not counted | 0.0, 0.3 | 0.3, 0.7 | 4, only for the `front` test |
| hashing | not counted | 25.4 | 60.1 | 4 |
| `Surfaces::new`, inside `check` | `checked` 1 / 1 | `check` 89.3 | 112 | 4 |
| class layouts | not counted | 13.3 | 15.3 | 5 |
| `declare_all`, `Reusable::reuse`, `link` | inside `codegen` and `lower`; `reused` body 684 / 10839 | - | - | 5 |
| `place_files`' maps and call table | `placed` 1 / 1 | `place` 191.7 | 169 | 6 |
| `Kept::of` | not counted | 1.0 | 0.9 | dropped: under 5 ms |
| the load after the idle unload | unload: `store_reads` 73 / 1093, `placed` 70 / 1090, `stat` 10 / 25 | `place` 285, `kept` 6.9, `stat` 16.9 | `place` 514, `kept` 29.5 | 7 |

The editor's rows are flat (`lsp` body and comment: 2 / 2 parsed and checked, nothing read).
work-matrix has no `watch comment` scenario, so the watched comment edit has no row. Medians of
each step do not add up to a round's median, so the 300 ms is an estimate. The profile the stage
named was not taken: the step times name every step but that one.

### 2. a reload joins a compile of the disk it sees, a round stats each file once after the compile, and the reply comes at the swap

**Does:** § *A reload joins a matching compile*, § *Four `stat` passes become one per round* and
§ *The reply comes at the swap*.

**Split:** none. Every item is in `script.rs` or the endpoint.

- [x] `crates/nvs-cli/src/reload_endpoint.rs:328`: the reload no longer calls `want()`. It takes its
  look and asks the compiler to join or stop each program's flight.
  `rule:config/a-reload-command-checks-now-and-waits`.
  - [x] the endpoint calls `Rounds::shared(stop, run)`; `stop` is `Compiler::stop_moved`, called
    only by a reload that arrives while another reload's check runs
  - [x] `Rounds`' unit test counts the three looks and still two checks
- [x] `crates/nvs-cli/src/script.rs:2267` (`revalidate_now`) and `:1417` (`want_for`): a flight
  records what it read; a reload whose look matches waits for it and its compare, and one whose look
  differs stops it with `want_for` and compiles. `:1402` (`want`) keeps its other callers.
  - [x] a flight's key is what it read: `want_for(path, keep)` stops only the flights of `path`
    whose key differs from the look's, and `take` joins one whose key matches
  - [x] `revalidate` and `revalidate_now` call it with their look's key; `want()` had no other
    caller and is gone (the watcher's hit still raises `wanted` itself, item 3 below)
- [x] `crates/nvs-cli/src/script.rs:2714` (`revalidate_trace`), `:2625` (`unsettled`), `:3649`
  (`looks`) and `:2782` (`moved`): one `stat` per loaded file and listed directory per round, after
  the compile; a timed pass with no event keeps its finding pass. `:2203` (`revalidate`) and the
  watcher's hit (`:3849`) start a round from the event's paths.
  - [x] after the compile: a background compile's `looks` takes no stamp, and `moved` takes them
    in its one `stat` per file (`bcb16a4dbd`)
  - [x] before the compile: `unsettled` reads the stamps `revalidate_trace`'s pass took, with no
    `stat` of its own (`72f1427077`)
  - [x] the watcher's hit raises `want_for` only for the programs whose trace names a path the
    event names, and the pass looks at those programs alone (`61049cb1c0`)
  - [x] an evented round `stat`s only the event's paths before its compile (`d095bc0113`): `Woke`
    carries the paths as the traces spell them, and `describes_the_disk` keeps every other stamp
    of the current trace
  - [x] a missed write the compare finds is compiled again in the same round (`b745780b78`)
- [x] `crates/nvs-cli/src/script.rs:2308` and `:2322`: the reply leaves at the swap;
  `store_after_swap` (`:1694`) and `rewatch` (`:1365`) run after it on the compile pool, and
  `rewatch` returns at once when the watched directories did not move. (`b745780b78`: on a
  thread of its own, counted as a compile in flight; `watcher::set` already keeps every
  unchanged watch, so `rewatch` only rebuilds the filter.)
- [x] `crates/nvs-cli/tests/reload_command.rs:672`: the four tests of the check `join`, beside
  `two_reloads_at_once_share_one_check`. The third saves, runs `nvs reload` at once while the watcher
  compiles, and asserts the first request after the reply runs the edit. Then `cargo test --test
  reload_command a_reload_` once.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:650`: the two tests of the check `stats`, beside
  `a_reload_stats_no_store_entry_and_writes_after_the_swap`. Then `cargo test --test
  incremental_reload stats` once.
  - [x] the missed write: `NVS_TEST_WATCH_IGNORES` drops a file's events in a debug build, and
    the test passes (`62a4981e61`)
  - [x] the stat count: written as the difference of 20 and 40 files, `#[ignore]`d (`62a4981e61`)
  - [x] remove its `#[ignore]` once the evented round above lands, and run it once
    (`d095bc0113`: both `stats` tests pass)
- [x] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:52`, `:121`, `:142` and
  `:226`, and `docs/rules/config/a-reload-command-checks-now-and-waits.md:16` and `:71`, with
  `data/rules/config/a-reload-command-checks-now-and-waits.json:2`: the rewrites of § *Rules each
  stage rewrites*. Then `bun nv rules --render`.
  - [x] the join: the reload rule's `:52` paragraph, its Declined bullet `:226`, and the waits
    rule's `:71` paragraph (`d16b931793`)
  - [x] the one `stat` pass: the reload rule's "One cost still grows with the program" (`:121`),
    now "A round takes one `stat` per file, after the compile" (`7f2fba1137`, `5e9d3496cd`). It
    says a watched edit still stamps each file twice; the evented-round fix rewrites that sentence
  - [x] the reply at the swap: the reload rule's "The store is written after the swap" (`:142`),
    the waits rule's `:16`, and its title in the `.json` (`7f2fba1137`)

### 3. a comment edit lowers its own file and emits only the function that holds it

**Does:** § *A comment edit emits one function* and § *Why a comment edit lowered many files*.

**Split:** none.

- [x] First, the cause: a comment edit in one file of the 16-copy program, under the debug phase
  breakdown, names each file it lowered and the read that moved for each. Write the cause in § *Handoff*.
  - [x] Trace each reason the link gives up on the work-matrix tree's `check` and `serve` edits.
  - [x] The cause is in § *Handoff*: a lend site, not a moved read.
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:201` (`lowering_keys`) and the lowering query's
  recorded reads: a position no longer moves a read of another file; fixed at the read that carries it.
  `rule:ide/one-change-graph-answers-every-caller`.
  - [x] No key of another file moved: with the lend fixed, `check`, `run` and `serve` `comment`
    lower 1 file at 1 copy. No read carries a position, so nothing changes here.
- [ ] `crates/nvs-ir/src/ir.rs:4565` (`Site::line`) and `crates/nvs-codegen/src/emit.rs:135`
  (`site_bytes`): a site's line relative to its function's first line.
  `rule:errors/a-record-names-where-it-was-produced`.
  - [x] The IR keeps a site's offset from `SitePart::first_line`, and `FrameLabel::at` is a
    `Site`. Every reader takes `Site::line()`, so the bytes are as before.
    `a_site_keeps_its_offset_when_lines_are_added_above_the_function`.
  - [ ] Under a call table, `site_bytes` and the `Propagate` label write the line slot and the
    offset, and `first_line` leaves `ir_digest` (§ *How the line table is built*).
- [ ] `crates/nvs-runtime/src/source.rs:133` (`encode_parts`) and its reader: the first line from the
  file's line table, filled at placement; every reader adds it. `crates/nvs-codegen/src/lib.rs:3957`
  (`ir_digest`): its doc no longer says a backtrace line stays in the digest.
- [ ] `crates/nvs-cli/tests/incremental_reload.rs:625` and `:678`: the three new tests of the check
  `comment`, beside `a_body_edit_lowers_only_its_own_file` and `a_body_edit_emits_one_function`;
  `:746`: the oracle gains a comment edit above a function. Then `cargo test --test
  incremental_reload comment` and `cargo test --test incremental_reload every_reused` once each.
- [x] `crates/nvs-ir/src/ownership.rs:470` (`lend_to_callees`): a lowered function that lends to a
  callee while a stub is in the program no longer gives `None`, so the link keeps every stored part.
  Today a body or comment edit of such a file lowers the whole program: on the work-matrix tree,
  `test body` lowers 87 / 1287 and writes 90 / 1290, `check body` and `check comment` lower
  81 / 1281 and write 83 / 1283, `serve body` lowers 81 / 1281. one-back-end moved the check
  `flat-test` here for this cause, and `check` into it in its stage 8 (its § *The floor bound*).
  Then the check `flat-test` is green; its `store_reads` column is one-key-set's stage 7.
  - [x] A lend whose callee is lowered now and called by no stub is linked (`reuse::rebuilt`),
    and a stub names the callees it lent to (`Linked::lent_to`). `33614009c0`.
  - [x] `a_body_edit_lowers_only_its_own_file_when_a_method_in_it_lends` and the oracle's lend
    edit pass; the new test fails (lowered 3) on the old condition.
  - [x] The check `flat-test` is green: `body` and `comment` lower 1 / 1 under `check`, `run`
    and `test`, and write 4 / 4 or 5 / 5. A lend to a stub callee, or to a callee a stub calls,
    still lowers the whole program, and § *Backlog* holds it.
- [ ] `docs/rules/errors/a-record-names-where-it-was-produced.md:1` and
  `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:112`: the rewrites, with
  the cost. Then `bun nv rules --render`.

### 4. the front end's whole-program steps run per changed file

**Does:** the first three bullets of § *Whole-program steps become per-file folds*.

**Split:** none.

- [ ] `crates/nvs-cli/src/main.rs:1467` (`Grants::read`), `:1531` (`resolve_entry`) and `:1538`
  (`package::check`): kept per program and run again only when a `require`, a probe, a listing or a
  `package.toml` moved. `rule:config/an-edit-reaches-the-next-request-without-a-restart`.
- [ ] `crates/nvs-cli/src/cache.rs:1185` (`unit_digests`), `crates/nvs-cli/src/script.rs:3308`
  (`program_source`) and `:3347`, and `crates/nvs-cli/src/cache/per_file/record.rs:201`: each file
  hashed once per round, from the digest its read made.
- [ ] `crates/nvs-lsp/src/graph.rs:592` and `crates/nvs-lsp/src/file_key.rs:220` (`Surfaces::new`):
  kept per program and updated for the files whose rows moved; `nvs check` still builds it once.
  `rule:ide/one-change-graph-answers-every-caller`.
- [ ] `crates/nvs-cli/src/main.rs` (`watch_program_tests`): a pass of `nvs test --watch` reads and
  parses only the files that moved. On the work-matrix tree, `watch body` parses 88 / 1288 and reads
  86 / 1286, where `serve body` parses 1. one-back-end moved the check `flat-watch` here for this
  cause, the lending cause of stage 3 (`lowered`, `store_writes`) and the relink count `reused`,
  which `flat-serve` meets too. Then the check `flat-watch` is green.
- [ ] `crates/nvs-cli/src/whole.rs` (`prepare`), called from `crates/nvs-cli/src/back_end.rs`
  (`Lowering::emit`): the program's manifest is prepared whole on every compile, the `manifest`
  step, 50 ms of a 16-copy comment edit on Linux. It is prepared from what moved, or off the
  compile, and its `stat` of each missed probe (`whole.rs:307`) stays: it runs before `moved`.
- [ ] `crates/nvs-cli/src/script.rs` (`Compiler::compile`'s back-end closure): 71 ms of `rest`
  is inside it and outside every step, on the same edit. One step more names it before this
  stage's code changes, and the stage that owns it takes it.
- [ ] `crates/nvs-diagnostics/src/work.rs:40`: the kinds the check `front` reads (hashes, entry
  resolves, package checks, surfaces builds) join the count line now, per § *New counts join the line
  where they turn flat*. `rule:testing/bench-counters`.
- [ ] `crates/nvs-cli/tests/incremental_reload.rs:1257`: the three tests of the check `front`, beside
  `a_body_edit_costs_the_same_work_at_every_program_size`. Then `cargo test --test incremental_reload
  a_body_edit_` once.
- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:191` and
  `docs/rules/ide/one-change-graph-answers-every-caller.md:89`: the measured bytes of each kept
  structure, per § *What each kept structure spends*. Then `bun nv rules --render`.

### 5. layouts, descriptors, declarations and the lowering's reuse are folds per changed file

**Does:** the fourth and fifth bullets of § *Whole-program steps become per-file folds*, for the
lowering and the code generator.

**Split:** none.

- [ ] `crates/nvs-codegen/src/lib.rs:2280` (`Classes::build`) and `:1800` (`Descriptors::with`): a
  per-file part per class, folded; a body edit rebuilds no layout and no descriptor.
- [ ] `crates/nvs-codegen/src/lib.rs:3734` (`declare_all`): declares only the functions this round
  emits and their callees.
- [ ] `crates/nvs-ir/src/lower/reuse.rs:386` (`reuse`), `:212` (`reusable`), `:438`
  (`lower_program_reusing`) and `crates/nvs-ir/src/lower/mod.rs:1964` (`link`): reused parts shared,
  none cloned. `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`.
- [ ] `crates/nvs-diagnostics/src/work.rs:40`: the kinds the check `back` reads (class layouts,
  declarations, cloned parts) join the count line now. `rule:testing/bench-counters`.
- [ ] `crates/nvs-cli/tests/incremental_reload.rs:1126`: the three tests of the check `back`, beside
  `a_body_edit_rebuilds_no_class_descriptor`. Then `cargo test --test incremental_reload a_body_edit_`
  once.
- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:191`: the bytes of the
  layout and descriptor parts. Then `bun nv rules --render`.

### 6. placement shares every reused piece and updates its maps and call table per changed file

**Does:** the last bullet of § *Whole-program steps become per-file folds*.

**Split:** none.

- [ ] `crates/nvs-cli/src/cache/per_file.rs:1513`: no piece cloned with its code; a reused piece is
  shared under the name this program uses. The `pieces` step is 139 ms of a 16-copy comment edit
  on Linux, and `place` 176 ms.
- [ ] `crates/nvs-codegen/src/lib.rs:1966` (`into_unit`): the method tables, the entry and shape
  maps and the class descriptions are built over the whole program on every edit, the `bind`
  step, 39 ms on the same edit. They are kept per program and updated for the changed files.
- [ ] `crates/nvs-cli/src/cache/per_file.rs:1209` (`place_files`): the string maps and the call table
  kept per program and updated for the changed files. `:819` (`place`, production) unchanged.
- [ ] `crates/nvs-cli/src/cache/per_file.rs:252` (`Kept::of`) and its call at `:1576`: updated in
  place for the changed files.
- [ ] `crates/nvs-diagnostics/src/work.rs:40`: the kinds the check `placed` reads beside work-matrix's
  `placed_files` (copied pieces, rebuilt map and call-table rows) join the count line now.
- [ ] `crates/nvs-cli/tests/incremental_reload.rs:1156`: the two tests of the check `placed`, beside
  `a_body_edit_places_only_its_own_file`. Then `cargo test --test incremental_reload a_body_edit_` once.
- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:191`: the bytes of the
  maps and call table. Then `bun nv rules --render`.

### 7. the load after the idle unload reads what the next edit needs from the store, once

**Does:** § *The load after the idle unload*.

**Split:** none.

- [ ] `crates/nvs-cli/src/whole.rs:611` (`hit_placed`) and `crates/nvs-cli/src/script.rs:3107` and
  `:3117`: each read and listing carries the stamp taken on the handle before the read, in place of
  `stamp: None`. `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [ ] `crates/nvs-cli/src/cache/per_file/record.rs:435` (`reusable`) and
  `crates/nvs-cli/src/cache/per_file.rs:1344` (`warm_list`): the first edit after a load reads each
  stored part it reuses at most once, off the request path, and none the load view already holds.
- [ ] `crates/nvs-cli/src/script.rs:3064` (`whole_hit`): whatever stage 1 timed on the first
  request's path that a load does not need is moved off it. `rule:programs/memory-comes-back-to-its-baseline`.
- [ ] `crates/nvs-cli/tests/cold_memory.rs:1037`: the two new tests of the check `warm`, beside
  `an_unloaded_program_answers_its_next_request_from_the_store`, using `unload` (`:913`). Then `cargo
  test --test cold_memory the_first_` and `cargo test --test cold_memory after_the_long_idle` once each.
- [ ] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:45` and
  `docs/rules/programs/memory-comes-back-to-its-baseline.md:113`: the stamps and what the load reads.
  Then `bun nv rules --render`.

### 8. the flat bounds join the floor, and the wall checks hold at 16 copies on Linux

**Does:** turns on the `flat` floor check, runs the three wall checks, and records every figure.

**Split:** none.

- [ ] The check `flat-serve` is green (`bun nv work-matrix --copies 1,16 --max-flat serve`) and joins
  the floor with this stage. If work-matrix's stage 4 already put a `flat-serve` with this command in
  the floor, it is the same check, and this stage confirms it green and drops the copy from this
  file's front matter. `flat-commands` is green too, with any command one-back-end moved out of its
  list added back: `run` and `test` (moved in its stage 5, for the lending cause of stage 3),
  `watch` (moved in its stage 6, for that cause and stage 4's watch parse) and `check` (moved in
  its stage 8, for the lending cause of stage 3)
  (§ *The floor checks, as work-matrix named them*).
- [ ] `benches/scaling/compiler/reload.nvs:1`: a comment edit beside the body edit, held flat from
  55 to 440 files.
- [ ] The checks `served-watched`, `served-reloaded` and `first-after-idle`, each run once. A red one
  names its largest step from the phase breakdown, and the step is fixed in the stage that owns it.
- [ ] Windows: the two `--served` runs without `--linux`, per § *Windows is a reported figure*.
- [ ] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:112`: the Linux and
  Windows figures and the 400 ms first request, as notes and never bounds. Then `bun nv rules
  --render` and `bun nv rules --check`.

### 9. the website says a reload in development is faster

**Does:** what the goal owes the website (`rule:testing/every-change-reaches-the-website`). The features
moved are `tools:server/nvs-reload` and `tools:server/what-reaches-a-running-server`; `bun nv proofs
--owed --goal edit-served-in-200ms` names any other.

**Split:** none.

- [ ] `website/src/data/changes.json:1`: one entry of kind `faster` for `tools:server/nvs-reload` and
  `tools:server/what-reaches-a-running-server`, held to AGENTS.md § *Text an end user reads*: an edit
  in development reaches the next request faster in a large program, a comment edit compiles one
  function, and `nvs reload` on save waits for the compile that already runs.
- [ ] `website/src/content/docs/guides/production/deploy.mdx:121` (*While you develop*): reread,
  rewritten where a sentence no longer holds, and stamped with `bun nv site --stamp`.
- [ ] `docs/examples/tools/server/nvs-reload/about.md:16` and `docs/reference/tools/25-server.md:433`:
  reread; the comment edit joins "A small change is a small reload".
- [ ] `bun nv proofs --owed --goal edit-served-in-200ms` names nothing, and `bun nv site --check
  stale`, `changes` and `review` are green.

### 10. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, over the `changes.json`
  entry and every page and `about.md` the goal changed, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 3: the cause and the lend fix are done (`33614009c0`): a lend site with a stub lowered the
whole program. `flat-test` holds, and a `comment` edit lowers 1 file but still emits 19 or 20
functions, which is the line table's work.

The line table's first slice landed: the IR keeps each site's offset from its function's base
line (`SitePart::first_line`, the line of the first site), and `FrameLabel::at` is a `Site`.
Every reader calls `Site::line()`, so the code's bytes and every record are unchanged, and the
base line is still in the IR digest. The rest is decided under § *Standing decisions*, *How the
line table is built*.

The sweep's three nightly failures are run 49812671706, at `b0e86ef59c`, before `de705af54a` and
`ef095ead27`: two are `start_cost`'s allocations per token, which those fix, and the third is the
conformance case under § *Next*. No newer nightly has run yet.

Stage 2's Linux step times (16 copies, comment, 1091 ms) predate the lend fix; take them again.
work-matrix serve `stat` is about two per file on `body` and three on `comment`; find the third
pass before stage 8's one-per-file bound. `unload+body` at 16 copies printed `no-record`; check
it in stage 7.

Other sessions write in this tree (`nvs-hir`, `nvs-types`). Stage only your paths.

### Next

- [ ] `crates/nvs-codegen/src/emit.rs:135` (`site_bytes`): the line slots, in one slice, since
  each half alone breaks a record's line. `site_bytes` and the `Propagate` arm near `:5945` write
  the slot `nvs_slot_line_<function>` (beside `crate::table_function_symbol`,
  `crates/nvs-codegen/src/lib.rs:4867`) and `Site::offset` when `through_table`, and the absolute
  line otherwise; `crates/nvs-runtime/src/source.rs:133` (`encode_parts`, `parts`) gains the slot
  word, and its readers take the context (`throwable.rs`, `revoke.rs`, `owned.rs`, and
  `nvs-stdlib`'s `log.rs`, `debug.rs`, `metrics.rs`, `reflect.rs`); `nvs_trace_push`
  (`crates/nvs-runtime/src/throwable.rs:1511`) writes a frame's line; the placer's `calls_table`
  (`crates/nvs-cli/src/cache/per_file.rs:1334`) fills each line slot from the function's
  `SitePart::first_line`, and a stub carries its base lines (`crates/nvs-ir/src/ir.rs:103`,
  `stub`; part format 7). Last, `first_line` prints as `_` in `ir_digest`
  (`crates/nvs-codegen/src/lib.rs:4003`) and its doc drops "stays in the digest".
- [ ] Then the three `comment` tests at `crates/nvs-cli/tests/incremental_reload.rs:870`, beside
  `a_body_edit_emits_one_function`, and a comment edit in the oracle
  (`every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit`, which now also
  edits a lending file `c.nvs`).

Tests that may be red: an `nvs-ir` reuse test that expects a lend to lower the whole program
(none was found by grep). Others: anything that reads the store or the `program stored` record right after a
reload reply, since the writes now follow the reply (`a_reload_stats_no_store_entry_and_writes_after_the_swap`
and the `cold_memory`/`zero_growth` heap readings that follow a reload). If one fails, wait for
`compiling` to reach zero, or for the record. The settle tests
(`a_change_is_held_back_until_the_program_is_quiet_for_settle` and the `--watch` rerun tests)
and the watched-edit tests of the server were not run after `72f1427077`, `61049cb1c0` and
`d095bc0113`, and are the first to look at if the gate is red. A watched test that edits a file
no event can name, such as one under an unwatched directory, now waits for the compare or the
timed pass, not the evented pass. The conformance case
`class/a-class-value-leaving-the-program-is-its-name-or-an-error.nvst` timed out (300 s) once,
in that nightly's Windows `conformance 1/2`, and in no run before it. Locally it passes in
under a second in all four CI modes and in 16 parallel `tests/conformance/class/` runs. If it
times out again, it is a hang to find, not a flake: it opens SQLite through `[queue]`. Every acceptance check is red
until its stage lands its tests, and `flat-serve` stays red until stage 8.

### Backlog

- The first edit after the idle unload rebuilds the change graph from the store's records. work-matrix
  counts it (a warm store, then a one-file edit), and this goal bounds no wall time for it.
- A production server's timed pass keeps its finding pass before the compile, since it has no events.
- A lend to a stub callee, or to a callee a stub calls, still lowers the whole program: its lent
  body needs the stub's instructions or slots. Lowering the callee's file too, in place of the
  whole program, would close it. No tree measured so far has one.
