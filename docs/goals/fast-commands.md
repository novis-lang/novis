---
looper: 1
title: "an unchanged program starts without a check, an edit checks only what it reached, and every nvs command has a counted bound"
summary: "Reached when nvs run, nvs test, nvs build --compile and a server start of an unchanged program parse, check and lower no file, an edit to one method body checks and lowers only that file, a stored result equals a fresh one after every kind of change, and every nvs subcommand on a large program stays within its counted bounds."
context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/cache.rs, crates/nvs-cli/src/cache/per_file.rs, docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md, crates/nvs-cli/tests/warm_start.rs]
stages:
  - id: 1
    title: "nvs run and nvs build --compile read the store's check records, and a large program is a test fixture"
    status: done
    context: [crates/nvs-cli/src/bundle.rs, crates/nvs-cli/src/phases.rs, crates/nvs-cli/tests/start_cost.rs]
  - id: 2
    title: "an unchanged program starts from one manifest of every read, and parses, checks and lowers no file"
    status: done
    context: [crates/nvs-cli/src/script.rs, docs/rules/packaging/autoload-probes-fold-into-the-cache-key.md, docs/rules/packaging/a-bad-cache-entry-is-a-miss-never-an-error.md, docs/rules/packaging/an-artifact-is-one-immutable-content-addressed-file.md]
  - id: 3
    title: "an edit checks and lowers only the files whose reads moved, and a record decodes only what its caller reads"
    status: done
    context: [crates/nvs-types/src/record.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-cli/src/check.rs]
  - id: 4
    title: "every nvs subcommand on a large program has a counted bound, and each one past it is fixed"
    status: done
    context: [tools/nv/cmd/start-cost.ts, crates/nvs-cli/tests/start_cost.rs, crates/nvs-cli/src/fmt.rs, crates/nvs-cli/src/code.rs, crates/nvs-cli/src/meta.rs]
  - id: 5
    title: "the rules say what a start reuses, and the website says what got faster"
    status: open
    context: [website/src/data/changes.json]
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: run-reads-records
    stage: 1
    name: "a warm nvs run and a warm nvs build --compile of an unchanged large program check no file, and a warm run reports and runs what a cold one does after every kind of edit"
    run: [cargo, test, --test, warm_start]
    tests: [a_warm_run_checks_no_file, a_warm_compiled_build_checks_no_file, a_warm_run_reports_what_a_cold_one_does_after_every_kind_of_edit]
    timeout: 1800
  - id: whole-hit
    stage: 2
    name: "an unchanged run, test, compiled build and server start parse, check and lower no file, every kind of change misses, a hit prints the warnings and renders a runtime error as a cold start does, and a bad manifest is a miss"
    run: [cargo, test, --test, whole_hit]
    tests: [an_unchanged_run_parses_checks_and_lowers_no_file, an_unchanged_test_build_and_server_start_parse_no_file, every_kind_of_change_misses_the_whole_hit, a_whole_hit_prints_the_warnings_a_cold_run_prints, a_runtime_error_after_a_whole_hit_renders_as_after_a_cold_run, a_bad_manifest_is_a_miss]
    timeout: 1800
  - id: edit-cost
    stage: 3
    name: "a body edit checks and lowers only its file, a surface edit checks only the files that read the moved row, a warm nvs check lowers no unchanged file, and an unchanged file's record decodes no expression table"
    run: [cargo, test, --test, warm_start]
    tests: [a_body_edit_checks_and_lowers_only_its_file, a_surface_edit_checks_only_the_files_that_read_it, a_warm_check_lowers_no_unchanged_file, an_unchanged_file_decodes_no_expression_table]
    timeout: 1800
  - id: command-bounds
    stage: 4
    name: "every nvs subcommand on the large fixture, warm and after a one-file edit, stays within its counted work"
    run: [cargo, test, --test, start_cost]
    tests: [a_small_program_starts_within_its_counted_work, every_command_on_a_large_program_stays_within_its_counted_work, an_edit_to_a_large_program_stays_within_its_counted_work]
    timeout: 1800
  - id: proofs
    stage: 5
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, fast-commands]
    timeout: 1800
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, fast-commands]
    timeout: 900
---

# an unchanged program starts without a check, an edit checks only what it reached, and every nvs command has a counted bound

## Why

`nvs run` checks the whole program on every start and keeps nothing of that check for the next one. A
script that reaches a large program pays about a second before its first statement. A script that a
commit hook or a scheduled job runs pays it every time. A script that reaches no class of the program
starts in tens of milliseconds, so the cost is all front end.

Reproduced on the release binary of 2026-12-09 with ten renamed copies of `apps/registry/src`: 361
files, about 700 classes, 100k lines. The script reached every class and ran none of them. The loop
was building at the same time, so the times are a note and the counts decide.

| warm, nothing changed | release time | files checked | files lowered | functions compiled |
|---|---|---|---|---|
| `nvs run` of a one-line script | 55 ms | – | – | – |
| `nvs check` of the large script | ~560 ms | 0, from records | – | – |
| `nvs run` of the large script | ~720 ms | 361 | 361 | 0 (3,368 reused) |

There are four causes:

1. **`nvs run` reads no check record.** `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`
   says `nvs run`, `nvs test` and a server start read the same records. `nvs run` enters through
   `front_end_extended` (`crates/nvs-cli/src/main.rs:1026`), which passes no session and no store, so
   every run checks every file. `nvs build --compile` takes the same path (`crates/nvs-cli/src/bundle.rs:366`).
   `nvs test` (`main.rs:3585`) and the server (`crates/nvs-cli/src/script.rs:2749`) do read records.
2. **Reading records still costs most of a check.** A warm `nvs check` that checks 0 files still parses
   every file and decodes every record whole. It also lowers the whole program again for its copy and
   form warnings (`main.rs:1562`). That is about 2.1M allocations and 270 MB allocated in the
   `collection` and `check` phases. The rule gives a record as about 10 KB for a 220-byte file.
3. **A run lowers every file on every start** (`lowered=361`), even when every function's code comes
   from the store. The rule says so itself: a stub holds no instructions, so after an edit the whole
   program is lowered once, and a production compile always lowers every file.
4. **Other commands were not measured on a large program.** On the same tree, `nvs fmt --check` of
   350 files took about 2.4 s, and `fmt::run` formats one file after another (`crates/nvs-cli/src/fmt.rs:159`).
   `nvs code outline` of one file took 1.2 to 2.9 s. `nvs check <folder>` (`main.rs:1779`), `nvs meta`
   (`crates/nvs-cli/src/meta.rs:224`), `nvs agent` (`crates/nvs-cli/src/agent.rs:2814`) and the
   configuration's entry check (`crates/nvs-cli/src/config.rs:1716`) keep no session either.

