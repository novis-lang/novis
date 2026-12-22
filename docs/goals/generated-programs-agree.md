---
looper: 1
title: "a generated program gives one result however it is compiled"
summary: "Reached when a fuzz build shows AddressSanitizer every free, a generator writes typed programs over every construct of the language, each program gives one result with every optimisation on and off, from the cache and fresh, and three long searches have been run with every failure they found fixed."
context: [crates/nvs-fuzz-checks/src/in_place.rs, docs/rules/testing/a-fuzz-search-gates-nothing.md, docs/rules/security/a-security-fix-carries-a-cvss-4-0-vector.md]
stages:
  - id: 1
    title: "a fuzz build shows AddressSanitizer every free, and a search can run for hours"
    status: done
    context: [fuzz/Cargo.toml, tools/nv/cmd/fuzz.ts, tools/nv/test/fuzz-targets.test.ts]
  - id: 2
    title: "a generator writes typed programs, and each gives one result with every lowering switch"
    status: done
    context: [crates/nvs-fuzz-checks/src/compile.rs, crates/nvs-fuzz-checks/src/tests.rs]
  - id: 3
    title: "the generator writes every construct, and a test names the one it misses"
    status: done
    context: [crates/nvs-syntax/src/walk.rs]
  - id: 4
    title: "a generated project gives one result from the cache, without optimisation and with checked types"
    status: done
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

**A project's tour makes its edit visible.** A drawn script calls few functions, so at first no edit of a
function changed any output, and a stale cached file would have passed. So each entry starts with calls of the
changed function and of the methods `CKin` overrides, and the test fails where an edit changes no output.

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

**An abandoned generator's `finally` has a window, not a point.** For a variable it runs after the last use
and by the end of the function (`rule:iteration/generators`). One fixed point would forbid every move of
an object or an array, because each may hold a generator. So no generated program passes a variable with a
loud generator as its last use.

**`$x?->m(...)` is `null` for a `null` receiver** (`rule:expressions/method-reference`), as every other
`?->` is.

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
- [x] `bun nv fuzz --all --seconds 600` runs once with the new build. Each failure is fixed and its input
  copied into `fuzz/seeds/<target>/`.
- [x] `docs/agent/commands.md:798` and `docs/rules/testing/a-fuzz-search-gates-nothing.md:1` say what the
  build enables and what `--seconds` does.

### 2. a generator writes typed programs, and each gives one result with every lowering switch

**Does:** the core of the generator over scalars, strings, arrays, functions, loops and exceptions.

- [x] `crates/nvs-fuzz-checks/src/programs/mod.rs:1`: `Draw` moves out of `in_place.rs` and both use it. A
  scope has each variable's type, and an expression is drawn for a wanted type.
- [x] `crates/nvs-fuzz-checks/src/programs/values.rs:1`: `int`, `float`, `bool`, `string`, `?T`, unions,
  arrays by type, array literals, element and nested writes, spreads, concatenation, interpolation and the
  owning `Core\Arr` and `Core\Str` members.
- [x] `crates/nvs-fuzz-checks/src/programs/flow.rs:1`: conditions, `match`, loops, `try` with `catch` and
  `finally`, functions with `inout`, default, named and variadic parameters, and recursion.
- [x] One operand borrows a part of a value while a later operand changes, moves or frees the value.
  This is the shape of the earlier hole, so the generator draws it often.
- [x] `crates/nvs-fuzz-checks/src/programs/mod.rs:1`: the check `programs`, with the reference run and the
  second run, and the mixed runs on a difference. Its failure prints the program and both results.
- [x] `fuzz/fuzz_targets/programs.rs:1`, its `[[bin]]` in `fuzz/Cargo.toml:1`, and its entry in `BY_HAND`.
- [x] The tests `generated_programs_agree_across_the_lowering_switches` and
  `generated_programs_all_type_check`.

### 3. the generator writes every construct, and a test names the one it misses

**Split:** once the first item's trait exists, writing subagents take one file each side by side, and
the session builds once they all end.

- [x] The trait by which a file adds declarations, statements and expressions to the drawn program, in
  `crates/nvs-fuzz-checks/src/programs/mod.rs:1`.
- [x] `crates/nvs-fuzz-checks/src/programs/classes.rs:1`: classes, interfaces, inheritance, overrides,
  static and readonly properties, property hooks, `clone`, `extend` blocks and `toString`. Novis has no
  destructors and no generic classes of a program's own.
