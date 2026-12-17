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
    status: done
    context: [crates/nvs-ir/src/ir.rs, crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/source.rs, crates/nvs-cli/src/cache/per_file/record.rs, docs/rules/errors/a-record-names-where-it-was-produced.md, crates/nvs-cli/tests/incremental_reload.rs]
  - id: 4
    title: "the front end's whole-program steps run per changed file"
    status: done
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file/record.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-lsp/src/file_key.rs, docs/rules/ide/one-change-graph-answers-every-caller.md]
  - id: 5
    title: "layouts, descriptors, declarations and the lowering's reuse are folds per changed file"
    status: done
    context: [crates/nvs-codegen/src/lib.rs, crates/nvs-ir/src/lower/reuse.rs, crates/nvs-ir/src/lower/mod.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md]
  - id: 6
    title: "placement shares every reused piece and updates its maps and call table per changed file"
    status: done
    context: [crates/nvs-cli/src/cache/per_file.rs, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md]
  - id: 7
    title: "the load after the idle unload reads what the next edit needs from the store, once"
    status: done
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
    stage: 6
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
    stage: 6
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
  keeps a signed `offset` from it. A method's and a property hook's first site is its entry poll,
  whose line is the method's name (`lower_method_of`, `lower_property_hook` set
  `cur_stmt_span`); before that it was line 1 for every method, which moves with nothing.
- **The line is a placement relocation, not a table slot** (revised in the slice that built it,
  under *Latency* and *Simplicity*). Each function has a symbol `nvs_line_<function>`
  (`nvs_codegen::line_symbol`), whose value the placer gives as the function's base line
  (`Function::first_line`; a stub records it). A site blob's line word is 8 bytes, zero in the
  bytes, and an `Abs8` data relocation against that symbol with the site's offset as its addend
  (`nvs_runtime::source::take_line`). A `Propagate` frame's label stops at `file:`, and the code
  passes `symbol_value + offset` to `nvs_trace_push_line`. So the code's bytes and key carry no
  line, every reader of a blob is unchanged and takes no context, and the run-time cost is zero.
  The symbol's value is one of the placer's `externals`, so a file whose functions moved down is
  placed again and emits nothing. Declined: the call-table slot, which needed every blob reader to
  take the context and an add at each record.
- **Code with no call table bakes the absolute line**, as before. A site of another function's
  part bakes it too (`emit::line_is_placed`). `ir_digest` prints the base line as `_` and adds
  every line the code bakes, so a digest still covers what the code holds. Cost: one name and one
  `u32` per function with a site, per placement, freed when it ends. Part format 7.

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

**A server's compile takes a kept text by the hash its round confirmed** (stage 4's own decision,
under *Security* and *Latency*). The round's look (`describes_the_disk`) puts each file it found as
the trace has it into `Observed::confirmed` with the trace's digest, and the entry's real path with
the content it hashed. The compile loads through `Session::map_confirmed`: a kept text is taken only
where its hash is the confirmed one, and every other file is read and kept with its stamp. A mark
per moved file was declined: the session's kept texts may come from another program's compile, and a
hash compare needs no mark to be right. A trace's `Read::used` is the stamp of the text the compile
used, and `looks` and `Compiler::moved` treat any other stamp as a move, so a kept text read before
a missed write is never served. Cost: one path and 32 bytes per confirmed file for one compile, one
`Stamp` per traced file, and one copy of each file's text in the program's session.

**A kept resolution holds by a span-free shape and the rows** (stage 4's own decision, under
*Security*, *Latency* and *Simplicity*). The walk's result is kept per program in the session, with
each file's `nvs_hir::WalkShape`. It holds for a compile where the entry, `Asked`, the lent and
borrowed inputs and the extension set are the same, the round moved no probe, listing or
`package.toml`, the kept walk reported no diagnostic, and each file whose text moved has the same
shape and the same surface rows. Then the walk would load the same files in the same order, and
only the moved files' spans differ, so those files' parts are spliced. Every `Span` names its
file (`span.file`), so each part is found by file. What a splice replaces, per table:

- `symbols`: the `decl_span` of each `Symbol` whose `decl_span.file` is the file, from a
  scratch `Resolver` that collects that file alone. It needs a setter on `SymbolTable`.
  `unresolved_imports` and `added` carry no span and stay.
- `imports`: the file's `Import`s in table order are its `use` lines in source order, so each
  takes the scratch import's `span` by ordinal; `resolved` stays. A count or target that
  differs does not hold.
- `use_maps`: the scratch resolver's maps for the file (byte-offset keyed).
- `graph` and `members`: no span; the same rows give the same entries, so nothing changes.
- `Loaded`: its `stmts`, and `requires[i]` takes the span of the i-th `require` the file's
  harvest gives. That ordinal holds because a clean walk records every static target.
- `uses` and `doc_targets`: the file's part is checked again with
  `MemberResolver::check_recording` against the kept `MemberTable`, into a fresh `Uses`
  that first absorbs the file's kept link-part uses (`KeptLinks`), then swapped in.
  `MemberResolver` needs a constructor over a finished table, core roster and link targets,
  and a way to give them back.
- Any diagnostic from the file's re-parse, scratch collection or check: the splice does not
  hold, and the walk runs again and reports it.

