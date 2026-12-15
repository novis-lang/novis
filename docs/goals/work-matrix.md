---
looper: 1
title: "Every command's work is counted, and one edit costs the same at any size"
summary: "Reached when one tool counts the work of every command after a cold start, a warm store, a one-file edit and another command, and the floor holds a one-file edit's counts equal at 1 and 16 copies and a command's counts after any other command equal to its counts after itself."
context: [crates/nvs-diagnostics/src/work.rs, docs/rules/testing/bench-counters.md]
stages:
  - id: 1
    title: "one tool counts every command and scenario with today's counters, and today's matrix is recorded"
    status: done
    context: [tools/nv/cmd/serve-mem.ts, tools/nv/cmd/lsp-start.ts, tools/nv/cmd/start-cost.ts, tools/nv/lib/wsl-run.ts, tools/nv/lib/relink.ts, tools/nv/main.ts, docs/rules/programs/less-work-is-taken.md]
  - id: 2
    title: "the compile line counts parses in every build, stat calls, store reads and writes and files placed, for every command and the editor"
    status: done
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file.rs, crates/nvs-syntax/src/parser/mod.rs, crates/nvs-lsp/src/document.rs, crates/nvs-lsp/src/counting.rs, crates/nvs-cli/tests/whole_hit.rs, crates/nvs-cli/tests/test_watch.rs]
  - id: 3
    title: "the server's records carry the same counts, a stopped compile is counted, and the step times print when asked"
    status: done
    context: [crates/nvs-cli/src/reload.rs, crates/nvs-cli/src/script.rs, crates/nvs-cli/src/serve.rs, crates/nvs-cli/src/whole.rs, crates/nvs-cli/src/cache/per_file/manifest.rs, docs/rules/config/a-reload-command-checks-now-and-waits.md, docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md, crates/nvs-cli/tests/incremental_reload.rs]
  - id: 4
    title: "the matrix judges its bounds, the full matrix is recorded, and the floor holds what is true today"
    status: done
    context: [tools/nv/cmd/serve-mem.ts, tools/nv/cmd/lsp-start.ts, docs/rules/testing/perf-two-mechanisms.md, docs/rules/programs/less-work-is-taken.md, tools/nv/cmd/work-matrix.ts]
  - id: 5
    title: "the commands page names the tool, and the website and the proofs are paid"
    status: done
    context: [docs/agent/commands.md, docs/agent/prose.md, website/src/data/changes.json, website/src/content/docs/guides/production/deploy.mdx]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: selftest
    stage: 1
    name: "the work matrix reads every count line and record it is given, sums a scenario's records, and judges its bounds on fixed rows"
    run: [bun, test, tools/nv/test/work-matrix.test.ts]
    timeout: 600
    floor: true
  - id: kinds
    stage: 2
    name: "a thread's work delta counts parses, stat calls and store reads and writes in every build"
    run: [cargo, test, --lib]
    tests: [a_delta_counts_parses_stats_and_store_reads_and_writes]
    timeout: 1800
  - id: count-line
    stage: 2
    name: "the compile line of nvs run, nvs check and nvs test counts parses, stat calls, store reads and writes and files placed"
    run: [cargo, test, --test, whole_hit]
    tests: [the_count_line_counts_parses_stats_store_work_and_placed_files]
    timeout: 1800
  - id: watch-count
    stage: 2
    name: each nvs test --watch pass under --count prints the files it lowered and the functions it emitted and reused
    run: [cargo, test, --test, test_watch]
    tests: [a_watched_pass_counts_its_lowering_and_code_with_count]
    timeout: 1800
  - id: editor-count
    stage: 2
    name: "the editor's message work line counts the files its warnings lowered"
    run: [cargo, test, --test, walk]
    tests: [an_edit_counts_the_files_its_warnings_lower]
    timeout: 1800
  - id: records
    stage: 3
    name: "the program reloaded record counts parses, stat calls, store work and files placed"
    run: [cargo, test, --test, incremental_reload]
    tests: [the_reload_record_counts_parses_stats_store_work_and_placed_files]
    timeout: 1800
  - id: stopped
    stage: 3
    name: "a stopped compile writes a debug record of its work"
    run: [cargo, test, --bin, nvs]
    tests: [a_stopped_compile_writes_a_debug_record_of_its_work, the_stopped_record_is_debug_and_counts_its_work]
    timeout: 1800
  - id: why
    stage: 3
    name: a server start that misses its manifest names why in its program loaded record
    run: [cargo, test, --test, whole_hit]
    tests: [a_server_start_that_misses_its_manifest_names_why]
    timeout: 1800
  - id: steps
    stage: 3
    name: "the step times print only under NOVIS_STEP_TIMES, one line per compile, and never on the count line"
    run: [cargo, test, --test, start_cost]
    tests: [step_times_print_only_when_asked]
    timeout: 1800
  - id: complete
    stage: 4
    name: "at 1 and 16 copies every command and scenario prints every count, a cold start parses every file it loads, and a warm restart takes its manifest with no work"
    run: [bun, nv, work-matrix, --copies, "1,16", --complete]
    timeout: 600
    floor: true
  - id: flat-lsp
    stage: 4
    name: "one body edit and one comment edit in the editor count the same work at 1 and 16 copies"
    run: [bun, nv, work-matrix, --copies, "1,16", --max-flat, lsp]
    timeout: 600
    floor: true
  - id: proofs
    stage: 5
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, work-matrix]
    timeout: 1800
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, work-matrix]
    timeout: 900
