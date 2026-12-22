---
looper: 1
title: "a generated program gives one result however it is compiled"
summary: "Reached when a fuzz build shows AddressSanitizer every free, a generator writes typed programs over every construct of the language, each program gives one result with every optimisation on and off, from the cache and fresh, and three long searches have been run with every failure they found fixed."
context: [crates/nvs-fuzz-checks/src/in_place.rs, docs/rules/testing/a-fuzz-search-gates-nothing.md, docs/rules/security/a-security-fix-carries-a-cvss-4-0-vector.md]
stages:
  - id: 1
    title: "a fuzz build shows AddressSanitizer every free, and a search can run for hours"
    status: open
    context: [fuzz/Cargo.toml, tools/nv/cmd/fuzz.ts, tools/nv/test/fuzz-targets.test.ts]
  - id: 2
    title: "a generator writes typed programs, and each gives one result with every lowering switch"
    status: open
    context: [crates/nvs-fuzz-checks/src/compile.rs, crates/nvs-fuzz-checks/src/tests.rs]
  - id: 3
    title: "the generator writes every construct, and a test names the one it misses"
    status: open
    context: [crates/nvs-syntax/src/walk.rs]
  - id: 4
    title: "a generated project gives one result from the cache, without optimisation and with checked types"
    status: open
    context: [crates/nvs-cli/tests/compile_cache.rs]
  - id: 5
    title: "three long searches are run, and every failure is fixed"
    status: open
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: fuzz-build
    stage: 1
    name: "the fuzz workspace builds the runtime and the host with their sanitizer features, and --all takes a time per target"
    run: [bun, test, tools/nv/test/fuzz-targets.test.ts, tools/nv/test/fuzz.test.ts]
    timeout: 600
  - id: switches
    stage: 2
    name: "every program of the fixed seeds ends normally and gives one result with in-place changes and cheaper forms on and off"
    run: [cargo, test, --lib, generated_programs]
    tests: [generated_programs_agree_across_the_lowering_switches, generated_programs_all_type_check]
    timeout: 1800
  - id: constructs
    stage: 3
    name: "the fixed seeds write every production of the syntax tree but the ones the test names with a reason"
    run: [cargo, test, --lib, generated_programs]
    tests: [generated_programs_write_every_construct]
    timeout: 1800
  - id: projects
    stage: 4
    name: "a generated project gives one result fresh, from the cache, after an edit, beside a second program, without optimisation and with checked types"
    run: [cargo, test, --test, generated_projects]
    tests: [a_generated_project_gives_one_result_from_the_cache, two_generated_programs_that_share_a_file_agree_with_their_own_run, a_generated_project_gives_one_result_without_optimisation, a_generated_project_gives_one_result_with_checked_types]
    timeout: 1800
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, generated-programs-agree]
    timeout: 900
---

# a generated program gives one result however it is compiled

## Why

The worst holes found so far were wrong compiled code or a wrong stored record: a value freed while an
earlier operand still borrowed it, and a check record reused by a second program with other
subclasses. Both were found by a person reading, not by a search.

No search today could find either:

- The `compile` target compiles a program and never runs it (`crates/nvs-fuzz-checks/src/compile.rs:24`).
- The `in_place` target runs programs, but only ones that replace a value
  (`crates/nvs-fuzz-checks/src/in_place.rs:252`).
- No target compares a run from the cache with a fresh one. One fixed program does
  (`crates/nvs-cli/tests/compile_cache.rs:127`).

A fuzz build must also show a use after free. A block that goes to the runtime's own block cache is one
AddressSanitizer never sees freed (`crates/nvs-runtime/Cargo.toml:14`), so `fuzz/Cargo.toml` enables
`nvs-runtime/sanitizer` and `nvs-host/asan`.

## Standing decisions

**A security hole is fixed in the open.** [SECURITY.md](../../SECURITY.md) § *What counts as a
vulnerability* says which failures are one, and a memory error in compiled code is. Novis is Pre-Alpha, and
the user decided that a public fix is no problem. So every hole this goal finds is fixed like a bug, and
the private handling in [user-report.md](../agent/user-report.md) § *A security item* does not apply to it.