**It does not hold, and the walk runs again,** where the file declares a `type` alias or an
`attribute` (`AliasTable` keys `sites` by span, and an expansion through another file's alias
carries this file's spans), or where a `LinkTarget.file` is the file. Each is rare in an edited
file and keeps the splice simple. A class constant's value reaches other files' `require` paths
(`collect_consts`), so the same rows must cover it: if a constant's surface row leaves out its
value, a file that declares a string constant does not hold either. A file autoloaded or scanned is checked
again with `check_file_shape` on the name it was loaded under. A file that declares an
`autoload` has no shape, so an edit of the bootstrap file walks again: it is one file per program,
and its spans are in every `autoload` site. Declined: replaying the walk with its file-system
answers kept, which still pays the 70 ms of in-memory passes and counts an entry resolve. Cost:
one name per class reference and one path per `require` per file, plus the walk's result, which
the compile builds today and frees.

How the front end takes it (the slice that built it, under *Security* and *Simplicity*):

- **The round says no probe, missed path or listing moved.** `describes_the_disk` sets
  `Observed::outside_held` for the program's current trace: no probe answer moved, no missed
  path now has a stamp, and every listed directory it `stat`ed has its stamp. It reaches the front
  end as `Looked::walk_may_hold`, with the server's `confirmed` set. A trace the look did not find
  current, a cold compile and a retake after the compare carry `false` and walk. A spliced
  compile's trace carries the kept walk's own probe and listing records, so a move the narrowed
  look trusted is found by the compare after the compile and the next look walks.
- **Every file but the walk's own was confirmed with the hash the walk's map read.** That covers
  each `package.toml` and every other file the grant read and the package check loaded. Then the
  front end loads every kept file into the map in the kept order and notes every kept missed path,
  so the trace names what a fresh walk names.
- **No separate row test.** `KeptWalk::splice` already tests the symbols, kinds, imports, members,
  links, aliases, attributes and the shape, which is all the walk reads from a file. The surface
  rows decide the check's reads, which the graph compares anyway.
- **Kept per entry in the one graph** (`Graph::take_resolution`), keyed by the entry's canonical
  path and checked against a digest of `Asked` and the extension set. A walk with a borrowed map or
  lent files is never kept, and only a walk whose diagnostics stayed empty after the package check.
  A settle that frees a file drops every kept walk that loaded it.
- **A splice that fails after files were loaded builds the map again** (`Took::Spoiled`), since a
  pinned map gives a second load of a filled id a new id. Cost: each moved file is read twice on
  that path alone.

**A reused function shares its stub record** (stage 5's own decision, under *Latency* and
*Simplicity*). `Function::stub` is an `Arc<Stub>`, held by the kept part, the linked program and
the next kept part. A link changes a record only through `Function::stub_mut`, which copies it
where it is shared and counts `cloned`. A kept part's other fields (name, parameters, spans,
parameter checks) are still copied per function, one allocation each. That leaves `Function`'s
readers unchanged. Declined: `link` taking `&FilePart`, which builds the same shells and
needs a second path through the link.

**The descriptors and declarations fold with placement's maps** (stage 5's own decision, under
*Latency*). A descriptor's method rows and the finished unit's function, shape and debug maps
take each function's address in this unit. A reused function's address comes from placement,
so neither can skip a reused function until stage 6 keeps placement's maps per program. Both
items and the check `back` move to stage 6, after its maps item. Both measured over 5 ms at
16 copies, so neither is dropped.

**A class descriptor is shared with the last version where nothing it reaches moved** (stage
6's own decision, under *Security*, *Latency* and *Simplicity*). `ClassTable` holds each
descriptor in an `Arc` (`98239cc48a`), and `share_class` adds the last table's descriptor at
the same index and address. A shared descriptor is never written (`ClassTable::written`
panics, and `set_descriptions` asserts its description is the one it shares). Then `bind`
builds rows only for the classes built anew, and placement's `symbols` rows are rewritten only
for their slots, which turns the `rows` test green.

- **A class is clean** where the kept table has its label at the same index, its
  `layout_digest` is the kept one, every descriptor and wire contract it points at is clean
  (`conforms`, codec and db-codec classes, a default, constant or attribute that names a
  class), and no function its rows, hooks, `render`, `compare`, `format` or `unwind` name is in
  a file this round emits code for. Every other class is built anew, in the same order.
- **The emitted files are not known before the class table is built; a moving symbol is
  not either** (revised in the slice that built it, `0115ce5534`). Codegen builds the table
  before it emits a body, so the guess before it is the files this round lowered again: a
  function with no `stub`. A class whose rows reach one of those files' last placed code is
  built anew. After placement, each shared class's files are checked against the new
  placement: each is the address of a `FileCode` (`Placement::by_source`), and the last
  placement keeps every such file alive, so a file placed anew never has one of those
  addresses. Where one is missing, `compile_and_store` compiles again with nothing shared.
  The file list is by `FileCode` address, not by file index, because a `SourceId` may move
  between two compiles and an address may not. Declined: a fixpoint that marks that class
  and places again, which is a second path through placement for a case no measured edit has.
- **A class is linked to every class its descriptor points at**, which must be shared too:
  its supertypes, its wire contracts' classes, and each class a default, a constant or an
  attribute names. A wire contract that names an inline shape is never shared, since the
  shape's table is the unit's own.
- Cost: 32 bytes and one list of file addresses per class, per loaded program, and the last
  table alive in `Kept`, which is the unit in force's. Per round, one `class_digest` per
  class, which writes the methods and links beside the layout's facts.

**A class's digest is its comparison** (stage 6's own decision, under *Security*). Each round
hashes every IR class once (`class_digest`, 6 ms for 2,222 classes at 16 copies, release), and
that one pass gives both the layout digest and the descriptor digest. A class whose digests
match shares its descriptor and builds no layout. Declined: keeping a class's digests from the
last round where its file was not lowered again. The lowering builds each IR class anew from
the kept layout and the checker's expression tables: secret returns, folded constants and
attributes, defaults, codecs and the classes each slot admits, which read other classes'
layouts. A kept layout `Arc` therefore does not prove the IR class unchanged. A wrong proof
shares a descriptor with stale `secret` bits or slots, and the hash it saves costs 6 ms.

