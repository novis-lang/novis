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

- [x] `bun nv fuzz programs --seconds 7200` runs three times, started in the background. Each failure is cut
  down to its smallest program and grouped by cause before any fix.
  - [x] search 1, as two runs of `--seconds 3600 --keep-going`
  - [x] search 2, the same
  - [x] search 3, the same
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

The three searches of stage 5 are **done, and none found a failure**: 3,570 and 5,231 inputs, then 4,801 and
4,932, then 5,457 and 4,159. But a read of the whole lowering by three `reader` subagents, for the same mistakes
as the fixed ones, found holes the generator never draws. **Eight confirmed holes are open**, below in `### Next`.

- Fixed: `$new::class` at a `class<T>` place leaked the object (`expr.rs`, the `ClassRefOf` arm). The case is
  `tests/conformance/class/a-new-object-read-through-its-class-or-a-hook-is-freed-once.nvst`.
- Fixed: `return $s;` with a `finally` that writes `$s` returned freed memory, and one that throws leaked the
  value (`stmt.rs`, `StmtKind::Return`). The case is
  `tests/conformance/lang/a-finally-that-writes-the-returned-local-leaves-the-result-alone.nvst`, and the rule is
  `rule:statements/no-return-leaves-a-finally`.
- The newcomer review of stage 6 was done and green, and the `return` fix then added an entry. So
  `bun nv site --check stale review` is red for `website/src/data/changes.json` and the texts of `try` and
  `return`. Do that review once, after the last fix.
- Not run, and may be red in stage 6: `most_generated_programs_run_to_their_end`, the four tests of
  `crates/nvs-cli/tests/generated_projects.rs`, and the expected-IR snapshots of an observed read, a `set` hook
  write, a chained assignment, a guarded element write, an `inout` property, a `catch` expression inside another
  expression, a `return` with a `finally`, `::class` on a new object, and the earlier conversion and static call
  ones. A case that counts the calls of a `get` hook or `onPropertyGet` on a receiver may be red too: such a
  receiver is now read once for a compound or element write.

### Next

- [ ] Stage 5: `crates/nvs-ir/src/lower/stmt.rs:3309`: `s3`, use after free. `[M::k() => string $a] = M::$m;` reads
  the borrowed array after the key expression replaced `M::$m`. Hold the subject when a key can free it, nested
  rows too.
- [ ] Stage 5: `crates/nvs-ir/src/lower/expr.rs:7245`: `e1`, use after free. A `lateinit` read of `$h->item->name`
  uses `$h->item` after `initProperty` replaced it. The short path at `:5105` goes the same way.
- [ ] Stage 5: `crates/nvs-ir/src/lower/expr.rs:7923`: `e5`, use after free. `$y = $o->name = R::$text` on a
  `mixed` `$o` retains the value only after the `set` hook ran. `:7996` and the keyed form `:7923` are the two
  places.
- [ ] Stage 5: `crates/nvs-ir/src/lower/expr.rs:8482`: `e2`, use after free. `R::$item is $r->cls()` holds only a
  new subject while the class side runs, and `cls` replaces `R::$item`.
- [ ] Stage 5: `crates/nvs-ir/src/lower/expr.rs:8464`: `e3`, use after free. A shape test of a borrowed object reads
  the next field after a `get` hook freed the object. `as` shares the walk (`convert.rs:1370`, `:1398`).
- [ ] Stage 5: `crates/nvs-ir/src/lower/stmt.rs:662`: `s5`, a crash and a leak. `$b->leaf->s .= $t` does not hold
  `$b->leaf` while `toString` of `$t` replaces it. `Later` judges a bare `$t` inert, so ask
  `conversion_runs_code` (`operand.rs:555`) too.
- [ ] Stage 5: `crates/nvs-ir/src/lower/stmt.rs:818`: `s6b`, a leak. `$rows[<new key>] .= $t` loses the key when
  `toString` throws. It is the same judgment as `s5`.
- [ ] Stage 5: `crates/nvs-ir/src/lower/expr.rs:8510`: `e4`, a leak. `M::make() is tainted {a: string}` loses the new
  object when a `get` hook throws.
- [ ] Stage 5: `crates/nvs-fuzz-checks/src/programs/observers.rs:1`: the generator draws each shape fixed here: a
  `finally` that writes the returned variable, a key that replaces the array it reads, a `toString` that
  replaces a receiver, a hook that replaces its value's source, and `::class` at a `class<T>` place. Then
  `bun .agent-tmp/gen/seeds.ts 0 200 6` is green. No fourth search is owed.
- [ ] Stage 5: `website/src/data/changes.json:1`: each fix has its case, its `security: true` entry and its own
  commit. Then delete `.agent-tmp/gen/`, `.agent-tmp/asan.sh` and the older scratch files beside them.

### Backlog

- **How to test a hole.** `bun .agent-tmp/gen/c/all.ts <names>` writes each program below as
  `.agent-tmp/gen/c/<name>.nvs` and runs it with the leak check and `nvs run`. It needs a fresh
  `cargo build --example generated --bin nvs`. A use after free often stays invisible there, so the sanitizer
  decides: `bun nv fuzz programs --seconds 60`, started in the
  background, builds it in about two minutes. Its search does not end by itself, so stop that task once the output
  says `fuzzing in separate process(s)`. Then `.agent-tmp/asan.sh <file>...` runs it in WSL from the
  drive path, once its line ends are LF. The target takes a program's text when `NVS_PROGRAM_TEXT` is set.
- Both cancelled Miri jobs of nightly run 51025626100 ran as 18 shards. `db6e557a43` makes them 24, and it
  is not pushed.
- Read as holes but clean under the sanitizer as written: a `PropertyGuard` that replaces the receiver
  (`stmt.rs:2079`, `s2`), an `unset` whose later key replaces an earlier one (`stmt.rs:3147`, `s4`), and `.=` on an
  element whose key `toString` replaces (`stmt.rs:818`, `s6`). In `s4` and `s6` the array itself still has the key,
  so a program that also empties the array may show one.
- Not read in that search: `expr.rs:9520` to its end, `control.rs:2111-2229` and `:2361` on, `exception.rs:1086` on,
  `generator.rs:366-478`, parts of `anon_fn.rs`, and `lower_await` (`expr.rs:4686`), which gives a borrowed handle
  to a helper that suspends.
- `crates/nvs-types/src/expr/calls.rs:1881`: a `string` passed by name to a method-reference parameter skips the
  refusal a positional one gets. It is a missing diagnostic and no memory error. Read in the code, not run.
- `.agent-tmp/gen/reduce3.ts <in> <out> re:<regex>` cuts a failing program down with `.agent-tmp/gen/generated.exe`,
  which has to be a fresh copy. `re:CRASH` is its mode for a crash. A program that names `Core\Task` has no leak
  check, so remove its tasks first.
- The 27 `slow-unit-*` files under `/var/tmp/nvs-fuzz-artifacts/programs/` are no failures, and its one `leak-*`
  file is the seed `a-fresh-operand-beside-a-call-that-throws`.
- `in_place` never passed 3 bytes in the old searches. It has the same fix as `programs`, and no search has run
  since.
- Most of an input is the two compiles in the sanitizer build, about 0.7 seconds of CPU. Which phase spends it
  is not measured: the test distro has no `perf`.