- The session that confirms a hole fixes its cause before it takes another item. The fix and its test are
  one commit.
- The fix has a `website/src/data/changes.json` entry with `security: true` and its CVSS 4.0 vector
  (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). The user publishes the advisory from it.
- A hole whose fix does not fit the session is the first item of `### Next`. The goal is not reached while
  one is open.
- No hole waits for the user, and nobody asks a decision about its disclosure.

**The program is the proof.** A finding is the smallest program that gives two results or stops the
sanitizer, its cause, and the fix. No session writes a program that does more with the hole.

**Bytes draw the program.** The generator reads its choices from the fuzz input, as `Draw` does
(`crates/nvs-fuzz-checks/src/in_place.rs:94`), so libFuzzer's coverage guides it. A program that does
not type-check is a bug in the generator and fails the check.

**Every program ends and is repeatable.** Loops have constant bounds and recursion takes a depth
argument. A program reads no clock, random source, environment, file, network or object identity. It
prints each variable in scope at its end and after each `catch`. An uncaught throw is allowed, and its
status and report are part of the result.

**The reference is the run with every switch off.** `without_in_place` and `without_cheaper_forms`
(`crates/nvs-ir/src/lower/mod.rs:1445`, `:1479`) both wrap the reference. A second run has both on. Only
when the two differ are the mixed runs made, to name the switch.

**The process-wide switches run as child processes.** `set_opt_level` and `compile_checked_types`
(`crates/nvs-codegen/src/lib.rs:1450`, `:1475`) are one-way for a process. So stage 4 writes the programs
to disk and runs the built `nvs` with `nvs test --opt-level none` and with `NOVIS_CHECK_TYPES=1`.

**The cache comparison is a test and not a fuzz target.** The loader is in the `nvs-cli` binary
(`crates/nvs-cli/src/cache.rs:783`), which no other crate can import. The test takes
`nvs-fuzz-checks` as a dev-dependency and draws from a fixed list of seeds.

**A search ends by count, not when it is green.** A young target finds an input in nearly every run
(`rule:testing/a-fuzz-search-gates-nothing`). Stage 5 runs three searches of two hours. It fixes every
failure of all three, and then it ends.

**The target is run by hand.** It compiles and runs each program at least twice, so it joins `BY_HAND`
(`tools/nv/cmd/fuzz.ts:71`) beside `in_place`.

**Cost.** `cargo test` compiles and runs the fixed seeds. The seed count keeps each new test under 20
seconds of a debug run. Nothing here is on a request path.

**A long search runs in parts.** A background command of a session ends after two hours, and one target
already takes half the cores. So `bun nv fuzz --all --seconds 600` runs as `--part 1/3`, `2/3` and
`3/3`, one after another.

**Lanes.** Stages 2, 3 and 4 share the generator and run in order. Stage 1 shares no file with them.

## Stages

### 1. a fuzz build shows AddressSanitizer every free, and a search can run for hours

- [x] `fuzz/Cargo.toml:1`: the workspace depends on `nvs-runtime` with `sanitizer` and on `nvs-host` with
  `asan` (`crates/nvs-host/Cargo.toml:32`). Its lockfile is current, and
  `cargo clippy --manifest-path fuzz/Cargo.toml --all-targets` is still green on the pinned toolchain.
- [x] `tools/nv/test/fuzz-targets.test.ts:1`: a test fails when either feature is missing.
- [x] Shown once by hand: a use after free planted in the WSL copy only, which the `in_place` target
  reports. The plant never enters this tree.
- [x] `tools/nv/cmd/fuzz.ts:91`: `--all --seconds <n>` gives each target `<n>` seconds in place of
  `ALL_SECONDS`, and the four-hour timeout covers one target (`:91`, `:164`).
- [ ] `bun nv fuzz --all --seconds 600` runs once with the new build. Each failure is fixed and its input
  copied into `fuzz/seeds/<target>/`.
- [x] `docs/agent/commands.md:798` and `docs/rules/testing/a-fuzz-search-gates-nothing.md:1` say what the
  build enables and what `--seconds` does.