**A load reads its stored entries on several threads** (stage 8's own decision, under
*Latency* over *Memory*). `entries_of` splits a list of 64 or more entries into contiguous
runs, one per scoped thread, at most 8 and at most the process's CPUs. A server's load runs
on a pinned core's pool thread, and on Linux every thread it starts shares that one CPU (a
probe measured one reader and 117 MB of entries). So each reader pins itself to its own CPU
of `nvs_host::process_cpus`, the list the first `cpus()` call took on the main thread before
any worker was pinned. Each reader opens the `Detached` bracket and hands its work counts
back with `work::add`, so the counts and the attribution are a single thread's. A missing or
bad entry in any run is a miss, as before. Cost: up to 8 thread stacks for the read alone,
each beside the worker of the CPU it takes; no byte is kept after it. Declined: a pool kept
for the read, which holds threads across the idle the unload empties. The decode, two thirds
of the read, still copies every piece's bytes and every reloc's target name; decoding into
views of the loaded buffer is the next lever if the figure needs more.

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
- [x] `crates/nvs-ir/src/ir.rs:4565` (`Site::line`) and `crates/nvs-codegen/src/emit.rs:135`
  (`site_bytes`): a site's line relative to its function's first line.
  `rule:errors/a-record-names-where-it-was-produced`.
  - [x] The IR keeps a site's offset from `SitePart::first_line`, and `FrameLabel::at` is a
    `Site`. Every reader takes `Site::line()`, so the bytes are as before.
    `a_site_keeps_its_offset_when_lines_are_added_above_the_function`.
  - [x] Under a call table, a site blob and the `Propagate` label take the line from the
    `nvs_line_<function>` relocation, and `first_line` prints as `_` in `ir_digest`.
- [x] `crates/nvs-runtime/src/source.rs:133` (`encode_parts`): an 8-byte line word the placer
  writes (`take_line`); `nvs_trace_push_line`; `place_files` gives each line symbol's value.
  `ir_digest`'s doc no longer says a backtrace line stays in the digest.
- [x] `crates/nvs-cli/tests/incremental_reload.rs`: the three new tests of the check `comment`,
  and the oracle's comment edit above a function.
  - [x] The three `comment` tests pass.
  - [x] The oracle with its comment edit passes. It was red because it read the store before
    the last reload's deferred writes landed; it now waits for each edit's `program stored`.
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
- [x] `docs/rules/errors/a-record-names-where-it-was-produced.md:1` and
  `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:112`: the rewrites, with
  the cost. Then `bun nv rules --render`.

### 4. the front end's whole-program steps run per changed file

**Does:** the first three bullets of § *Whole-program steps become per-file folds*.

**Split:** none.

- [x] `crates/nvs-cli/src/main.rs:1467` (`Grants::read`), `:1531` (`resolve_entry`) and `:1538`
  (`package::check`): kept per program and run again only when a `require`, a probe, a listing or a
  `package.toml` moved. `rule:config/an-edit-reaches-the-next-request-without-a-restart`.
  - [x] the walk measured at 16 copies (Windows, release): see § *Handoff*
  - [x] `nvs_hir::walk_shape`: the span-free part of what the walk reads from one file
    (`3e28f5490a`), with three unit tests
  - [x] `nvs_hir::KeptWalk`: the last walk's result and each file's shape, and the splice of a
    moved file's span-bearing parts, checked by an oracle test against a fresh walk
    (`62f840ab82`)
  - [x] the session keeps the `KeptWalk` per program and lends it to the front end
    (`9c9000a860`)
  - [x] `front_end` takes the kept walk, grants and packages where they hold;
    `a_body_edit_resolves_no_entry_and_checks_no_package` green, run once (`00c6c3edf9`)
- [x] `crates/nvs-cli/src/cache.rs:1185` (`unit_digests`), `crates/nvs-cli/src/script.rs:3308`
  (`program_source`) and `:3347`, and `crates/nvs-cli/src/cache/per_file/record.rs:201`: each file
  hashed once per round, from the digest its read made.
  - [x] every per-round text hash reads `SourceFile::text_hash`, and a kept text carries its
    hash into the map (`6d771ea216`); `program_digest` folds each text's hash
  - [x] counted: the server's compile takes each kept text its round confirmed
    (`ddc86c2860`), and `a_body_edit_hashes_only_the_file_it_changed` counts `hashed=1` at 20
    and 80 files