A run after a one-line body edit took about 1.0 s against 0.7 s with no edit, and compiled no new
function on that edit. A report of 3 s after an edit did not reproduce at this size. Stage 3 measures
it again with counts.

## Standing decisions

**A, B and C in one goal, then the sweep D (the user's call, 2026-12-09).** A connects every caller to
the per-file records. B adds a whole-program shortcut on top of them. C makes the per-file path cheap
after an edit. D bounds every subcommand. The user also placed this goal third on the chain, behind
`heap-corruption-guards`, because security outranks speed.

**The whole-program manifest (stage 2).** It is one more store entry beside the compiled unit, written
by the same atomic rename (`rule:packaging/a-writer-publishes-by-one-atomic-rename-and-never-a-lock`)
and behind the same header and checksum (`rule:packaging/an-artifact-is-a-relocatable-object-behind-a-self-describing-header`).

- **Its key** is the entry's canonical path, the command kind (`run`, `test`, `build`, `serve`, as
  `per_file::program_name` already separates them, `crates/nvs-cli/src/cache/per_file.rs:317`), the
  configuration and extension digest (`rule:config/the-extension-set-is-in-every-unit-key`), and the
  environment hash, which covers this build of `nvs`. A new `nvs` binary never reads an old manifest.
- **It holds** every read the front end and the lowering made, in order: each file's canonical path and
  BLAKE3 digest of its text, each autoload probe and each probed miss
  (`rule:packaging/autoload-probes-fold-into-the-cache-key` already records these for the unit), each
  scanned folder's sorted listing digest, and each `package.toml` and `nvs.toml` the start read. It also
  holds the compiled unit's key, the runtime tables the run reads from `Checked` and the lowered program
  (routes, commands, layouts, descriptors), and the rendered warnings of the check.
- **The check of a manifest reads and hashes every file it names, and never trusts a size or a
  modification time.** On Windows the clock is coarse, and a same-size edit within one tick would
  otherwise run old code. Hashing 3 MB of source costs a few milliseconds. The bytes read for the hash
  become the run's source map, so a runtime error renders as it does after a cold start.