### 2. a generator writes typed programs, and each gives one result with every lowering switch

**Does:** the core of the generator over scalars, strings, arrays, functions, loops and exceptions.

- [ ] `crates/nvs-fuzz-checks/src/programs/mod.rs:1`: `Draw` moves out of `in_place.rs` and both use it. A
  scope has each variable's type, and an expression is drawn for a wanted type.
- [ ] `crates/nvs-fuzz-checks/src/programs/values.rs:1`: `int`, `float`, `bool`, `string`, `?T`, unions,
  arrays by type, array literals, element and nested writes, spreads, concatenation, interpolation and the
  owning `Core\Arr` and `Core\Str` members.
- [ ] `crates/nvs-fuzz-checks/src/programs/flow.rs:1`: conditions, `match`, loops, `try` with `catch` and
  `finally`, functions with `inout`, default, named and variadic parameters, and recursion.
- [ ] One operand borrows a part of a value while a later operand changes, moves or frees the value.
  This is the shape of the earlier hole, so the generator draws it often.
- [ ] `crates/nvs-fuzz-checks/src/programs/mod.rs:1`: the check `programs`, with the reference run and the
  second run, and the mixed runs on a difference. Its failure prints the program and both results.
- [ ] `fuzz/fuzz_targets/programs.rs:1`, its `[[bin]]` in `fuzz/Cargo.toml:1`, and its entry in `BY_HAND`.
- [ ] The tests `generated_programs_agree_across_the_lowering_switches` and
  `generated_programs_all_type_check`.

### 3. the generator writes every construct, and a test names the one it misses

**Split:** once the first item's trait exists, writing subagents take one file each side by side, and
the session builds once they all end.

- [ ] The trait by which a file adds declarations, statements and expressions to the drawn program, in
  `crates/nvs-fuzz-checks/src/programs/mod.rs:1`.
- [ ] `crates/nvs-fuzz-checks/src/programs/classes.rs:1`: classes, interfaces, inheritance, overrides,
  generics, static and readonly properties, property hooks, `clone`, `extend` blocks, destructors and
  `toString`.
- [ ] `crates/nvs-fuzz-checks/src/programs/enums.rs:1`: enums with and without values, covering `match`, and
  enum-keyed arrays.
- [ ] `crates/nvs-fuzz-checks/src/programs/callables.rs:1`: anonymous functions with captures, method
  references, `callable(static)` and callbacks of `Core` members.
- [ ] `crates/nvs-fuzz-checks/src/programs/generators.rs:1`: generators, `yield from`, an abandoned
  generator, and a generator that holds the last reference to a value.
- [ ] `crates/nvs-fuzz-checks/src/programs/tasks.rs:1`: `spawn`, task groups and channels, with output that
  depends on no order.
- [ ] `crates/nvs-fuzz-checks/src/tests.rs:1`: `generated_programs_write_every_construct` collects the kind of
  each node over the fixed seeds and compares them with `KINDS` (`crates/nvs-syntax/src/walk.rs:299`).
  It names each missing one, but the ones its list leaves out with a reason.

### 4. a generated project gives one result from the cache, without optimisation and with checked types

- [ ] `crates/nvs-fuzz-checks/src/programs/project.rs:1`: a project of two to five files, a base class with
  subclasses in other files, and an edit: a changed body, a changed signature, a class added below a base,
  a file removed.
- [ ] `crates/nvs-cli/tests/generated_projects.rs:1`: each project runs fresh, again from its cache, and after
  its edit on the old cache. Each result equals a run of the same files on an empty cache.
- [ ] The same file: two programs that share a file run in both orders on one cache, and each equals its
  run alone.
- [ ] The same file: `nvs test --opt-level none` over the programs written as `.nvst` cases, and a run with
  `NOVIS_CHECK_TYPES=1`.

### 5. three long searches are run, and every failure is fixed

- [ ] `bun nv fuzz programs --seconds 7200` runs three times, started in the background. Each failure is cut
  down to its smallest program and grouped by cause before any fix.