- [x] `crates/nvs-fuzz-checks/src/programs/enums.rs:1`: enums with and without values, covering `match`, and
  enum-keyed arrays.
- [x] `crates/nvs-fuzz-checks/src/programs/callables.rs:1`: anonymous functions with captures, method
  references, `callable(static)` and callbacks of `Core` members.
- [x] `crates/nvs-fuzz-checks/src/programs/generators.rs:1`: generators, an abandoned
  generator, and a generator that holds the last reference to a value.
- [x] `crates/nvs-fuzz-checks/src/programs/tasks.rs:1`: `spawn`, task groups and channels, with output that
  depends on no order.
- [x] `crates/nvs-fuzz-checks/src/tests.rs:1`: `generated_programs_write_every_construct` collects the kind of
  each node over the fixed seeds and compares them with `KINDS` (`crates/nvs-syntax/src/walk.rs:299`).
  It names each missing one, but the ones its list leaves out with a reason.
- [x] `crates/nvs-ir/src/lower/generator.rs:1`: the fixed seeds are green. Each code generation failure
  they show is fixed in the compiler, with a conformance case for each cause.

### 4. a generated project gives one result from the cache, without optimisation and with checked types

- [x] `crates/nvs-fuzz-checks/src/programs/project.rs:1`: a project of two to five files, a base class with
  subclasses in other files, and an edit: a changed body, a changed signature, a class added below a base,
  a file removed.
- [x] `crates/nvs-cli/tests/generated_projects.rs:1`: each project runs fresh, again from its cache, and after
  its edit on the old cache. Each result equals a run of the same files on an empty cache.
- [x] The same file: two programs that share a file run in both orders on one cache, and each equals its
  run alone.
- [x] The same file: `nvs test --opt-level none` over the programs written as `.nvst` cases, and a run with
  `NOVIS_CHECK_TYPES=1`.

### 5. three long searches are run, and every failure is fixed

- [ ] `bun nv fuzz programs --seconds 7200` runs three times, started in the background. Each failure is cut
  down to its smallest program and grouped by cause before any fix.
  - [ ] search 1, as two runs of `--seconds 3600 --keep-going`
  - [ ] search 2, the same
  - [ ] search 3, the same
- [ ] Each cause is fixed, security holes first. Its program becomes a conformance case beside the ones for
  that construct, and its input a seed under `fuzz/seeds/programs/`.
- [ ] Each fixed cause gets one search of the code for the same mistake, by an `Explore` subagent that is
  given the pattern.
- [x] `docs/rules/testing/a-fuzz-search-gates-nothing.md:1` says what `programs` checks and why it runs by
  hand.
- [ ] A fix that changes what a program prints has its `website/src/data/changes.json` entry. The goal moves
  no other feature.

### 6. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 5 has one open hole and six open leaks, all found by the sweep after the second leak. None of the three
searches is complete, and no run before this goal's 1024-byte start inputs counts.

- Fixed: a conversion frees the new operand it reads (`emit_reading`, `crates/nvs-ir/src/lower/operand.rs`),
  with a `mixed` array key and `as class<T>`. The case is
  `tests/conformance/lang/a-conversion-that-throws-frees-its-new-operand.nvst`, and seed 23 is
  `fuzz/seeds/programs/a-conversion-that-throws`.
- Fixed: an observed read of a hooked property used its object after it was freed. A static method and
  `::class` on a new object leaked it. The case is
  `tests/conformance/class/a-new-object-read-through-its-class-or-a-hook-is-freed-once.nvst`.
- The build and clippy are green, and so are both cases. The five `generated_programs` tests were green after
  the first fix and did not run after the second. An expected-IR snapshot of a conversion, a static call on an
  object, `::class` or a hooked read may be red in stage 6.
- `bun .agent-tmp/lk/sweep.ts` runs 41 forms with `.agent-tmp/gen/generated.exe`, a copy to refresh from
  `target/debug/examples/`. It prints only the forms that fail. `conv.ts` beside it does the same for 61
  conversions, and none leaks.
- The search over new projects is done: seeds 2000 to 2120 gave one result each.

### Next