- [x] `crates/nvs-lsp/src/graph.rs:592` and `crates/nvs-lsp/src/file_key.rs:220` (`Surfaces::new`):
  kept per program and updated for the files whose rows moved; `nvs check` still builds it once.
  `rule:ide/one-change-graph-answers-every-caller`.
  - [x] `Surfaces::refit` updates the moved texts where the files, keys, rows and class graph
    are the same; the graph keeps the last surfaces with a copy of its class graph (`b90ce371b5`)
  - [x] `a_body_edit_builds_the_surfaces_of_its_own_file_alone` green, run once
  - [x] the rule says what it spends, as a shape; the measured bytes go with the last item
- [x] `crates/nvs-cli/src/main.rs` (`watch_program_tests`): a pass of `nvs test --watch` reads and
  parses only the files that moved. On the work-matrix tree, `watch body` parses 88 / 1288 and reads
  86 / 1286, where `serve body` parses 1. one-back-end moved the check `flat-watch` here for this
  cause, the lending cause of stage 3 (`lowered`, `store_writes`) and the relink count `reused`,
  which `flat-serve` meets too. Then the check `flat-watch` is green.
  - [x] the change check reports the moved files (`script::Moved`), the pass marks them and
    loads through `Session::map_marked` (`8daa4e1f21`)
  - [x] `unrequired`'s walk parses through the session's cache: `watch body` parses 2 / 2 and
    reads 1 / 1, and `watch first` parses 88 / 1288, half of before
  - [x] `reused` 825 / 13005 is the last red column of `flat-watch`: moved to stage 6, whose
    relink it is, with the check `flat-watch`
- [x] `crates/nvs-cli/src/whole.rs` (`prepare`), called from `crates/nvs-cli/src/back_end.rs`
  (`Lowering::emit`): the program's manifest is prepared whole on every compile, the `manifest`
  step, 50 ms of a 16-copy comment edit on Linux. It is prepared from what moved, or off the
  compile, and its `stat` of each missed probe (`whole.rs:307`) stays: it runs before `moved`.
  - [x] measured: the tables' encode 15-28 ms and the load view's 25-60 ms
  - [x] a server gathers the reads in the compile (`whole::later`) and encodes after the swap
    (`OwedManifest`, `write_owed`): `manifest` 81 → 1.4 ms, `free` 47 → 2 ms
  - [x] `OwedManifest` keeps the lowered program's load view and frees the program in the
    compile: `held=0`, and `cargo test --test incremental_reload` green, run once (`2ed37c8461`)