- **A hit** loads the unit by its key, prints the stored warnings exactly as a cold start prints them,
  and runs. **Any difference is a miss** and takes the per-file path of stage 1, which writes a new
  manifest. A manifest that fails its checksum, is truncated or names another environment is a miss
  and is deleted (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`).
- **No manifest is written for a program with an error**, so a hit never skips an error.
- **These starts take the per-file path and never the manifest:** `--dump-ir`, `--dump-asm`, a run
  under `nvs dap`, a fault-injection run, a run whose `[debug] mode` lets coverage start, and
  `nvs check`, which is the authoritative report. Each of these needs the lowered program or the full
  diagnostics. A later goal may store what one of them needs.
- **A `--count` run reads the manifest like any other start** (decided in stage 2, replacing an
  earlier bullet that excluded it). The count is the only proof a hit did no work, and the acceptance
  tests read it. A hit's `compile:` line prints `whole=hit` first and counts what the start did:
  `tokens=0 nodes=0 names=0 exprs=0 ir=0`, its file-system work, `records=0 checked=0 lowered=0`
  and the code generator's `emitted=0`. A miss prints `whole=miss` and the per-file path's line. A
  ledger read from a warm `--count` run moves to these zeros, which is the gain the goal is for.
- **Security.** The manifest lives in the store, which already holds code the process runs, behind
  the store folder's owner check (`cache::from_config`, `crates/nvs-cli/src/cache.rs:1398`). It adds
  no new trust: a person who can write a manifest can already write a unit. No daemon, no socket and
  no file in the project.
- **Memory.** Nothing extra in a running process: the hashed texts are the source map a cold start
  holds anyway. On disk, a few KB per entry, command kind and configuration, removed by the store's
  eviction like any entry. It grows with programs, never with runs.
- **Speed.** A hit costs the bare start (55 ms on Windows) plus reading and hashing the program's files
  and loading the unit. The count line of a hit shows `tokens=0 checked=0 lowered=0 emitted=0`.
- **Declined:** a manifest trusted by size and modification time (it runs stale code after a fast
  same-size edit); a resident process that keeps the check between runs (the rule already declines a
  daemon); a manifest in the project folder (the project is untrusted input, as the editor's index file
  is, `rule:ide/the-index-is-incremental-and-persistent`). If an implementation forces a choice these
  bullets do not cover, the safe default is a miss.
- **Its payload and place (decided in stage 2, pinned by `tests/whole_hit.rs`).** The payload opens
  with the magic `NVSM` after the store's 78-byte header. Its key is not its content, so a miss
  replaces it by the same rename, as the hint is replaced, and one manifest exists per entry, command
  kind and configuration. The `compile:` line of `nvs run`, `nvs test` and `nvs build --compile`
  carries `whole=`, and a server's `program loaded` record carries `"whole":"hit"` or `"miss"`.
- **A hit builds no `Checked` and no lowered `Program` (decided in stage 2).** It stores what
  `run_run` reads after the unit as the runtime values the crossing already returns: the routes
  (`nvs_types::crossing::runtime_routes`), the commands (`runtime_commands`), the program id's unit
  digests and grants, the query and copy sites (`script::query_sites`, `script::copy_sites`), and
  what `runner::UnderTest::new` reads (`runner.rs:1641`: `directory`, `request`, the entry's file).
  The source map is rebuilt from the hashed texts. A value with no codec gets one beside the
  manifest's. A program with a value the codec cannot write takes the per-file path, never a guess.
  Cost: on disk, the size of those tables per manifest; in memory, nothing a cold start does not hold.
- **The manifest's layout (decided in stage 2, `cache/per_file/manifest.rs`).** Every read is one
  list: a path with `absent`, `source` (its text goes into the source map, in map order) or `file`
  (another file, such as a `package.toml`) and its digest. So a probed miss, a missing `require`
  target and a grants file share one check. Scanned folders hold the digest of their listed names.
  The key is the canonical entry, the kind and the store's environment; grants are not in that
  environment, so each `package.toml` the start read is a `file` read. Two sections are opaque to
  the codec. `tables` is `nvs_types::record`'s format over the source files in read order: the
  route and command tables (both have codecs), `links_absolutely`, `module_links`, `request`,
  `directory`, the warnings as `Diagnostic` values (rendered on a hit as a cold start renders them,
  so colour and paths match), and the query and copy site rows. `program` is the load view below.
  A payload that does not decode is a miss, and the next cold start replaces it.
- **A hit still needs a load view of the lowered program (found in stage 2).** The unit's loader
  reads the `Program`, not only the code: `warm_list` places functions in `program.functions`
  order, and `Descriptors::of` reads its classes, shape codecs, enums, statics and copies, and
  numbers constant arrays from its functions (`ConstantSlots::of`). So the manifest's `program`
  section is the linked program with every function as a stub, written by `nvs_ir::stored`'s codecs,
  which already write `Function`, `Stub`, `Class` and `ConstantRecipes` for the lowered parts. A
  hit decodes it in place of lowering: `lowered=0`, and no expression table is read. A program
  whose load view does not encode, or whose functions lack a stub, writes no manifest.
  Cost: on disk, about the size of the program's lowered parts per manifest; in memory, the stubs a
  server under `[opcache] incremental` already holds for the same program.

**A hit hides the same secrets and names files as a cold start does (decided in stage 2,
`crates/nvs-cli/src/whole.rs`).** The check hides each `secret` literal from a warning's snippet
by the source map's concealed spans, so `tables` stores those spans and a hit applies them again.
A hit with no spans would print a secret a cold start hides, and security outranks the bytes. The
reads are keyed by canonical path, and `tables` stores the working directory and the entry as
typed: a start with another pair misses, so a hit never prints file names a cold start from here
would not. Cost: one span per `secret` literal and two strings per manifest.

**A manifest reads each configuration file, and a scanned folder only where a program scans
(decided in stage 2).** The store's environment covers the configuration's extension set and
backtracking policy, which are all a check reads from it. Each file a configuration key came from
(`whole::Config`, the snapshot's `origins`) is still a `File` read, so any `nvs.toml` edit misses.
Cost: one hash per configuration file per start. A folder's files are listed only where the
program calls `implementing<T>()` or links a route table, so a new file in a folder nothing scans
changes no program and keeps the hit. `whole_hit`'s changes case calls `implementing` for that.

**The rule's Declined item is restated, not reversed.** `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`
declines "a record of diagnostics alone, with a whole-program fallback" as a replacement for per-file
records. The manifest sits on top of the per-file records and holds more than diagnostics. Stage 5
rewrites the Declined item to say so, and the rule's title stops saying a warm hit never skips the
front end.

**After an edit (stage 3).** Parsing every file stays: the rule's Declined item "skipping the parse of
an unchanged file" holds, because other files' reads compare against its rows, and the parse runs on
every core. What changes:

- A record is split so a caller decodes only what it reads: its reads and row hashes first, then its
  diagnostics, then its expression table. An unchanged file whose lowered part is in the store needs
  no expression table. The record's `FORMAT` moves (`crates/nvs-types/src/record.rs:80`).
- A start after an edit lowers only the files whose lowering key moved. The stage's first item finds
  why the emit needs every stub's instructions today. If the emit truly needs the IR of every
  function, the lowered part stores each function's IR. That costs disk about the size of the IR per
  file, and memory only for the files a start lowers.
- `nvs check`'s copy and form warnings of a file whose reads did not move come from its record, so a
  warm `nvs check` lowers no unchanged file (`main.rs:1562`).
- A production compile (`[opcache] incremental` off) also reads lowered parts. It already reads code
  from the store, and the stub's key is the same.

**A run after an edit links stored parts, and a surface edit still lowers every file (decided in
stage 3, `cache::record::Parts`).** The emit needs a stub's instructions only where its code
record fails. On that failure `run_run` lowers the whole program once more, which is the safe
default. A lowering key still hashes every row of the program, so a surface edit lowers every
file, and the emit reuses every function whose IR did not move. Declined for now: a lowering key
over only the rows a file's lowering reads, which needs the lowering's own reads recorded per
file. Cost: on disk, the part of each file a run lowered; in memory, one path per file until the
parts are written.

**A record's parts are what the compare reads, then the output, then the expression facts
(decided in stage 3, `FileOutput::encode_parts`, `graph::Stored`).** The compare of a file's
reads reads its `uses` as well as the read hashes, so the first part is the reads and the `uses`,
not the diagnostics: no caller reads diagnostics without the rest. The graph keeps a seeded output
encoded and decodes it only where no read moved, so a file checked again costs no decode, and
`records=` counts the records decoded. The expression table's per-span facts are the third part
(`FORMAT` 4, `ExprTypeTable::put_rows` and `put_facts`, each an exhaustive destructuring), and
still decode with the output. The rows are 30 fields: what a pass over the whole program, the
lowering of any file or the runtime reads by a class label or by iterating (codecs, tests,
property tables by class, delegations, routes, commands, `callable_values`, `shape_codecs`,
`setting_names`, `revocable`). The facts are the other 38, each looked up by a span. A fact
missing at a lookup gives silently wrong code, so a file's facts are skipped only for a file
the run does not lower. Cost: per seeded file, its encoded output until a request decodes or
drops it.

**Where the facts are read (found in stage 3, before the deferral).** `nvs_ir::lower_program`
reads one program-wide table, and a lent body is cloned from the callee's IR
(`ownership/lent.rs:154`), reading no table. So a file that lends a body needs no facts of its
own decoded: only the files a run lowers do. Two readers of the facts are whole-program and
must be served first: `callables::resolve` in the check's `after_walk` iterates `entries` for
the tested types (`ExprTypeTable::tested_types`), and a whole lowering (the stub record's
fallback in `run_run`, `nvs check`'s copy and form warnings, and the editor) reads every file's.
So the deferral is: the tested types become a row a file's walk records, the program table
folds a file's rows at the check and its facts on request (`absorb` split the same way), and
every caller that lowers whole, or that is the editor, asks for every file's facts. Only
`run_run`, a server's compile and `nvs build --compile` ask for the files whose lowering key
moved. `runner::mutation` iterates `method_labels` (a fact) but always starts cold.

**The facts are decoded before the fold, on a list the caller gives (decided in stage 3).**
`Checked`'s interner is an `Arc` shared with the kept session (`main.rs:881`), so a decode
after the check would clone the whole interner, and the session's kept output would stay
without facts: a later lowering in a kept session would then miss them silently. So the graph
decodes facts only inside a request, before `check_program_partial` clones each kept output
into the program table (`check.rs:409`):

- `Graph::check` takes which files need facts: every file by default, which is what the
  editor, `nvs check`, `nvs test` and every whole lowering pass. `run_run`, a server's compile
  and `nvs build --compile` pass the files whose lowered part the store does not have under
  the file's lowering key. The key needs the program's rows digest, which the request has
  once its `Surfaces` are built (`graph.rs:413`), so the caller gives a predicate over the file
  and that digest, and `cache::record::lowering_keys` computes the key inside it.
- A decoded output whose facts are not wanted keeps them encoded beside it (`Stored`'s
  `facts`, moved onto the kept output), and its kept output has rows only. A later request
  that wants them decodes them into the kept output first, with `absorb_facts`, so the program
  table it builds has them.
- The fallback, where no part is reused or a stub's code record fails and `run_run` lowers
  the whole program, completes the facts first (`main.rs`'s `complete_facts`, decided in
  stage 3 in place of a second front end, which would print the warnings twice). The run
  drops its `Checked`'s handle on the interner, `Graph::take_pending_facts` decodes every
  pending fact into the session's interner and kept outputs without a copy, and the run
  takes the interner again and folds the copies into its table with `fold_facts`. A late
  fold places those entries after every other file's, and the lowering finds an entry by its
  span, so the order does not change the code.
- The lowering reads exactly the parts the check found (`cache::record::Found`, carried in
  `Looked::parts`). `Parts::lower` reads no other parts, and lowers whole where the keys
  differ, so no file it lowers lacks its facts.
- **The concealed spans are a program row (decided in stage 3, `ExprTypeTable::concealed`).**
  The concealment of `secret` literals read every file's local scopes, which are facts. Now
  each walked file computes its spans from its own output and the signature pass's property
  initializer types (`redaction::secret_literals_of_file`), and the front end conceals from
  the row on every path, whether or not the check reported anything. A file's answer reads
  only its own output: a binding is declared in the body that has it. A file whose output
  has no type that carries `secret` is not walked. Cost: one span per `secret` literal per
  record, and on a cold check one pass over each file's entries and locals.
- **A link site carries its call (decided in stage 3, `links::take_calls`).** The link check
  after the walk looked up each site's call by span, a fact, so a pending file would lose
  its link errors and its route links. Each file's walk copies the call into its sites. A
  late fold (`fold_facts`) keeps an entry the check recorded over one of the file's spans
  after the walk, as the later recording wins the lookup. Cost: one copy of the call per
  link site per record.
- A kept output with pending facts is never encoded into a record: its facts part would be
  empty. The record writer skips such an output (its stored record is still current).
- `records=` stays the records decoded; a new `facts=` field counts the files whose facts were
  decoded, which `an_unchanged_file_decodes_no_expression_table` reads.
- **No pass after the walk reads a per-span fact (audited in stage 3).** `test_inherit::merge`
  reads the test rows, `record_pipeline_slots` the constructor accesses, the five `derive`
  passes the codec rows, and `callables::resolve` the tested types, the property types and
  the callable values: all rows. `record_property_types`, `record_secret_returns` and the
  route, command and revocable records read the signatures and write rows. The
  conformance (`callable_conformance`) and the property default types are facts the program
  table gets after the walk, and a file's own part of them is empty, so a late fold adds
  nothing. Before the lowering, `run_run` and a server read only rows (`routes`,
  `commands`, `runtime_routes`). The editor, `nvs test` (`runner::reach` reads
  `method_label`) and `nvs check` ask for every file's facts.
- **A server holds its lent graph until the lowering ends, where its check found parts
  (decided in stage 3, `script::Held`).** A server gives its session back after the check,
  but only the session decodes pending facts, and the code generator's fallback to a whole
  lowering is known only after the emit. So a compile whose check found lowered parts in the
  store keeps the session through its lowering and its code generation, and gives it back on
  every path. Such a check runs only where no lowering is kept in memory: the first compile
  of a program in a process. A lowering that does not read exactly the found parts decodes
  every file's facts first. Cost: on that compile, another program's compile waits for this
  one's code generation as well as its check. Declined: lending the session again for the
  fallback, since another compile may have decoded the facts into its kept outputs or moved
  the interner in between, and the lowering would then miss them silently.

Cost: per seeded file whose facts are not wanted, its encoded facts until a request wants
them. Declined: a decode after the check into `Checked`'s interner, for the reasons above.

**The large fixture.** One template folder, `crates/nvs-cli/tests/fixtures/large/`, written in neutral
names (`Shop`) and in the shape a framework has: an autoload prefix, about twenty classes with
inheritance, interfaces, generics, closures, a route and a command. A test copies it K times under
namespaces `Shop1` to `ShopK` into a temporary folder, with an entry script that reaches every class and
runs none. The tests use K = 20, so a debug build runs them in seconds. `bun nv start-cost --large`
copies the same template with K = 100 for release timings. The template folder is the one home, and
each copier is a few lines.

**Counts decide, times are a note** (`rule:testing/perf-two-mechanisms`, `rule:programs/less-work-is-taken`).
Every bound is a count from the debug `--count` line. The count line gains `whole=hit|miss` and
`records=` (records decoded). A command's bound is the count of what it must read, never a figure
measured once and padded.

**The sweep (stage 4) covers these commands, each warm and after a one-file body edit:** `run`,
`check <file>`, `check <folder>`, `test`, `build`, `build --compile`, `fmt`, `fmt --check`,
`code outline`, `code show`, `code refs`, `doc`, `meta <entry>`, `ast`, `config check`, a server start
to its first answer, `reload`, and `lsp` start (`bun nv lsp-start` already measures it). A command whose
counts grow with files it does not need to read gets a fix item in the same stage. A fix that needs a
design across crates becomes a new goal right behind this one, and the bound stays at the count today
with a comment naming that goal.

**`nvs test` reads the manifest under `test` (decided in stage 2, `runner::Suited`).** The suite
reads a `Suited`: the source map, the test classes (`runner::TestClass`, which has a codec), the
crossed route table and what `UnderTest` reads. A cold start builds it from `Checked`, and a hit
from the manifest, whose `tables` section ends with the test classes (empty for `run`). The test
unit's key is `cache::listed_key` over `cache::test_program_source`. These start cold and write
nothing: coverage, `--mutate`, `--since`, a `<file>:<line>` selection, `--update`, the debugger
(`runner::reads_whole`), `--watch`, which keeps its own session, and a folder of programs, whose
generated entry is in memory and has no file a later start could hash. Cost: one copy of the test
rows per run, and the route table is now crossed once per suite where it was crossed twice.

**`nvs build --compile` reads the manifest under `build` (decided in stage 2, `bundle::bundled_sources`).**
A build compiles no unit, so its manifest names none (`unit` all zero) and has an empty load view.
`whole::unchanged` is the check a build needs: every read, the tables and the source map, and no
unit. `Tables::bundled` is each carried file's path in the bundle's order. A carried file that is
not a source file is a `file` read, and each folder `AutoloadMap::enumerate_listings` listed is a
listed folder, so an edit to it or a new file in it misses. A hit takes source texts from the map
and reads each other carried file again, as a cold build does. Its `compile:` line is the run's
hit line with `functions=0 reused=0 emitted=0`. Cost: one path per carried file per manifest.
`warm_start`'s warm run and build cases name the entry `./app.nvs`, so they miss the manifest and
still count the per-file records.

**A server hit places its code as its cold first compile does (decided in stage 2).** Under
`[opcache] incremental` the store keeps the code under the "placed per file" key
(`cache::unit_for_kept`, `cache.rs:1327`), and `cache::listed_unit` refuses it. So a server hit
calls `per_file::warm_list(view, cache, key, keep)` with that same key and keeps the `Kept` it
returns (`Compiler::keep`), so a reload reuses the code in memory. A hit keeps no lowering: the
first compile after it reads each file's lowered part from the store, as a new process does. The
filter `kept.is_none()` at `script.rs:2922` becomes "the kept unit holds no lowering". A hit is
taken only where the cold compile would not lower the whole program anyway: not under the
debugger, not with coverage counted (`self.counts`) and not under the type checks. Declined: a
hit that keeps nothing, so a reload after it places every function again; it saves no work a
cold start does and costs the first reload its reuse.

**A server's manifest keeps its trace, and is written after the swap (decided in stage 2,
`whole::Served`).** The compile table keys a unit by the program digest and the probe hash, and
its check reads each file, probe and listed folder the compile read. So `tables` ends with the
cold compile's `Trace` without stamps: the program digest, each probe and its answer, each read
with its digest, and each listed folder's names. A hit recomputes the probe hash from them, and
its first check reads each file again and stamps it. A server reads manifests only where serve
sets `Compiler::reading_manifests`, with the configuration files its boot read, so a `spawn
script` child of a server reads them too and no other host does. The manifest is prepared in the
compile and written in `store_after_swap`, after the unit's list, so a swap waits on no disk
write. A kept warm list now also keeps the code records stored beside it, so the first edit
after a warm start emits only the functions that moved. Cost: on disk, one path and digest per
read per server manifest; in memory, one path and digest per configuration file per process.

**`nvs check`'s copy and form warnings are one store entry per program (decided in stage 3,
`cache::warnings`).** The ownership pass reads the callees' bodies across files, so no file's
part of the warnings is its own, and the graph already declines a fold of per-file parts. So the
store keeps the copies, the forms and the rest of one program under a key over every file's
canonical path and text in order, the hash of every row and the check's configuration digest:
the inputs the graph keys them by in memory (`Graph::copy_warnings`). The key is known once the
rows are, inside the check's `wanted` callback, so a hit wants no file's facts and lowers no
file. Any edit moves the key, and the check lowers the whole program once and stores them again:
the stage's "lowering runs only over files whose reads moved" is declined for these warnings,
for the graph's reason. `--count` gains `lowered=` for `nvs check`. Cost: on disk, one entry per
program and configuration, about the size of its warnings; on each check, one hash of every
file's text. Declined: per-file warnings, which would need each function's reads of other
files' bodies recorded.

**Every command is counted by one `work:` line (decided in stage 4, `nvs_diagnostics::work::totals`).**
Most swept commands have no `--count`, and the thread-local counts miss work on worker threads. So a
debug build also sums every counted call into process totals, with two new kinds, `parsed`
(`nvs_syntax`'s `parse_all`) and `walked` (`nvs_types`'s `walk_file`). Under `NOVIS_COUNT_WORK`, a
debug `nvs` prints them as `work:` when any command ends. A release build keeps no totals and
ignores the variable, so it adds no help text and no cost. Cost, in a debug build: one atomic add
per counted call. Declined: a `--count` flag on every subcommand, which adds help text a user reads
for a figure only the tests use.

**A program whose files load in another order keeps records of its own (decided in stage 4,
`main.rs`'s `front_key`).** A kept output is reused only where its file starts at the same
anonymous-function count, so a program that loads a shared file at another position checks it
again, and its records replace the other program's. `nvs test`'s scan and a folder's generated
entry load files in their own order, so the front key adds `scan` and, for a folder, the generated
entry's path. Cost: on disk, a second record per file a run, a test and a folder check all read.
Declined for now: a reuse that does not depend on the anonymous-function count, which needs the
type checker to number closures per file (`nvs-types`'s `start_seq`); two whole programs that
share a file in different orders still replace each other's records.

**The commands that read the checked program and run nothing read the store (decided in stage 4,
`main.rs`'s `front_end_stored`).** `nvs build --openapi`, `nvs meta --json <entry>`, `nvs doc` and
`nvs config check --program` read the configuration tree as `nvs run` does, type the program
against its extension set, and check with a session the store seeds. Before, they checked with no
extension, so a program that calls an extension did not check there; now it checks as it runs.
`nvs build --compile` lowers nothing, so `Looked::lowers_nothing` wants no file's facts. Cost: one
read of the configuration tree per command.

**The editor's index file keeps the autoload survey (decided in stage 4, `nvs_lsp::disk_index`,
`index.rs`'s `lenders_hold`).** Each lender is stored as its entry, the files its walk read and
declared, the read files that are not plain (`Lender::requiring`), its folder and its sites; its
map is built again from the sites. A load keeps them where no file is gone, new or left out of
the walk, and every changed file is plain now, was not a lender's entry, declaring or requiring
file, and is claimed by the map of each lender that read it. Only `nvs code` writes them; the
editor surveys through its open buffers and stores none, so a `code` call after the editor wrote
the file surveys once and stores them. A site's span keeps its source id, which no reader of a
lent site reads. Cost: on disk, the lenders' paths and sites per index file; in memory, nothing a
survey does not hold. Declined: keeping them under every read file's stamp, which a body edit to
any autoloaded class would move. Known bound: the survey and the stamps are taken a moment apart,
so a file edited in between keeps a stale lender until its next change.

**Lanes.** Stages 1, 2 and 3 share `main.rs`, `cache.rs` and `per_file.rs`, so they run in order.
Stage 4's fixes in `fmt.rs` and `code.rs` are disjoint from them but wait for the fixture. Stage 3
touches `crates/nvs-lsp/src/graph.rs`, which `editor-server-hardening` stage 2 also edits, so this goal
waits behind it on the chain.

## Stages

### 1. nvs run and nvs build --compile read the store's check records, and a large program is a test fixture

**Does:** gives every whole-program start the session and store that `nvs test` already uses, and adds
the fixture every later stage measures with.

**Split:** an `Explore` subagent lists every caller of `front_end`, `front_end_extended` and
`front_end_granted` with whether it passes a session, before the second item.

- [x] `crates/nvs-cli/tests/fixtures/large/` and a copier in `crates/nvs-cli/tests/support/` (or the
  folder the existing tests share helpers from): the template and the K-copy generator of § *The large
  fixture*. `rule:testing/perf-two-mechanisms`.
- [x] `crates/nvs-cli/src/main.rs:1026`: `front_end_extended` takes a `Looked` with a lean session and
  the store `cache::from_config` places, as `main.rs:3585` does. `run_run` (`main.rs:2268`) boots the
  configuration before the front end already, so the store is known there.
  `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`.
- [x] `crates/nvs-cli/src/bundle.rs:366`: `nvs build --compile` passes the same.
- [x] `crates/nvs-cli/src/main.rs:941`: the count line gains `records=`, and `crates/nvs-cli/src/phases.rs:1`
  documents it.
- [x] `crates/nvs-cli/tests/warm_start.rs:352`: `a_warm_run_checks_no_file`,
  `a_warm_compiled_build_checks_no_file` and `a_warm_run_reports_what_a_cold_one_does_after_every_kind_of_edit`,
  the last one built the way the existing check test is. Run once by name.

### 2. an unchanged program starts from one manifest of every read, and parses, checks and lowers no file

**Does:** builds the manifest of § *The whole-program manifest*, and every start that may use it reads it
first.

- [x] `crates/nvs-cli/tests/whole_hit.rs:1`: the six tests of the `whole-hit` check, written first.
  `every_kind_of_change_misses_the_whole_hit` covers a body edit, a same-size edit, a new file that
  shadows an autoloaded class, a new file in a scanned folder, a deleted file, an `nvs.toml` change, a
  `package.toml` grant change and another extension set. Their result before the fix goes in `### State`.
- [x] `crates/nvs-cli/src/cache/per_file.rs:1332`: the manifest's codec and its read path, next to
  `warm_list`, under the store's header and checksum. `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`.
  - [x] `cache/per_file/manifest.rs`: `Manifest` with `encode`, `decode` and `check`, `key`, `load`, `write`.
  - [x] `Kind::Manifest` for the `NVSM` magic.
  - [x] Four unit tests, run once by name, green.
- [x] `crates/nvs-ir/src/stored.rs:1`: the program's load view, every function as a stub with its
  classes, shape codecs, enums, statics and copies, encoded and decoded, and `Descriptors::of` and
  `warm_list` (`per_file.rs:1335`) run on the decoded view. A round-trip unit test on a lowered
  program whose classes have constant arrays.
  - [x] Codecs for a class's constants, attributes, codecs and defaults, and a stub's constant arrays.
  - [x] `Program::load_view`, `encode_load_view`, `decode_load_view`.
  - [x] `crates/nvs-codegen/tests/load_view.rs`, run once by name, green.
- [x] `crates/nvs-types/src/crossing.rs:25`: `runtime_routes` split so a hit crosses the route table,
  `links_absolutely` and `module_links` from the manifest's `tables`, with no expression table.
- [x] `crates/nvs-cli/src/cache.rs:1220`: `unit_for_counted` writes the manifest after a clean compile,
  from the reads the `Looked` collected and the probe trace the unit already records.
  `rule:packaging/autoload-probes-fold-into-the-cache-key`. (Written from `run_run` by
  `crates/nvs-cli/src/whole.rs`, where the check, the program id and the snapshot are in hand.)
  - [x] `whole::Tables` and its codec, the site tables split into rows, `SourceMap::concealed`.
  - [x] `whole::write` from the map's files, `Looked`'s missed, probed and listed, and
    `cache::listed_key`; called in `run_run` after the program id.
  - [x] A smoke run writes one `NVSM` payload.
- [x] `crates/nvs-cli/src/main.rs:2215`: `run_run` checks the manifest after the configuration boot and
  before `front_end_extended`. A hit builds the source map from the hashed texts, prints the stored
  warnings and runs the stored unit. The excluded starts of § *The whole-program manifest* skip it.
  - [x] `whole::hit` and `SourceMap::add_read`; `cache::listed_unit` loads the unit over the view.
  - [x] `run_run`'s tail reads `Started`, from the check or the manifest; `UnderTest::of`.
  - [x] `whole=hit` and `whole=miss` on the `compile:` line.
  - [x] Five of the six `whole_hit` cases green, run once by name.
- [x] `crates/nvs-cli/src/main.rs:3585` and `crates/nvs-cli/src/script.rs:2749`: `nvs test` and a server
  start read the same manifest under their own command kind. `crates/nvs-cli/src/bundle.rs:366` does too.
  - [x] `nvs test`: `runner::Suited` and `runner::Input`, the hit in `run_program_pass`, the write
    after the suite's compile, the test classes in `whole::Tables`. Smoke: warm `whole=hit`, zeros.
  - [x] `nvs build --compile` under `build`: `whole::unchanged`, `bundle::bundled_sources`,
    `Tables::bundled`. Smoke: warm `whole=hit`, the bundle runs; an edit misses.
  - [x] A server start under `serve`, with `"whole"` on `program loaded`.
    - [x] The manifest keeps what a server's `Trace` needs: the program digest
      (`cache::program_source`) and the probe hash.
    - [x] `Compiler::compile` (`script.rs:2764`) tries `whole::unchanged` before the front end,
      and builds `Compiled` and the `Trace` from it.
    - [x] Its code placed by `per_file::warm_list` with the cold compile's key, and kept.
    - [x] `whole::write` under `serve` after a clean compile; `"whole"` on `program loaded`.
- [x] Run `whole_hit` once by name, and add the release times of a hit and a miss on the K = 100 fixture
  to `### State` as a note.
  - [x] `cargo test --test whole_hit`: six of six green.
  - [x] `bun nv start-cost --large`: the flag, which copies the large template K = 100 times.
  - [x] The release times of a hit and a miss, as a note in `### State`.

### 3. an edit checks and lowers only the files whose reads moved, and a record decodes only what its caller reads

**Does:** makes the miss path proportional to the edit, as § *After an edit* says.

- [x] Measure first: on the K = 20 fixture, the debug `--count` line of a run after a one-line body edit
  and after a change to a method signature of a class many files extend. Write both lines to `### State`.
  If the reported 3 s case appears, it is an item of this stage.
  - [x] `a_body_edit_checks_and_lowers_only_its_file` and `a_surface_edit_checks_only_the_files_that_read_it`
    in `warm_start.rs`, run once by name, green.
  - [x] Both lines in `### State`.
- [x] `crates/nvs-cli/src/cache/per_file.rs:1332`: find why the emit needs every stub's instructions, and
  lower only the files whose lowering key moved, on the safe default of § *After an edit*.
  - [x] `cache::record::Parts` and `lowering_keys`, shared by `run_run` and the server's compile.
  - [x] `run_run` links stored parts, falls back to a whole lowering when a stub's record fails,
    and writes the parts it lowered.
- [x] `crates/nvs-types/src/record.rs:80`: the record in three parts, decoded on demand, `FORMAT` moved.
  `crates/nvs-lsp/src/graph.rs:263` seeds a lean session from the first parts only.
  - [x] The reads and `uses` first, the output second (`FileOutput::encode_parts`), `FORMAT` 3.
  - [x] The graph keeps a seeded output encoded and decodes it only where no read moved
    (`graph::Stored`); `records=` counts the records decoded.
  - [x] `crates/nvs-types/src/expr_table.rs:61`: the table's codec split into program rows and
    per-span facts, each field named by an exhaustive destructuring; the record's third part.
  - [x] The tested types a row (`ExprTypeTable::tested_types` reads `tested`), and `absorb`
    split into `absorb_rows` and `absorb_facts`; `FORMAT` 5.
  - [x] The facts decoded only for the files a run lowers, as § *The facts are decoded before
    the fold* says, and a count of facts decoded.
    - [x] `Graph::check_wanting` keeps unwanted facts encoded (`Pending`) and folds them at
      the first request that wants them; `take_pending_facts`; no record from a pending output.
    - [x] `cache::record::Found`, `Parts::lower` reads only it, `complete_facts` before every
      whole lowering in `run_run`, and `facts=` on the `compile:` line.
    - [x] The concealed spans a program row, as § *The facts are decoded before the fold*
      says, `FORMAT` 6.
    - [x] A link site carries its call (`links::take_calls`), and a late fold keeps an entry
      recorded after the walk; `FORMAT` 7.
    - [x] Every other reader of a per-span fact after the walk or outside a lowering found,
      and each made a row or a site copy, before the switch below.
    - [x] `run_run` sets `Looked::lowers_parts`; the server's compile (`script.rs:3079`) too.
- [x] `crates/nvs-cli/src/main.rs:1562`: copy and form warnings of an unchanged file come from its
  record, and the whole-program lowering runs only over files whose reads moved.
  - [x] `cache::warnings`: one store entry per program, as § *`nvs check`'s copy and form
    warnings are one store entry per program* says.
  - [x] `nvs check --count` prints `lowered=`, and a hit wants no file's facts.
- [x] `crates/nvs-cli/tests/warm_start.rs:352`: the four tests of the `edit-cost` check. Run once by name.
  - [x] `a_warm_check_lowers_no_unchanged_file`, green once by name.

### 4. every nvs subcommand on a large program has a counted bound, and each one past it is fixed

**Does:** the sweep of § *The sweep*, then a fix for every command that reads what it does not need.

**Split:** the measuring is one session. Fixes in disjoint files (`fmt.rs`, `code.rs`, `meta.rs`,
`agent.rs`, `config.rs`) go to writing subagents side by side, and the session builds once they end.

- [x] `tools/nv/cmd/start-cost.ts:1`: `--large` copies the fixture template with K = 100 and times every
  command of § *The sweep*, warm and after a one-file edit, interleaved, with each command's debug
  counts beside its time.
  - [x] every command reports its counts: a debug `nvs` prints a `work:` line under `NOVIS_COUNT_WORK`
  - [x] `sweepCommands` and `sweep` time each command warm and edited, with the `work:` line beside
- [x] `crates/nvs-cli/tests/start_cost.rs:50`: `every_command_on_a_large_program_stays_within_its_counted_work`
  and `an_edit_to_a_large_program_stays_within_its_counted_work`, one bound per command, from the
  counts of what each command must read.
  - [x] `sweep` names each command's bounds as a count of the program's files `n`
  - [x] both tests run once by name: red on exactly the fix items below, every other command green
- [x] `crates/nvs-cli/src/fmt.rs:159`: `fmt::run` formats files on every core, and reports in path order.
- [x] `crates/nvs-cli/src/main.rs:1779`: `nvs check <folder>` keeps a session with the folder's
  generated entry on top, as the rule's paragraph on the three callers says
  (`Program::front_end`, `main.rs:3735`).
  - [x] the folder's front end keeps a lean session and puts the entry on the session's map
  - [x] a folder program's records are keyed apart by its entry (`front_key`'s `directory`)