---

# Every command's work is counted, and one edit costs the same at any size

## Why

A user reported that one saved file took seconds to reach a development server on a large program.
We reproduced it with `bun nv serve-mem --copies 16 --mode development --reloads 6 --edit body`,
about 1,360 files: `nvs reload` after one method-body edit took a median of 2.1 s on Windows (the
first 3.1 s), and 5.4 s under `--linux`. That is about 4.2 s of CPU on the revalidate thread and
1.4 s on the reload thread per round, so the time is CPU on one thread, not I/O.

The user then asked for a review with one aim: `nvs check`, `nvs run`, `nvs serve`, `nvs test` and
the editor use one pipeline, so no command is slow, or slow after another command, and a guard
catches a split before a reporter does. The review (a code read, not timed) found three back-end
drivers, five lowering entries, check-record keys that differ per command, order effects in the
store, whole-program work on every incremental step, and a warm load that keeps nothing the next
edit needs. Its findings are the brief of the four goals that follow this one on the chain:
`one-back-end`, `one-key-set` and `edit-served-in-200ms`.

The user's rule is that a review's cost findings are all measured before any code changes. Today
nothing measures them together. The `--count` `compile:` line covers `nvs run`, `nvs check` and
`nvs test`; the server's `program loaded` and `program reloaded` records cover some of the server's
work; the editor logs `message work:` lines; `nvs test --watch` prints a line without its back end.
No count exists for stat calls, store reads and writes, files placed, or a compile a newer change
stopped, and `parsed` exists only in a debug build. No tool runs every command and every scenario at
two sizes and puts the counts side by side.

This goal is the keystone of the four. It builds the tool, adds the missing counters, records
today's matrix, and holds in the floor what is true today. The two target bounds are written here as
exact commands, and the later goals turn each on once their code makes it green.

## Standing decisions

Every decision below is the user's or follows from one of theirs. None is reopened.

**The tool is a new command, `bun nv work-matrix`** (`tools/nv/cmd/work-matrix.ts`, new, registered in
`tools/nv/main.ts:79`'s table). It is not a mode of `serve-mem`, `scaling` or `start-cost`:
`serve-mem` samples one server's memory over many rounds, `scaling` fits growth slopes to benches, and
`start-cost` times one start and counts its phases. None of them crosses commands with scenarios, and
a fourth mode in the 1,434-line `serve-mem.ts` would share only its tree writer and its server class.
So the tool imports those instead of copying them: `writeCopies` (`tools/nv/cmd/serve-mem.ts:192`),
the `Server` class (`:900`, exported by stage 1) and `endpointLine` (`:276`, exported), and the
editor's edit round of `tools/nv/cmd/lsp-start.ts` (`measure`, `:610`), which stage 1 splits into an
exported function. The tool builds the release binary with `relink`'s cargo line, as `serve-mem`
does, and `--exe` runs another binary and builds nothing. Its module doc is the one home of its
scenarios, columns and bounds. The self-test is `tools/nv/test/work-matrix.test.ts` (new), which
`bun nv selftest` runs too.

**The tree.** `--copies <n>[,<m>]` writes `writeCopies`'s one-program tree under
`.agent-tmp/work-matrix/<n>/`, `1,16` by default, so `16` is about 1,360 files. Beside it the tool
writes `cli.nvs`, an entry with the same `autoload` line as `public/index.nvs` and one line that
prints a constant of `src/C1/`. So `nvs run` and `nvs check` read the whole program, run almost
nothing, and share their library with the served program. Each size has its own data folder, passed
as `--data` to every command, so the commands of one size share one store. The tree and the data
folders are deleted when the run ends.

**The edits are one function, used by every command.** Each edit changes `src/C1/Publish.nvs`:

- `body`: one literal inside one method body, a different value each time. The session picks the
  method and anchors the line as a constant, as `lsp-start`'s `HEX` is (`tools/nv/cmd/lsp-start.ts:467`).
- `comment`: one comment line added above the class's first method, so every function below it moves
  by one line.

`lsp-start`'s `--kind` gains `body`, which is the same function.

**The rows.** One row per command, scenario and size:

| Command | Scenarios |
|---|---|
| `nvs serve` | `cold` (a fresh data folder, the first request), `body` and `comment` (the watcher's compile of the edit), `reload` (the edit, then `nvs reload` at once with the watcher on: every compile until the reply, a stopped one included), `restart` (a new process on the same data folder), `restart+body` (the first body edit after it), `unload` (the endpoint's `idle 1 600` line, then one request), `unload+body` (the first body edit after it) |
| `nvs run --count cli.nvs` | `cold`, `warm`, `body`, `comment` |
| `nvs check --count public/index.nvs` | `cold`, `warm`, `body`, `comment` |
| `nvs test --count --filter <one test of src/C1/>` | `cold`, `warm`, `body`, `comment` |
| `nvs test --watch --count` | `first` (the first pass), `body` (the pass after one edit) |
| `nvs lsp` | `start` (to the indexing end), `body`, `comment` |

The server runs in `development` mode with a JSON log, `--probe`, and `revalidate_freq = "1h"`, so only
the watcher, `nvs reload` and the requests compile. A row's counts are read from what the command
already prints: the `compile:` line of `--count`, each pass's line under `--watch`, the server's
`program loaded`, `program reloaded` and `program compile stopped` records (summed over a scenario), and
the editor's `message work:` lines (`lsp-start`'s `workCounts`, `tools/nv/cmd/lsp-start.ts:560`).