- [x] `crates/nvs-cli/src/script.rs` (`Compiler::compile`'s back-end closure): 71 ms of `rest`
  is inside it and outside every step, on the same edit. One step more names it before this
  stage's code changes, and the stage that owns it takes it.
  - [x] named: the drop of the `Kept` the compile started from, 65-105 ms. The unit frees it
    after the swap (`Compiled::replaced`): `rest` 73 → 1 ms. Stage 6's shared pieces make
    that free cheap too
  - [x] `program_digest`'s `canonicalize` per file (`nvs_types::paths::base_file`) takes
    `SourceFile::disk_key`: `hash` 36 → 1.6 ms
- [x] `crates/nvs-diagnostics/src/work.rs:40`: the kinds the check `front` reads (hashes, entry
  resolves, package checks, surfaces builds) join the count line now, per § *New counts join the line
  where they turn flat*. `rule:testing/bench-counters`.
  - [x] `hashed`, counted in `SourceFile::text_hash`'s first call and `ParseCache::keep_text`,
    on the `compile:` line, the `work:` line and the server's records (`8a49433787`).
    work-matrix judges no `hashed` column, so no floor check reads it before it is flat
  - [x] `entries`, `grants`, `packages` and `surfaces` (one per file taken into the surfaces),
    on the same lines and records (`e4399104e9`). work-matrix judges none of them
- [x] `crates/nvs-cli/tests/incremental_reload.rs:1257`: the three tests of the check `front`, beside
  `a_body_edit_costs_the_same_work_at_every_program_size` (`e4399104e9`). Run once: the two new
  ones are red, `entries=1 grants=1 packages=1 surfaces=21` at 20 files, until the items above land.
- [x] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:191` and
  `docs/rules/ide/one-change-graph-answers-every-caller.md:89`: the measured bytes of each kept
  structure, per § *What each kept structure spends*. Then `bun nv rules --render`. At 16 copies:
  texts 9.5 MB, walk 5.0 MB, surfaces 0.8 MB, each the bytes its drop frees (`0f7170d5df`)

### 5. layouts, descriptors, declarations and the lowering's reuse are folds per changed file

**Does:** the fourth and fifth bullets of § *Whole-program steps become per-file folds*, for the
lowering and the code generator.

**Split:** none.

- [x] `crates/nvs-codegen/src/lib.rs:2280` (`Classes::build`) and `:1800` (`Descriptors::with`): a
  per-file part per class, folded; a body edit rebuilds no layout. The descriptors moved to stage 6.
  - [x] the 13 ms `layout` step is the front end's `nvs_types::build_class_layouts`; a kept
    session lays out only the classes whose rows or chain moved (`KeptLayouts`, `6a467d77d3`)
  - [x] code generation already shares a layout under its digest (`descriptors` 0 on a body edit)
  - [x] the descriptors themselves measured: 11 to 19 ms of a 16-copy round, so they stay, in
    stage 6 (Standing decision *The descriptors and declarations fold with placement's maps*)
- [x] `crates/nvs-codegen/src/lib.rs:3734` (`declare_all`): moved to stage 6, measured at 15 to
  23 ms over 10,840 functions.
- [x] `crates/nvs-ir/src/lower/reuse.rs:386` (`reuse`), `:212` (`reusable`), `:438`
  (`lower_program_reusing`) and `crates/nvs-ir/src/lower/mod.rs:1964` (`link`): reused parts shared,
  none cloned. `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`.
  - [x] `Function::stub` is an `Arc`, copied only by `Function::stub_mut` (`82ca2bb66b`)
  - [x] `cloned` counts copied stub records; a body edit counts 0 at 20 and 80 files
- [x] `crates/nvs-diagnostics/src/work.rs:40`: the kinds the check `back` reads (class layouts,
  declarations, cloned parts) join the count line now. `rule:testing/bench-counters`.
  - [x] `layouts`, `declared`, `cloned` on the `compile:` and `work:` lines and the records
  - [x] `check_command`'s two whole-line tests updated (`layouts=32` on its cold check)
- [x] `crates/nvs-cli/tests/incremental_reload.rs:1126`: the three tests of the check `back`, beside
  `a_body_edit_rebuilds_no_class_descriptor`. Then `cargo test --test incremental_reload a_body_edit_`
  once.
  - [x] written; run once: `layouts` green, `declared=48` and `cloned=20` at 20 files red
  - [x] `cloned` green after `82ca2bb66b`; `declared` moves with its item to stage 6
- [x] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:191`: the bytes of the
  layout and descriptor parts. Then `bun nv rules --render`.
  - [x] 10.8 MB of kept layouts at 1,279 classes, and the shared stub record (`eeb330b17a`)

### 6. placement shares every reused piece and updates its maps and call table per changed file

**Does:** the last bullet of § *Whole-program steps become per-file folds*.

**Split:** none.

- [x] `crates/nvs-cli/src/cache/per_file.rs:1513`: no piece cloned with its code; a reused piece is
  shared under the name this program uses. The `pieces` step is 139 ms of a 16-copy comment edit
  on Linux, and `place` 176 ms.
  - [x] a piece's bytes and relocations are `Arc` slices, so the rename copies a name alone
  - [x] a kept file's mapping is shared after checking only its moving symbols (`moving`)
  - [x] the count of copied pieces joins the work line, with the `placed` item below
- [x] `crates/nvs-codegen/src/lib.rs:1966` (`into_unit`): the method tables, the entry and shape
  maps and the class descriptions are built over the whole program on every edit, the `bind`
  step, 39 ms on the same edit. They are kept per program and updated for the changed files.
  - [x] a shared class writes no method row and shares its description (`0115ce5534`, `1a6e86248c`)
  - [x] a placed unit builds no entry or shape map, and a shape only for a class built anew
    (`a241e7cc18`: `bind` 4.6 to 1.0 ms at 16 copies)
- [x] `crates/nvs-cli/src/cache/per_file.rs:1209` (`place_files`): the string maps and the call table
  kept per program and updated for the changed files. `:819` (`place`, production) unchanged.
  - [x] the call table's rows are kept and written per changed file, and the numbering is shared
  - [x] a symbol row is looked up again only where its value moved (`Descriptors::moved_symbols`)
  - [x] the `addresses` map is kept or replaced by the table, with the `bind` item
  - [x] the `lines` map is built only for a file placed anew; a kept file compares its lines
  - [x] `content_of` is skipped for a file whose pieces did not move
- [x] `crates/nvs-cli/src/cache/per_file.rs:252` (`Kept::of`) and its call at `:1576`: updated in
  place for the changed files.
  - [x] the pieces by name are a shared base and an overlay of each edit's pieces (`e1287a7add`)
  - [x] the store's `entries` set, cloned whole each round at `compile_and_store`'s `known`
    (`KnownEntries`: a shared base and the entries added since)
  - [x] the `layouts` map clone and the `described` list copy (the layouts move out of the
    descriptors; the descriptions are read from the kept class table)
- [x] `crates/nvs-codegen/src/lib.rs:3782` (`declare_all`), moved from stage 5: declares only the
  functions this round emits and their callees; the finished unit finds a reused function
  through the placed piece's map. The check `back`'s `declared` test turns green here.
- [x] `crates/nvs-codegen/src/lib.rs:2735` (`Classes::define`), moved from stage 5: a body edit
  builds no descriptor and no layout for a class that did not move, and its layout digest is the
  one `class_digest` writes in the same pass (Standing decision *A class's digest is its
  comparison*).
  - [x] a shared class takes the last table's descriptor and writes no row (`0115ce5534`)
  - [x] `define` takes the layout digest from `class_digest` and makes no `layout_digest` pass
  - [x] work-matrix serve at 16 copies: `layout` 0.3 ms on a body and a comment edit
- [x] `crates/nvs-diagnostics/src/work.rs:40`: the kinds the check `placed` reads beside work-matrix's
  `placed_files` (copied pieces, rebuilt map and call-table rows) join the count line now.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:1156`: the two tests of the check `placed`, beside
  `a_body_edit_places_only_its_own_file`. Then `cargo test --test incremental_reload a_body_edit_` once.
- [x] `docs/rules/config/an-edit-reaches-the-next-request-without-a-restart.md:191`: the bytes of the
  maps and call table. Then `bun nv rules --render`.
  - [x] counted at 16 copies from each map's capacity: about 6 MB at 31,486 slots and 1,090
    placed files, the same after a body, comment and reload edit
  - [x] written into the *Memory* bullet and rendered
- [x] `crates/nvs-cli/src/main.rs` (`watch_program_tests`): the relink count `reused`, 825 / 13005
  on the work-matrix tree, is the last red column of the check `flat-watch`, moved here from stage
  4. The shared pieces and the per-file maps above make it flat. Then `bun nv work-matrix --copies
  1,16 --max-flat watch` once.
  - [x] `place_files` counts the reused functions of the files it places anew, and a kept file none
  - [x] `bun nv work-matrix --copies 1,16 --max-flat watch` holds (`reused` 19 / 19)

### 7. the load after the idle unload reads what the next edit needs from the store, once

**Does:** § *The load after the idle unload*.

**Split:** none.

- [x] `crates/nvs-cli/src/whole.rs:611` (`hit_placed`) and `crates/nvs-cli/src/script.rs:3107` and
  `:3117`: each read and listing carries the stamp taken on the handle before the read, in place of
  `stamp: None`. `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
  - [x] `Manifest::check` takes each stamp on the open handle before the read (`Checked::stamps`)
  - [x] `whole_hit` puts them on the trace's reads and listings
  - [x] the hit's texts go into the front-end graph with their stamps (`Graph::unmark`)
  - [x] the check's own re-reads count `read` and `hashed` (`read_and_hash`)
  - [x] the pass a load wakes sets the watches before it looks (`loaded_unwatched`), which was
    the `unload+body` row's `no-record`
- [x] `crates/nvs-cli/src/cache/per_file/record.rs:435` (`reusable`) and
  `crates/nvs-cli/src/cache/per_file.rs:1344` (`warm_list`): the first edit after a load reads each
  stored part it reuses at most once, off the request path, and none the load view already holds.
  - [x] counted: 245 at 81 files is 2 per file for the check records (list and record), 82
    lowered parts and the code list. No entry is read twice (traced per key, `c91553eae5`)
  - [x] the load view holds no file's shape, rereads or hand cuts, so `Reusable` cannot come
    from it; reading the parts in the load would put them on the request path
- [x] `crates/nvs-cli/src/script.rs:3064` (`whole_hit`): whatever stage 1 timed on the first
  request's path that a load does not need is moved off it. `rule:programs/memory-comes-back-to-its-baseline`.
  - [x] the `steps:` line splits `hit` into `sources`, `view` and `entries`
  - [x] the texts' copy into the graph is owed (`OwedTexts`) and paid by the next loan or the
    load's pass, under the manifest's digests (`72ba853178`)
- [x] `crates/nvs-cli/tests/cold_memory.rs:1037`: the two new tests of the check `warm`, beside
  `an_unloaded_program_answers_its_next_request_from_the_store`, using `unload` (`:913`). Then `cargo
  test --test cold_memory the_first_` and `cargo test --test cold_memory after_the_long_idle` once each.
  - [x] `the_first_check_after_an_unload_reads_no_file`, green, and red (8 hashed against 2) with
    the stamps taken out
  - [x] `the_first_edit_after_an_unload_reads_each_stored_part_at_most_once`
  - [x] the two runs the item names, green after `72ba853178`
- [x] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:45` and
  `docs/rules/programs/memory-comes-back-to-its-baseline.md:113`: the stamps and what the load reads.
  Then `bun nv rules --render`.
  - [x] the stamps, in both rules, rendered
  - [x] the stored parts the first edit reads, and the texts paid after the first request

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

Stage 7 is done (to `72ba853178`); the `warm` check's three tests are green, run once by name.

- **Stored parts.** The first edit after a load reads no stored entry twice. At 1 copy it reads
  245 for 81 files: the check record's list and the record per file, each file's lowered
  part plus the edited file's old one, the program part and the code list (3n+2). 3845 at 16
  copies is the same shape. `the_first_edit_after_an_unload_reads_each_stored_part_at_most_once`
  bounds it at 3n+2.
- **The first request's path.** The hit no longer borrows the graph to copy its texts. They are
  owed (`OwedTexts` in `script.rs`) and paid by the next `front_for` or by the pass the load
  wakes (`pay_owed_texts`), each under the manifest's digest (`Hit::digests`,
  `Graph::unmark_hashed`), so nothing is hashed again.
- **Linux, 16 copies, `--after-idle 3 --steps`, before the owed texts:** median 457 ms, steady.
  Steps: `entries` 173 (read and decode of 1093 code entries), `place` 122, `hit` 65,
  `view` 30, `bind` 19, `kept` 18 (the texts' copy, now off the path), `sources` 16. The run
  after `72ba853178` was stopped at the hand-off, so it has no figure yet.

The nightly red of `50017196693` (Windows `tests 2/3`, `start_cost`'s cold code call at 4.0011
allocations per token over 4) is fixed on disk by `4e44743ab8` and stays red until a push.

From stage 6, still true: work-matrix serve at 16 copies (Windows, ms): body front 94, check 62,
lower 34, codegen 25, pieces 6, place 2, bind 1, parts 17, manifest 13, unit 7, free 7.
`serve` is still red on `stat` alone (2667 body, 3988 comment). No item names `parts` or
`manifest`; split them before stage 8.


### Next

Stage 8, in its item order. Re-find each anchor with `bun nv peek --locate <symbol>` first.

- [ ] `crates/nvs-cli/src/cache/per_file.rs:1045` (`entries_of`): `first-after-idle` is red at
  about 440 ms against 400. Run it once with `--steps` for the figure after `72ba853178`. The
  largest step is `entries`: 1093 store reads and decodes in a row on one thread. Reading them on several threads is the lever. It is a design call; record it under
  the priorities (latency on the request path over the threads' stacks). Next is `place`
  (`place_files`, one mapping per file).
- [ ] `crates/nvs-cli/src/cache/per_file.rs:2002` (`compile_and_store`): before stage 8's flat
  checks, split `parts` and `manifest` (the stage 6 note above), and `serve`'s red `stat` column.
- Still linear per round, for a later look if step times name it: `Base::all` and
  `KeptSymbols` (one compare and one name handle per function), `class_digest` (one pass per
  class, kept by decision), the `slots` map and `conforms` clone per class in `define`, the code
  generator's `names` map and arity list, the `stub` pass per function in `compile_and_store`,
  and in `pieces` one name lookup per function in the predicate and the `owned` loop and the
  merge of the last literals (one insert per literal). The non-sharing path of
  `compile_pieces_placed` still clones the kept layouts; a server under `incremental` takes the
  sharing path.

Tests that may be red from `72ba853178`: a test that reads a server's front-end graph or heap
right after a load from the store. The texts go into the graph at the next loan or the pass
the load wakes now, not inside the hit. A test that compares a `steps:` line whole sees
`sources= view= entries=` after `hit=` (the unit test in `steps.rs` was updated and is green).

Tests that may be red from `5cad490fdc`: a test that pins `read=` or `hashed=` on a check or
reload where a file's stamp did not vouch. The check's re-read of a file now counts one of each.
A unit test of `Manifest::check` outside `manifest.rs` would not compile (it gives `Checked`
now; clippy built every target). A test that reads a server's front-end heap right after a
load from the store also sees one copy of each file's text now.

Tests that may be red from `045abcb6a0`: a unit test that builds a `Kept` with a set of
entries (it takes `KnownEntries` now; clippy built every target), and a store test that
expects an entry an older version wrote not to be written again after many edits (the base
is rebuilt from the current list). None ran.

Tests that may be red from `e1287a7add`: a unit test that counts `Kept::len` after an edit
that removed a function (the base still holds it until it is built again), and the
`kept_code_is_reused_` unit tests, which did not run.

Tests that may be red from `7ed4ef2930`: none expected. The digests are kept in memory only,
so no stored key moved. A server test may share one class fewer or more after an edit, only
where a part's `Debug` text and its `Hash` disagree on equality (a found row's built row,
which the IR never sets). None ran.

Tests that may be red from `a241e7cc18`: a test that calls a placed unit's `raw_function`,
`has_function` or `call_static` for a function the placement left without an address (it
asks the placed code now, `per_file.rs`'s `raw_function("B::two")` test first), a test that
reads a placed unit's `Debug` list of functions, and a method row whose shape went missing
(a row is skipped where `Descriptors::shapes` has no entry for its function). None ran.

Tests that may be red from `d14cf8b3c0`: a warm-hit or placement test whose payload relocates
against a base symbol, if `Descriptors::resolve`'s decode misses a spelling (the work-matrix
watch rows held, and `unmangled_reverses_mangled` is green); a test that reads an object
unit's published symbols (it publishes none now); and `nvs-codegen`'s `pieces` and
`function_keys` tests, which compile against `pieces::Keys` but did not run.

Tests that may be red from `2bad7fcd20`: a test that compares a `--count` line, a `work:` line
or a record's field list whole, since `described= retried=` now follow `rows=`
(`check_command`, the `reload.rs` unit test and `work.rs`'s own tests were updated, not run).
From `b12163ac7f`: a server or `--watch` test after an edit that moves the synthesized code
(a new or removed exception class, or a script frame edit), which now takes the retry with
nothing shared, so it counts two code generations in one round.

Tests that may be red from `adf9dd98a5`: a test that counts `rows=` after an edit that adds,
removes or reorders a class or a function, or changes a statement count (each moved name is
looked up now, so the count differs from one per symbol slot); a coverage or debugger test
after a reload whose statement or edge numbers in a kept file are wrong would name a base
that `moved_symbols` missed. A unit test that calls `place_files` would not compile (its
`prior` is a pair now; clippy built every target).

Tests that may be red from `04bd231fd3`: one that panics with "a shared descriptor shares its
description", if a shared descriptor's description is not the prior list's at its index.

Tests that may be red from `0115ce5534`: a server or `--watch` test that panics with "a
descriptor is written only while one table holds it" or "a shared descriptor shares its
description" (a writer this slice did not skip, or a description key that moved under a shared
descriptor); a test that reads `ClassTable::class_handle` by `ClassId` (it takes an index now);
and a test that counts compiles per edit, if an edit makes the retry with nothing shared run.

Tests that may be red from `1ea9115521`: a test that counts `hashed=` on a compile where a file
with a copy or query site had no text hash yet. That file's hash is counted now, as one
`Hashed`, where the table's own pass counted none. work-matrix's columns did not move. None ran.

Tests that may be red from `1a6e86248c`: a test that reads `Descriptions::class(i)` as
`ClassRows` (it gives a `ClassDescription` now; clippy built every target), a test that pins
`Descriptions::bytes()` (it sums every class's arena now, and a small class's arena starts at
1 KiB), a heap test that counts allocations per unit (one arena per class, not one per unit),
and a test that expects a copied description of an unchanged class to throw after a reload.

Tests that may be red from `3b9c8e4322`: one that reads `ImmortalArena`'s `Debug` text (it names
`chunks` now, not `blocks`), or one that pins `bytes()` to a per-allocation sum (it counts each
value's bytes, as before, with no padding between values). Under ASAN a description row is
no longer an allocation of its own, so an overrun inside a chunk is not reported.

Tests that may be red from `bd9095b4d4`: none expected. `nvs-codegen`'s `pieces` tests ran
and are green (4), and clippy built every target. A digest of a kept layout is unchanged.

Tests that may be red from `9b18a7bfe4`: none expected; a unit test that builds a `FileCode` or
calls `place_files` with a literal slice would not compile, and clippy built every target.

Tests that may be red from `8d8c566f41` and `40abb196dd`: none expected. Clippy built every
target; a test that compared a row's lists now derefs them (`*row.param_names`). None ran.

Tests that may be red from `f7ac5b2bf3`: a server or `--watch` test that expects `reused=` after
an edit to be every function but the emitted ones. It counts only the files placed anew now. The
`nvs run` tests in `compile_cache.rs` and the `kept_code_is_reused_` unit test place every file
and should hold. None of them ran.

Tests that may be red from `5bc6feeaa9`: a unit test that asks a placed unit for a function by
its `function_symbol` (`address_of` takes the index and label now; clippy built every target),
and a test that pins a `rows=` count, which no longer counts every function's line and address.

Tests that may be red from `7d7425c872`: a test that compares a `--count` line, a `work:` line
or a record's field list whole, since `copied= rows=` now follow `cloned=` (`check_command`,
the `reload.rs` unit test and `work.rs`'s own tests were updated, not run), a unit test that
builds a `Kept` from owned `Piece`s or reads `Kept::pieces` by key (it is by name now), and a
work-matrix column check if a new column is judged before stage 8 makes it flat.
`a_body_edit_rebuilds_only_its_own_files_maps_and_call_table_rows` is red by design.

Tests that may be red from `82ca2bb66b`: a test that compares a function's `stub` by pointer
or builds a `Function` with `stub: Some(Box::new(..))` (it is an `Arc` now; `load_view.rs`
compares by value and still holds), and a test that counts `cloned=` and expects one per kept
file (it counts copied stub records now, 0 on a body edit). nvs-ir's reuse unit tests were
not run.

Tests that may be red from `6a467d77d3`: a test that compares a `--count` line, a `work:` line or
a record's field list whole, since `layouts= declared= cloned=` now follow `surfaces=`
(`check_command` and the `reload.rs` unit test were updated), and a test that counts a cold
check's `layouts`, which includes the exception tree's and global interfaces' 30 or so.
Of the check `back`, `a_body_edit_declares_only_the_functions_it_emits_and_their_callees`
stays red (`declared=48` at 20 files) until its item lands in stage 6.

Tests that may be red from `2ed37c8461`: one that reads the store's manifest right after a
reload reply (it is encoded after the swap now), a heap reading taken at the swap, since the
checked and lowered program and the replaced `Kept` live until the writes after it, and a test
that pins a program digest whose files' kept path differs from what `canonicalize` gives now.

Tests that may be red from `00c6c3edf9`: a server test that adds a file in a listed directory,
creates a missed `require` target or a `package.toml`, or edits a `package.toml` between two
compiles, if the round's look does not see it. The look's flag and the compare after the compile
should both catch each one; `every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit`
and the `incremental_reload` tests that add or remove a file are the first to look at. A test that
counts `entries=`, `grants=` or `packages=` after a server's body edit and expects 1 now reads 0.

A test that compares a `--count` line, a `work:` line or a record's field list whole may be red,
since `entries= grants= packages= surfaces=` now follow `hashed=` (`check_command` and the
`reload.rs` unit test were updated; `start_cost` reads the `work:` line by name).

Tests that may be red from `b90ce371b5`: one that counts `surfaces=` after a body edit and
expects every file, and an editor test that frees a graph's tables and reads its heap, since the
graph keeps its last surfaces and a copy of its class graph until the next check.

Tests that may be red from `ddc86c2860`: a server test that edits a file and expects the
next compile to see it, where the round's look did not see the edit move the stamp. The compare
after the compile still catches it (`Read::used`), so the program compiles again in the same
round; a test that counts compiles per edit may count two. The work-matrix serve `read` column
should drop to the moved file; take it again in stage 8.
A test that compares a `--count` line or a record's field list whole may be red, since
`hashed=` now follows `store_writes=` (`check_command` and the `reload.rs` unit test were
updated).

Tests that may be red from earlier sessions: a test that pins a program digest or a unit key's
value (`program_digest` folds text hashes now), and the `--watch` rerun tests
(`watch_program_tests` now marks moved files and starts its trace at the check's look). A
watched test whose file changes without its stamp moving now reruns with the old text under
`validate = "mtime"`, as the server's stamp check does.

Tests that may be red: tests that read a site blob's bytes or length (the
header is 16 bytes now, `nvs_runtime::source`), an IR print test that expected a method's entry
frame at line 1 (it is the method's name line now), and a stored-part test pinned to part
format 6. Others: anything that reads the store or the `program stored` record right after a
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
- `nvs test --watch` and the editor could take a kept walk too, with the marked files in place of
  the round's `confirmed` set. No check reads their `entries` column yet.