- [ ] Each cause is fixed, security holes first. Its program becomes a conformance case beside the ones for
  that construct, and its input a seed under `fuzz/seeds/programs/`.
- [ ] Each fixed cause gets one search of the code for the same mistake, by an `Explore` subagent that is
  given the pattern.
- [ ] `docs/rules/testing/a-fuzz-search-gates-nothing.md:1` says what `programs` checks and why it runs by
  hand.
- [ ] A fix that changes what a program prints has its `website/src/data/changes.json` entry. The goal moves
  no other feature.

### 6. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done but for its search. `b5bb7a0f70` has the sanitizer features, their test,
`--all --seconds <n>` and `--part <k>/<n>`. A read of a freed string planted in the WSL copy stopped
`in_place` with `heap-use-after-free`, and the copy is clean again.

The search with `--seconds 600`:

- Part 1/3 ran whole. `ast`, `ftp_listing`, `image_path`, `lex`, `prefix` and `request_head` saved nothing.
  `ssh_packet` saved 69 inputs of one panic, fixed in `f7d1410d58`, and all 69 are seeds. Its run ended
  with exit 1, and it crashed so often that it searched little. `markdown_from_html` saved five inputs,
  which are open.
- Part 2/3 was stopped in its second target. `cookie` ran whole and saved nothing.
- Part 3/3 has not run.

The SSH fix has no `changes.json` entry: `site --check changes` refuses one, since the behaviour hash of
`Core\FileTransfer::open` did not move. It is not a security fix, since the panic ends one request alone.

Both failures of nightly run 50262283050 were fixed before this session, in `4e44743ab8` and
`8675a8bd74`. The push run of `7d05d59a4c` is green.

No test is expected to go red.

### Next

- [ ] Stage 1: `crates/nvs-stdlib/src/markdown/from_html.rs:580`: the five open inputs, each a second `fromHtml` that differs from the
  first. Write each input's bytes to `fuzz/seeds/markdown_from_html/`, fix its cause in
  that file, and state the new writing rule in
  `docs/rules/core-classes/markdown-from-html.md`. The replay is
  `cargo test --lib every_saved_fuzz_input_passes_its_targets_check`. The bytes are in base64:
  - `YDxwPjxicj48PHA+PGJyPjxwPjxicj48aDY+PDxwPjw=`: two paragraphs of one break each come back as one
    paragraph of two. `Writer::paragraph`, `:580`, and `Inline::whole`, `:1409`.
  - `PGJybHJhPGJybHJhcgAKPjxicj48ZHQ+PHIACj48YnI+PGR0Pjw=`: the same difference, at the start of the
    document.
  - `PHRhYmxlPiA8dGg+PDw+PDxzdmc+PHMhWz48IT4+IDx0aD48PD48`: a table is written as HTML at first and as a
    GFM table the second time. `gfm_table`, `:858`, and `cells`, `:959`.
  - `ETw9PG9sPjxicj48aW5wdXQgdHlwZT0iY2hlY2tib3giIGRpc2FibGVkIGNoZWNrZWQ+AD4=`: a task marker after a
    leading break comes back as the text `[x]`. `Inline::settle`, `:1283`, clears `task` only once text
    has started, and a leading break does not count as a start.
  - `PGEgaHJlZj08YnI+Ii/Dkzxzdmc+AAAAPGEgaHJlZj0iL3UiPgAA`: a link inside a link's text comes back with
    the outer link as text. `Inline::link`, `:1595`.
- [ ] Stage 1: `crates/nvs-fuzz-checks/src/ssh_packet.rs:13`: `bun nv fuzz ssh_packet --seconds 600`
  runs, which now searches past the fixed panic.
- [ ] Stage 1: `tools/nv/cmd/fuzz.ts:191`: `bun nv fuzz --all --seconds 600 --part 2/3` and then `--part 3/3`, each in the background
  with a two-hour timeout, about 85 minutes each. Commit first, since each part copies the tree as it
  starts. A build beside a part takes over ten minutes.

### Backlog

- `in_place` ran about one input a second in a 45-second run. Stage 5 plans three searches of two hours
  of a target like it, so stage 2 measures its generator's rate and finds what each input spends.