- [x] `crates/nvs-cli/src/meta.rs:224`, `crates/nvs-cli/src/agent.rs:2814` and
  `crates/nvs-cli/src/config.rs:1716`: each reads records, or its doc says why it checks every file.
  `agent.rs` already read them through `front_end_granted`; the others go through `front_end_stored`.
- [x] `crates/nvs-cli/src/code.rs:1`: `nvs code outline` of one file reads no file but the one it
  outlines and the index, or its bound names the reads it needs. Warm, it does; after an edit, the
  item below.
- [x] One item per further command whose counts exceeded its bound, written by the measuring session
  into this list before it is fixed. The figures are K = 20 (`n` = 421 files), from the two tests.
- [x] `nvs code outline`, `show` and `refs` (`code.rs`, `nvs_lsp::workspace`): warm, each reads and
  parses all 421 files (`read=421 parsed=421`, `show` also `walked=5`), where the index load should
  read only a file whose stamp moved. Bound: the one file it is about, and none for `refs`.
  Warm: the survey of lending programs ran before the index load (`workspace_answering`).
- [x] `nvs code outline`, `show` and `refs` after a body edit (`crates/nvs-lsp/src/server.rs`,
  `workspace_answering`, and the index file's format): the pending entry runs the survey, which
  reads every file under the root and parses what each program reaches (`read=427 parsed=426`).
  Bound: the edited file and what its check reaches (`read=6 parsed=5`, `Book` and four types).
  - [x] the survey's lenders encode into the index file beside the stamps, with a codec test
  - [x] the load keeps them where no changed file could move one, and a call surveys only then
  - [x] the edited test's `code` lines are gone
- [x] `nvs test` (`main.rs`, `runner.rs`): after a body edit, or after a run wrote the records, it
  decodes 421 records and still checks 416 files (`checked=416`). Its check's reads differ from the
  run's records, so find which read moves. Bound after an edit: `checked=1`.
  The scan loads files in another order, and a kept output is reused only at the same
  anonymous-function count: `front_key`'s `scan` keys a test's records apart.
- [x] `nvs build --openapi` (`openapi.rs`, `build.rs`): checks every file on every start
  (`walked=421` warm). It reads no record. Bound: `walked=0` warm, `1` after an edit.
- [x] `nvs doc` and `nvs meta --json <entry>` (`meta.rs`, `doc.rs`): check every file on every
  start (`walked=421` warm). Folds into the `meta.rs` item above. Bound: `walked=0` warm.
- [x] `nvs build --compile` (`bundle.rs`): after an edit it decodes every file's facts
  (`facts=420`) though it lowers nothing, so it passes no file to `wanted`. A whole hit still
  resolves 426 paths (`resolved=426`, a run's hit resolves 3), and a miss 1,309. Bounds: `facts=0`,
  and a hit's `resolved` at most 10.
- [x] `nvs check <folder>`: `walked=22` warm, which the `main.rs:1779` item above fixes.
- [x] `bun nv start-cost --large --runs 3` after `bun nv relink --build`, for the timing note.

### 5. the rules say what a start reuses, and the website says what got faster

- [ ] `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md:1`: the title and the text say
  what a start reuses now: the manifest, the per-file records and the lowered parts. The paragraph on
  "three callers read no record yet" goes. The Declined list is restated as § *Standing decisions*
  says, with the Declined items of the manifest added. Then `bun nv rules --render`.
- [ ] `docs/rules/packaging/autoload-probes-fold-into-the-cache-key.md:1`: one sentence that the
  manifest reads the same probe trace.
- [ ] `website/src/data/changes.json:1`: one `changed` entry for `nvs run`, `breaking: false`, with the
  feature id `bun nv proofs --owed --goal fast-commands` prints. Its text follows AGENTS.md § *Text an
  end user reads*, for example "`nvs run` starts an unchanged program without checking its files
  again." One more entry for each command stage 4 made faster. `rule:testing/every-change-reaches-the-website`.
- [ ] Every page that says what `nvs run` does before it runs is reread and stamped (`bun nv site --stamp`).
- [ ] `bun nv proofs --owed --goal fast-commands`, and every proof it names is written.

### 6. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 4's fixes have all landed. The last one is `df53df9d4d`: the editor's index file keeps the
autoload survey, so `nvs code outline`, `show` and `refs` after a body edit read 6 files, where
they read 427. Both large-program tests in `start_cost.rs` are **green**. The six nightly
failures of run `48341303290` are fixed unpushed in HEAD (`7616981df1`, `805a2260a5`).

These may go red at the next full gate. `nvs meta --json`, `nvs doc`, `nvs build --openapi` and
`nvs config check --program` now check against the configured extensions, and `nvs check
<folder>` writes records into the store. A `nvs code` call (`workspace_from` too) now loads the
index before it surveys, and takes the stored lenders where they hold. So an `nvs-lsp` or `nvs-cli`
test that edits a file a lender reads may move: the cause is then a case `lenders_hold`
(`crates/nvs-lsp/src/index.rs`) misses, never the test.

May go red at the next full gate: cold `nvs run --count` and `nvs build --compile --count`
start their line with `whole=miss`, warm ones are whole hits with zero counts, and a server's
`program loaded` record has `whole`. A warm run after an edit prints fewer `lowered=` and
`records=`, and `nvs check --count` now ends with `lowered=`. So `zero_growth`, `footprint`,
`start_cost`, `warm_start`'s server cases, `serve_reload` and the perf ledgers may move: fix
each bound from the new count. The concealment now applies with no diagnostic too, so a test
that prints a runtime error's snippet over a `secret` literal (`whole_hit`'s runtime error case,
the `secret` conformance cases and `nvs-cli` render tests) may now show the mask; the mask is
the intended output. A server test where two programs compile at once (`Point::Waits`) may see
the second wait through the first's code generation; that order is intended.

### Next

Stage 4 is done. Stage 5 is next.

- Stage 5's rule rewrite: `docs/rules/packaging/a-warm-hit-skips-codegen-not-the-front-end.md`'s
  "Three callers read no record yet" paragraph is now false for `nvs check <folder>`, and the rule
  says that a test's and a folder's records are keyed apart (§ *A program whose files load in
  another order keeps records of its own*).
- `rule:ide/the-index-is-incremental-and-persistent` (`docs/rules/ide/`) gains one paragraph:
  the index file keeps the survey's lenders, and when a load keeps them
  (§ *The editor's index file keeps the autoload survey*).
- Then stage 5's items in order: `changes.json`, the pages, `bun nv proofs --owed --goal
  fast-commands`.

### Backlog

- `nvs build --compile --count` is new help text and a changed command: stage 5's `changes.json`
  entry and the `nvs build` page name it.
- Stage 5's `changes.json` entries also name the commands stage 4 made faster: `nvs fmt` on every
  core, a warm `nvs code`, and `nvs test`, `nvs check <folder>`, `nvs build --openapi`,
  `nvs meta`, `nvs doc` and `nvs config check --program` reading the store. `nvs meta`, `nvs doc`
  and `nvs build --openapi` now check a program against its configured extensions.
- `bun nv start-cost --large` is a new flag: stage 5's rule text may cite its note. Windows
  release, K = 100 (2,101 files), 5 runs each: a cold start has a median of 3,644 ms, a whole
  hit 207 ms.
- The stage 4 timing note, from `bun nv start-cost --large --runs 3` after `bun nv relink --build`.
  Windows release, K = 100 (2,101 files), 3 runs each, on a loaded machine. A cold `nvs run` had
  a median of 8,641 ms and a whole hit 457 ms (an earlier quiet run gave 3,644 and 207 ms). Warm
  medians: `check <folder>` 26 ms, `fmt --check .` 45 ms, `code outline` 204 ms, `code refs`
  183 ms, `ast` 12 ms. After a body edit: `code outline` 287 ms, `code show` 209 ms, `code refs`
  202 ms. The `work:` column is one debug run per row, so the first `code outline` row counts the
  survey of a fresh index. The bounds are the tests' counts, never this column.
- `rule:packaging/a-warm-hit-skips-codegen-not-the-front-end` still says `nvs check`'s copy and
  form warnings lower the whole program: stage 5 says the store keeps them per program, and
  `nvs check --count`'s new `lowered=` goes into its help and `changes.json` entry.
- A server's start to its first answer and `nvs reload` are bounded by `warm_start.rs` and
  `whole_hit.rs` from the `program loaded` record, and the language server's start by
  `bun nv lsp-start`, as `start_cost.rs`'s module doc says. Stage 6 confirms both still hold.