- [ ] Stage 5, the hole: `crates/nvs-ir/src/lower/operand.rs:241`: an observer that replaces the property being
  read frees the value the reader uses (`observerRewritesCat`: `echo $r->p . M::text()` stops in the
  runtime). Proposed fix: a read that reports to `onPropertyGet` gives its consumer a reference of its own.
  `aliasing_read` then says `false` for it, and the slot arm at `crates/nvs-ir/src/lower/expr.rs:7200`
  retains and stages `v` before `emit_observer_call`. Leave out a read in `silenced_gets`, and read
  `lower_union_member`, which has observed arms too. The entry has `security: true` and the vector of the
  hooked read's.
- [ ] Stage 5: `crates/nvs-ir/src/lower/stmt.rs:1882`: a new receiver of a hooked write is not staged
  (`setFreshGone`, `setFreshHooked`). Stage it without a retain. The hook takes the reference over.
- [ ] Stage 5: `crates/nvs-ir/src/lower/stmt.rs:1973`, `:2160` and `:2483`: the second reference of a chained
  assignment (`extra_owner`) is not staged while the hook, the observer or the append runs (`chainBadSet`,
  `chainSetSpy`, `chainAppend`, `chainNested`).
- [ ] Stage 5: `crates/nvs-ir/src/lower/stmt.rs:2411`: a new key is not staged while the guard runs, and a new
  value is not staged while the root is read again after it (`guardKey`, `guardRevokes`, `guardRevokesKey`).
- [ ] Stage 5: `crates/nvs-ir/src/lower/call.rs:1571` and `:1515`: the new object of an `inout` property is
  never released (`inoutFresh`, `inoutFreshGone`). The write-back uses it, so it is released after that.
- [ ] Stage 5: `crates/nvs-ir/src/lower/mod.rs:5852`: `split_off` hides the later write-backs from the landing
  block of an earlier one (`inoutRevoked`, `inoutRevokedBoth`).
- [ ] Stage 5: `website/src/data/changes.json:1`: one entry for these leaks, with `security: true`, and their
  forms in a conformance case. Run the `generated_programs` tests once.
- [ ] Stage 5: `tools/nv/cmd/fuzz.ts:1`: start search 1 after the fixes, in the background:
  `bun nv fuzz programs --seconds 3600 --keep-going`, two runs for each search.

### Backlog

- The sweep left these unread or unproved. `call.rs:929` and the loop at `:870` build a constant object or
  array that is not staged while a later part is built. Most of `call.rs`'s argument lowering and the capture
  code in `expr.rs` were not read. `isWalk` and `enumKeys` in `sweep.ts` did not leak.
- `.agent-tmp/lk/` is scratch, and is deleted with `.agent-tmp/gen/` once the leaks of `### Next` are fixed.
- A search of `programs` first runs its saved corpus and the 32 new inputs on one process, about three
  minutes.
- The 27 `slow-unit-*` files under `/var/tmp/nvs-fuzz-artifacts/programs/` are no failures. 16 of them ran
  again, eight at once, in 4 to 13 seconds each. The limit for these targets is now 120 seconds.
- The sweep of old searches has one more gap: `in_place` never passed 3 bytes. It has the same fix, and no
  search has run since.
- Most of an input is the two compiles in the sanitizer build, about 0.7 seconds of CPU for each input before
  the new files. Which phase spends it is not measured: the test distro has no `perf`.
- Two scratch tools for stage 5, each to become a `bun nv` command or be deleted with `.agent-tmp/gen/` and
  `.agent-tmp/fam/`. `bun .agent-tmp/gen/undef.ts <dump>` reads the output of `nvs run <file> --dump-ir` and
  names each value used where its definition does not reach. It found the cause of nine seeds in one
  call, where cutting the text down gave 16 KB after 90 seconds.
  `bun .agent-tmp/gen/reduce.ts <in> <out> re:<regex>` cuts a program down with the copy of `nvs` at
  `.agent-tmp/gen/nvs.exe`, which has to be fresh. Its `diff` mode has not been used. `reduce2.ts` beside it
  is the same over `generated --check`, and `re:leaks \d+ bytes` cut 524 lines to about 70 in 90 seconds.
- `bun nv site --check stale` names the pages, cards and help of `Core\Regex::compile`, `Core\Regex::match`
  and `regex.backtracking`. An earlier change moved them, and stage 6 rereads and stamps them, with those of
  generators, nullable objects and enums that this goal moved.
- Both cancelled Miri jobs of nightly run 51025626100 ran as 18 shards. `db6e557a43` makes them 24, and it
  is not pushed.