**The columns** are `whole` (`hit`, or `miss:<why>`), `parsed`, `read`, `checked`, `lowered`,
`emitted`, `reused`, `placed` (source files whose code was placed), `stat`, `store_reads`,
`store_writes` and `records`. A counter a command does not print is `-`, never `0`. With two sizes, a
row's two sizes print side by side.

**The counters are the ones that exist, extended; there is no second counter.** The thread-local kinds
of `nvs_diagnostics::work` (`crates/nvs-diagnostics/src/work.rs:40`) gain `Stat` (one `metadata` or
`symlink_metadata` call on the compile path), `StoreRead` (one `Cache::load`,
`crates/nvs-cli/src/cache.rs:750`) and `StoreWrite` (one `Cache::store` or `Cache::replace`,
`cache.rs:810`, `:863`). `Parsed` moves from the debug-only process totals into `FileWork`, so a
release build counts it. Files placed is a count `place` and `place_files` return
(`crates/nvs-cli/src/cache/per_file.rs:819`, `:1209`) on `per_file::Work` (`per_file.rs:113`), beside
`placed`, which stays the bytes. The new kinds print after the seven existing ones, so every parser of
the line keeps working. Cost: one thread-local add per counted call, each beside a system call or a
parse that costs about a thousand times more, and four more words per thread. Nothing is counted on a
request path, and no counter is added to a request path for a test.

**A compile's counts are its own, in every build.** Where a compile runs part of its work on another
thread, that thread's delta comes back with its result and the compile adds it, as the module doc of
`nvs_diagnostics::work` says. No process-wide total is read in a release build, so two programs that
compile at once never share a count. Safe fallback, if a fan-out cannot return its delta: the
`compile:` line of a CLI command reads process totals that a release build then keeps too, one relaxed
atomic add per counted call. The server keeps per-compile deltas whatever happens.

**The server's count output is its records.** `program loaded` and `program reloaded`
(`crates/nvs-cli/src/reload.rs:1236`) gain `parsed`, `stat`, `store_reads`, `store_writes` and
`placed_files`. `program loaded` gains `why` beside `whole=miss`, the same cause the `compile:` line
prints (`crates/nvs-cli/src/cache/per_file/manifest.rs:176`). A compile a newer change stops writes
`program compile stopped` at the `debug` level, with the counts of the work it did before it stopped.
Every field is a count and never a clock, as `rule:config/a-reload-command-checks-now-and-waits`
requires of these records. Cost: the stopped compile carries its counts out (`Stopped`,
`crates/nvs-cli/src/script.rs:778`), and a record is formatted only when the log level admits it.

**The step times are for diagnosis only.** `NOVIS_STEP_TIMES`, read once beside `NOVIS_COUNT_WORK`
(`crates/nvs-cli/src/main.rs:352`), makes every compile print one `steps:` line on standard error: the
entry, and the milliseconds of the front end, the check, the lowering, the code generation, the
placement and the store writes. It works in every build. The server prints it on its standard error,
which `serve-mem`'s log captures. It never goes on the `compile:` line, which promises the same numbers
on every machine, and never into a record. No check or bound reads it. The module doc of
`crates/nvs-cli/src/steps.rs` (new) is its home. Cost when unset: one cached flag read per compile.
`bun nv work-matrix --steps` sets it and prints the times under the table as a note.

**The bounds.** Each is a flag of the tool, judged on counts alone:

- `--complete`: every row ran and printed every counter the binary has; at `n` copies, a `cold` row's
  `parsed` is at least `n` times one copy's files, so a thread whose work was missed shows; and a
  `warm` or `restart` row is `whole=hit` with `parsed`, `checked`, `lowered` and `emitted` all `0`.
  This holds today and joins the floor with this goal.
- `--max-flat <commands>`: runs only those commands' rows, and fails when a `body` or `comment` row
  differs between the two sizes. A new process (`run`, `check`, `test`) must keep `checked`, `lowered`,
  `emitted` and `store_writes` equal, and may read, parse, stat, read the store, decode records and
  place code at most once per loaded file and listed directory. A long-lived process (`serve`,
  `watch`, `lsp`) must keep every column equal except `stat`, which is at most one per loaded file and
  listed directory, the stat a check takes because a watcher can drop events.
- `--order`: at one copy, for each ordered pair of distinct commands A and B among `check`, `run`,
  `test`, `serve` and `lsp`, on a fresh data folder, run B, A, then B again. Compare that last B with B
  run twice on another fresh folder. The columns compared are `checked`, `lowered`, `emitted` and
  `store_writes`: the records, the parts and the code. `whole` is printed and is never a failure by
  itself, because manifests are kept per way of starting a program. The first B after A alone prints
  as a note, which shows whether B reused A's records.

Each is a count proof under `rule:programs/less-work-is-taken`: a change that lowers a cell is taken
without a timing, and the tool never judges a time.

**The two target bounds, which later goals turn on.** Neither is in this goal's checks, because
neither is green today, and a check must be green when its goal lands. Each later goal adds its floor
check, with `floor: true` and `from: work-matrix`, in the stage whose code makes it green:

| Floor check | Command | Made green by |
|---|---|---|
| `flat-serve` | `bun nv work-matrix --copies 1,16 --max-flat serve` | `edit-served-in-200ms` |
| `flat-commands` | `bun nv work-matrix --copies 1,16 --max-flat run,check,test,watch,lsp` | `one-back-end` (one driver; tests, the editor's warnings and `nvs check`'s warnings lower per file) |
| `order` | `bun nv work-matrix --copies 1 --order` | `one-key-set` |

Each later goal uses the command above exactly, check id and flags alike. Where a later goal's own file
assigns a command to another goal, that file wins. A command this goal's stage 4 finds already flat
joins a floor check of this goal then (stage 4's items), as a guard while the later goals change its
code. When the later goal's check that covers the command joins the floor, that goal removes this
goal's `flat-<command>` check in the same slice, so no row is judged twice.

**Where it runs.** The floor checks run on Windows, the loop's machine. A count is the same on every
machine (`rule:testing/bench-counters`), so one platform bounds it. `--linux` runs the whole matrix
inside WSL in one call, on one Linux build. One call matters: each `--linux` call relinks the Linux
`nvs` and gives it a new build stamp, which discards its store. Stages 1 and 4 record both platforms.
A count that differs between them is a finding, written in the Handoff. The matrix is not in CI: it
needs a release build and 16 copies. Timeout: 600 s for `--complete`. Stage 1 measured 143 s on
Windows and 197 s in WSL past the build. A scenario that waits out its one-minute bound for a record
adds a minute.

**Where the measurements live.** Stage 1 writes today's matrix into `## Handoff`, for this goal's
sessions. Stage 4 records the full matrix with `--record data/perf/work-matrix.md`, by hand, because
this goal's file is deleted when it is reached and the next three goals start from those figures.

**Rule homes.** `rule:testing/bench-counters` names the new counters (stage 2).
`rule:config/a-reload-command-checks-now-and-waits` names the records' new fields and the stopped
record, and `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` names `why` on `program
loaded` (stage 3). Each fragment edit is followed by `bun nv rules --render` in the same commit. The
module docs of `nvs_diagnostics::work`, `crates/nvs-cli/src/steps.rs` and the tool are the homes of
what they count. `docs/agent/commands.md` gets one section with the commands only (stage 5).

**What the goal owes the website.** The `compile:` line of `nvs check`, `nvs run` and `nvs test`, and
the server's records, are output a user reads, so the goal moves `tools:cli/nvs-check`,
`tools:cli/nvs-run`, `tools:cli/nvs-test`, `tools:server/nvs-serve` and `tools:server/nvs-reload`.
`bun nv proofs --owed --goal work-matrix` is the list; stage 5 pays it and writes one `changed` entry.

**Lanes.** Stage 1 edits only `tools/nv/`, and stages 2 and 3 only Rust and rule fragments, so stage 2
may run as a side goal beside stage 1. Stage 3 builds on stage 2's kinds and shares `script.rs` with
it, so it runs after it. Stage 4 needs stages 1 to 3. The four goals of this family all edit
`main.rs`, `script.rs`, `whole.rs`, `manifest.rs`, `cache/per_file*.rs` and `document.rs`, so they run
in sequence, never as side lanes. Another session may be editing `crates/nvs-cli/src/main.rs`: read
its region again just before an edit, and commit only this slice's files.

**What stage 1 settled while building the tool.** Each is recorded in the tool's module doc.

- **Each command's first row starts on a fresh data folder.** The commands of one size share
  `<n>/.data`, and every command wipes it before its `cold` (or `first`, or `start`) row. So no row
  depends on which command ran before it; `--order` is the one place that crosses commands.
- **The server reads `serve.toml`,** the copy's `nvs.toml` without its `[[schedule]]` tables, plus the
  mode, the JSON log and `revalidate_freq`. A scheduled job's compile would add records no edit caused.
  The CLI commands read the copy's `nvs.toml` unchanged.
- **Each edit is made on the text the one before it left,** so each changes one thing. The body edit's
  anchor matches the string as written or after an earlier body edit (`BODY` in `lsp-start.ts`).
- **`editorWork` in `lsp-start.ts` is a function of its own.** `measure` keeps its rounds, since they
  sample memory and close files between edits. An edit's lines run from its own `didChange` line to the
  next edit's, both parts added, as `crates/nvs-lsp/tests/walk.rs` adds them.
- **A server compile that writes no record within a minute is a cell, not a stop:** `whole` prints
  `no-record`, and the other scenarios go on. An idle line that unloads nothing prints `no-unload`.
- **The test filter is `\C1\PublishTest::anInvalidTokenIsRefusedBeforeTheBuild`,** a test that passes;
  `\C1\` matches copy 1 alone.

**Today's matrix, measured by stage 1.** Stage 4 records the full one in `data/perf/work-matrix.md`.

**Today's matrix, Windows** (`bun nv work-matrix`, 1 / 16 copies). The columns `placed`, `stat`,
`store_reads` and `store_writes` are `-` in every row, and `parsed` is `-` in every row but `lsp`'s.
Wall time, a note: 8 s at 1 copy, 135 s at 16, 143 s in all, past a release build with nothing to do.

| command | scenario | whole | parsed | read | checked | lowered | emitted | reused | records |
|---|---|---|---|---|---|---|---|---|---|
| check | cold | - | - | 81 / 1281 | 81 / 1281 | 81 / 1281 | - | - | 0 / 0 |
| check | warm | - | - | 81 / 1281 | 0 / 0 | 0 / 0 | - | - | 81 / 1281 |
| check | body | - | - | 81 / 1281 | 1 / 1 | 81 / 1281 | - | - | 80 / 1280 |
| check | comment | - | - | 81 / 1281 | 1 / 1 | 81 / 1281 | - | - | 80 / 1280 |
| run | cold | miss:none | - | 32 / 32 | 32 / 32 | 32 / 32 | 304 / 304 | 0 / 0 | 0 / 0 |
| run | warm | hit | - | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 304 / 304 | 0 / 0 |
| run | body | miss:changed:… | - | 32 / 32 | 1 / 1 | 32 / 32 | 1 / 1 | 303 / 303 | 31 / 31 |
| run | comment | miss:changed:… | - | 32 / 32 | 1 / 1 | 32 / 32 | 19 / 19 | 285 / 285 | 31 / 31 |
| test | cold | - | - | 86 / 1286 | 87 / 1287 | - | - | - | 0 / 0 |
| test | warm | - | - | 86 / 1286 | 0 / 0 | - | - | - | 87 / 1287 |
| test | body | - | - | 86 / 1286 | 1 / 1 | - | - | - | 86 / 1286 |
| test | comment | - | - | 86 / 1286 | 1 / 1 | - | - | - | 86 / 1286 |
| watch | first | - | - | 86 / 1286 | 87 / 1287 | - | - | - | 0 / 0 |
| watch | body | - | - | 86 / 1286 | 1 / 1 | - | - | - | 0 / 0 |
| serve | cold | miss | - | - | 81 / 1281 | 81 / 1281 | 685 / 10840 | 0 / 0 | - |
| serve | body | - | - | - | 1 / 1 | 81 / 1281 | 1 / 1 | 684 / 10839 | - |
| serve | comment | - | - | - | 1 / 1 | 81 / 1281 | 19 / 19 | 666 / 10821 | - |
| serve | reload | - | - | - | 0 / 0 | 162 / 2562 | 2 / 2 | 1368 / 21678 | - |
| serve | restart | hit | - | - | 0 / 0 | 0 / 0 | 0 / 0 | 685 / 10840 | - |
| serve | restart+body | - | - | - | 1 / 1 | 81 / 1281 | 1 / 1 | 684 / 10839 | - |
| serve | unload | hit | - | - | 0 / 0 | 0 / 0 | 0 / 0 | 685 / 10840 | - |
| serve | unload+body | - / no-record | - | - | 1 / - | 81 / - | 1 / - | 684 / - | - |
| lsp | start | - | 100 / 1300 | 192 / 2592 | 86 / 1286 | - | - | - | - |
| lsp | body | - | 2 / 2 | 0 / 0 | 2 / 2 | - | - | - | - |
| lsp | comment | - | 2 / 2 | 0 / 0 | 2 / 2 | - | - | - | - |

**Linux** (`--linux`, the same call): every cell equals Windows's but one. `run`'s `why` names the
path with `/`. The one difference is `serve unload+body`, `no-record / no-record` on Linux. It is not a
platform difference: the first Windows run also missed it at 1 copy, and an early trial at 1 copy got
the record. Wall time, a note: 69 s at 1 copy, 127 s at 16, 197 s in all, past a 4.5 min relink.

**Findings for the later goals:**

- **After `program unloaded`, the next edit's watcher compile is often missing.** The request reloads
  the program from the store (`whole=hit`), and then an edit writes no record within a minute, on
  both platforms and at both sizes. It looks like a race: the reloaded program's watch is armed late
  or not at all. `edit-served-in-200ms` owns the server's edit path; the matrix shows it as `no-record`.
- **`serve reload` compiles twice.** The edit and an immediate `nvs reload` with the watcher on write
  two `program reloaded` records with the same program digest, so lowering and emitting happen twice.
- **Every warm and edit row reads every file** (`read` equals the whole tree in `check`, `test` and
  `watch body`), and `check` and `serve` lower every file on one edit (`lowered` 1281 at 16 copies).
  `run` stays flat, because `cli.nvs` loads 32 files at any size. These are the rows
  `flat-commands` and `flat-serve` will judge.
- **`lsp` edits are already flat** (2 parsed, 2 checked, 0 read at both sizes).

**What stage 3 settled while building it.** Each is recorded in the module doc or rule named.

- **Each store write is on exactly one record.** `program loaded` and `program reloaded` count the
  compile through its swap: the look (`stat` of every file the program read), the compile, and
  the re-check that a file moved. The writes after the swap are `store_writes` on the
  `program stored` record that follows. Where none is written, such as at the start before the
  log is the server's, they are added to the unit's counts, which `program loaded` then carries
  (`Compiler::store_after_swap`). So the matrix sums `program stored`'s `store_writes` too.
- **`program compile stopped` is written for both ways a compile ends without a unit,** with
  `why`: `outdated` (a newer change stopped it) or `moved` (its files moved while it ran).
- **The stopped compile's test is a unit test**, `a_stopped_compile_writes_a_debug_record_of_its_work`
  in `crates/nvs-cli/src/script.rs`, held at a stop point (`stop_point::hold`), with a record-shape
  test in `crates/nvs-cli/src/reload.rs`. The `hold 1` line holds the endpoint's check thread,
  not a compile, so an integration test could only make a stop by timing. The check `stopped`
  runs both under `cargo test --bin nvs`; `records` keeps the integration test.
- **The step times are exclusive and thread-local** (`crates/nvs-cli/src/steps.rs`): a timer
  inside another is taken out of it. The timers sit in the shared functions (`front_end_in`, the
  two checks, `in_place::lower`, the code generator's two calls, `place`, `place_files`,
  `Cache::store` and `replace`), and the drivers only print. `nvs test` names its entry `tests`.

**What stage 4 settled while building the bounds.** Each is recorded in the tool's module doc.

- **The server's log key is `msg`.** A record is matched by `"msg":"<message>"`, so a field that
  names a message is never taken for one.
- **A row that ends with a `program reloaded` that emitted code waits for its `program stored`**
  (`storedAll`), up to a minute, since the writes after a swap are logged after it. A server's start
  carries its writes on `program loaded`, so nothing waits there.
- **`--complete`'s no-work rule judges only a row that prints `whole`.** `check` and `test` keep no
  manifest, so their warm rows parse and lower every file they read (81 / 1281), and that is what
  today's code does, not a missed count. `run warm`, `serve restart` and `serve unload` are judged.
- **`--complete` prints `no-record` and `no-unload` as findings and does not fail on them.** The race
  behind `serve unload+body` belongs to `edit-served-in-200ms`, and a floor check must be green
  today. `--max-flat` does fail on them, since the row's counts are unknown.
- **`--complete`'s parse rule is `parsed` at least `checked`** on a `cold`, `first` or `start` row,
  not `n` times one copy's files: `run` loads 32 files at any size, and a thread whose parses were
  lost shows as `parsed` below `checked` at either size.
- **`--max-flat`'s per-file allowance is `loaded + listed`** where the row prints them, and the
  files the command's first row checked where it does not (the server's records). `run` fails it
  today on `store_reads` alone, 97 for 32 loaded files, equal at both sizes.
- **`--order` runs in place of the matrix, at the first size.** It takes neither `--complete` nor
  `--max-flat`. One run of `serve` is a start to its first request, and one of `lsp` a start to its
  first index. It holds today, so `one-key-set` adds the `order` floor check as the table says, and
  the note column is the figure that goal moves.
- **`flat-lsp` is the one flat command,** and joined the floor with this goal. The goal whose check
  covers `lsp` (`flat-commands`, `one-back-end`) removes it in the same slice.

## Stages

### 1. one tool counts every command and scenario with today's counters, and today's matrix is recorded

**Does:** § *The tool*, *The tree*, *The edits*, *The rows* and *The columns*, with the counters that
exist today. A counter not printed yet is `-`.

**Split:** none. The tool is one file and its self-test.

- [x] `tools/nv/cmd/serve-mem.ts:900` and `:276`: export the `Server` class and `endpointLine`, with no
  change to what `serve-mem` does.
- [x] `tools/nv/cmd/lsp-start.ts:610` and `:477`: split the `--edits` round out of `measure` as an
  exported function that takes the tree, the data folder, the binary, the file and the edit; add
  `--data <dir>` and `--kind body`. `lsp-start`'s own output stays the same.
- [x] `tools/nv/cmd/work-matrix.ts:1` (new) and `tools/nv/main.ts:79`: the tool, its module doc, its
  argument parser (`--copies`, `--only`, `--linux`, `--exe`, `--record`), the tree with `cli.nvs`, the
  edits, every row of § *The rows*, and the table. `rule:programs/less-work-is-taken`,
  `rule:testing/bench-counters`.
- [x] `tools/nv/test/work-matrix.test.ts:1` (new): the parser of a `compile:` line with and without
  `whole=miss why=`, of a `program reloaded` JSON record, and of a `message work:` line; the sum of a
  scenario's records; the argument parser; `-` for an absent counter. Then
  `bun test tools/nv/test/work-matrix.test.ts` once.
- [x] Run `bun nv work-matrix` once on Windows and once with `--linux`, each with `run_in_background`
  and its output in a file under `.agent-tmp/`. Write both tables into `## Handoff` § *State*, with each
  run's wall time and every count that differs between the two platforms. Set the timeout of the check
  `complete` from the wall time, as § *Where it runs* says.
- [x] `looper goal context add work-matrix tools/nv/cmd/work-matrix.ts --stage 4`.

### 2. the compile line counts parses in every build, stat calls, store reads and writes and files placed, for every command and the editor

**Does:** § *The counters* and § *A compile's counts are its own*, for the CLI commands and the
editor.

**Split:** an `Explore` subagent first lists every `metadata`, `symlink_metadata` and `read_dir` call
on the compile path of `crates/nvs-cli/src/` and `crates/nvs-hir/src/`, and every place compile work
runs on another thread there (`thread::scope`, `spawn`), as `file.rs:NN` with one line each.

- [x] `crates/nvs-diagnostics/src/work.rs:40` and `:63`: the kinds `Stat`, `StoreRead` and
  `StoreWrite`, and `Parsed` moved into `FileWork` with its `Sub`, `AddAssign` and `Display` (new names
  after `visited`); the module doc's table and cost; the test
  `a_delta_counts_parses_stats_and_store_reads_and_writes` beside `:225`.
  `rule:testing/bench-counters`.
- [x] `crates/nvs-syntax/src/parser/mod.rs:697`: the parse counts in every build.
- [x] `crates/nvs-cli/src/script.rs:4292` and `:4463`, `crates/nvs-cli/src/reload.rs:853`,
  `crates/nvs-cli/src/whole.rs:301` and `crates/nvs-cli/src/cache/per_file/manifest.rs:349`: each stat
  counts `Stat`, and so does every other site the `Explore` list names.
- [x] `crates/nvs-cli/src/cache.rs:750`, `:810` and `:863`: `StoreRead` and `StoreWrite`.
- [x] `crates/nvs-cli/src/cache/per_file.rs:113`, `:819` and `:1209`: `placed_files` on `Work`, counted
  by both placements.
- [x] Each fan-out the `Explore` list names, `crates/nvs-cli/src/cache.rs:2131` among them, returns its
  thread's delta and the compile adds it. The `Explore` list found no thread on the compile path
  of either crate. `nvs_diagnostics::work::counted` and `add` are the means for one that comes.
- [x] `crates/nvs-cli/src/main.rs:965` and `:986`: the `compile:` line prints `placed_files=` beside
  `functions=`; `crates/nvs-cli/src/main.rs:4343`: a `--watch` pass's line also prints `lowered=`,
  `functions=`, `reused=` and `emitted=`, as `nvs test --count` does. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/src/document.rs:1391` and `:2327`: the editor's `Work` gains `lowered`, the files
  `copy_warnings` lowered, and `crates/nvs-lsp/src/counting.rs:8` prints it.
- [x] The tests of the checks `count-line` (`crates/nvs-cli/tests/whole_hit.rs:253`, beside
  `an_unchanged_test_build_and_server_start_parse_no_file`), `watch-count`
  (`crates/nvs-cli/tests/test_watch.rs:250`) and `editor-count` (`crates/nvs-lsp/tests/walk.rs:489`),
  each run once by name. A test that reads the `compile:` line and breaks on the new fields is updated.
- [x] `docs/rules/testing/bench-counters.md:44`: the paragraph names the new counts and says `parsed`
  is counted in every build. Then `bun nv rules --render`.

### 3. the server's records carry the same counts, a stopped compile is counted, and the step times print when asked

**Does:** § *The server's count output is its records* and § *The step times are for diagnosis only*.

**Split:** none.

- [x] `crates/nvs-cli/src/script.rs:569` and `:3188`: `Rechecked::Swapped` carries `parsed`, `stat`,
  `store_reads`, `store_writes` and `placed_files`, read as the compile's delta.
- [x] `crates/nvs-cli/src/reload.rs:1236` and `:1161`: `program reloaded` and `program loaded` print
  them; `program loaded` prints `why` with `whole=miss`, passed from `crates/nvs-cli/src/script.rs:1971`
  and `crates/nvs-cli/src/serve.rs:804`. `crates/nvs-cli/src/whole.rs:479` keeps one wording of the
  cause for both.
- [x] `crates/nvs-cli/src/script.rs:778` and `:3211`: `Stopped` carries the work it did, and the caller
  writes `program compile stopped` at the `debug` level through `crates/nvs-cli/src/reload.rs:1149`'s
  `Reports`.
- [x] `crates/nvs-cli/src/steps.rs:1` (new) and `crates/nvs-cli/src/main.rs:352`: `NOVIS_STEP_TIMES`
  and the `steps:` line, timed in each of the three drivers (`crates/nvs-cli/src/main.rs:2646`,
  `crates/nvs-cli/src/script.rs:3188`, `crates/nvs-cli/src/runner.rs:2167`). Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] The tests of the checks `records` (`crates/nvs-cli/tests/incremental_reload.rs:593`, beside
  `the_reload_record_counts_lowered_emitted_and_placed_work`; the stopped compile made with the
  endpoint's `hold 1` line, never a clock; built as the unit tests of the check `stopped` instead,
  as § *What stage 3 settled* says), `why` (`crates/nvs-cli/tests/whole_hit.rs:253`) and `steps`
  (`crates/nvs-cli/tests/start_cost.rs:62`), each run once by name.
- [x] `docs/rules/config/a-reload-command-checks-now-and-waits.md:109` and
  `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:66`: the new fields, the stopped
  record and `why`. Then `bun nv rules --render`.

### 4. the matrix judges its bounds, the full matrix is recorded, and the floor holds what is true today

**Does:** § *The bounds*, § *Where it runs* and § *Where the measurements live*.

**Split:** none.

- [x] `tools/nv/cmd/work-matrix.ts:1`: the columns stages 2 and 3 added, `program compile stopped`
  summed into its scenario, `--complete`, `--max-flat <commands>`, `--order` and `--steps`, each in the
  module doc. `rule:programs/less-work-is-taken`, `rule:testing/perf-two-mechanisms`.
- [x] `tools/nv/test/work-matrix.test.ts:1`: each bound judged on fixed rows, one that holds and one
  that fails for each, with a `stat` per file allowed and a second `checked` not. Then
  `bun test tools/nv/test/work-matrix.test.ts` once.
- [x] Run `bun nv work-matrix --copies 1,16 --complete --steps` on Windows and with `--linux`, then
  `--max-flat serve`, `--max-flat run,check,test,watch,lsp` and `--copies 1 --order` once on Windows,
  each with `run_in_background`. `--complete` is green; fix the tool or the counter until it is.
- [x] `data/perf/work-matrix.md:1` (new): the full matrix, recorded with `--record`, both platforms,
  and which commands each of the three target bounds fails on today.
- [x] A command whose `body` and `comment` rows the run found flat gets a floor check in this goal's
  front matter, `flat-<command>`, with `floor: true` and `--max-flat <command>`. No command that
  failed gets one.

### 5. the commands page names the tool, and the website and the proofs are paid

**Does:** § *What the goal owes the website*.

**Split:** none.

- [x] `docs/agent/commands.md:571`: a section `## Every command's work, in one table` after *A checker
  change against a base build*, with the commands only, naming the tool's module doc as the home.
- [x] `docs/examples/tools/server/nvs-reload/about.md:1` and
  `website/src/content/docs/guides/production/deploy.mdx:60` reread for the record's new fields, and the
  page stamped with `bun nv site --stamp`.
- [x] `website/src/data/changes.json:1`: one `changed` entry, not breaking, for
  `tools:cli/nvs-check`, `tools:cli/nvs-run`, `tools:cli/nvs-test`, `tools:server/nvs-serve` and
  `tools:server/nvs-reload`: what `--count` and the server's records now count, written to
  AGENTS.md § *Text an end user reads*.
- [x] `bun nv proofs --owed --goal work-matrix` names nothing; each proof it names is paid first.
  `rule:testing/feature-proofs`, `rule:testing/every-change-reaches-the-website`.

### 6. the goal is verified once, and every failure is fixed

- [x] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, over the changes entry and
  every page the goal stamped, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 5 are done, and stage 6's newcomer review is green. The gate's first `looper verify`
was red in 8 binaries, all fixed and committed in one pass (`a26fafdccc` to `01481a5861`):
`check_command` reads the new count columns and skips `why`; `FoundClass` has a `NEEDS_NONE` row
and a `REFUSED` entry; `Core\Program::id`'s throw says "no case can reach this"; a third
conformance case asks `declaringClass`, `hasGetHook` and `hasSetHook`; the LSP `autoload` test
expects a requiring test file to borrow its folder's map (the rule `93cc814d2a` landed); the agents
chapter's prose no longer names `strlen`, which `nvs agent find` indexed; six corpus files are
formatted and the site rendered and stamped. The shedding test's overshoot was a real torn read:
each core's gauge now publishes its memory with its connections in one atomic,
`held_with_connections` (`crates/nvs-runtime/src/budget/gauge.rs`). Each fix was rerun by name, green.

The second `looper verify` was red in six `nvs-cli` binaries, each "failed beside the other test
binaries and passed alone" (`.agent-tmp/verify-test.log`): `zero_growth`
(`every_reload_kind_grows_nothing`: "a stopped compile" grew 178,028 bytes once, readings flat
before and after), `whole_hit` (`a_server_start_that_misses_its_manifest_names_why`: no
`program loaded` in 60 s), `live_config` (four cases, no reload logged in 30 s, `:346`),
`live_edit` (`a_reverted_edit_is_answered_from_the_unit_already_compiled`, `:211`),
`serve_isolation` (`a_flood_of_malformed_requests_is_survived_and_every_byte_comes_back`:
`nvs_tasks_in_flight` stayed at 13, `:614`) and `capture_window` (`:369`, records not within 60 s).

### Next

Fix the six load reds' causes, never a longer bound; then `looper verify` once.

- `zero_growth`'s "a stopped compile" (`crates/nvs-cli/tests/zero_growth.rs:760`) is the likeliest
  to be this goal's: stage 3 added the `program compile stopped` record and carries `FileWork` out of
  `Stopped` (`crates/nvs-cli/src/script.rs`, `Reports::stopped` in `crates/nvs-cli/src/reload.rs`).
  A one-time 178 KB step looks like something made on first use when a stop first happens under
  load. Reproduce under CPU load (playbook: busy shell loops beside the test).
- `serve_isolation`'s flood and the gauge change (`01481a5861`) touch the same shedding: check
  whether `crates/nvs-server/src/shed.rs`'s readers of `held_between_requests` now tear inside one
  gauge (it reads `whole - held`, two atomics), and move them to `held_with_connections`.
- The reload and record waits (`whole_hit`, `live_config`, `live_edit`, `capture_window`) may be
  one cause: the watcher missing an event under load, as `work-matrix`'s `unload+body` finding
  shows. Run each under load before deciding.

Then `bun nv close --goal work-matrix`, `bun nv verify --doc` and `bun nv ci --check` before `DONE`.

### Backlog
