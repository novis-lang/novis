---
looper: 1
title: "an object is ordered only against its own class, and a failed assertion prints no secret"
summary: "Reached when Core\\Arr::sort, every other caller of compare_values and Core\\Test::assertEquals throw before compareTo runs on an object of another class, and no Core\\Test assertion prints a secret value when it fails."
context: [docs/rules/classes/comparable-is-same-class-only.md, crates/nvs-stdlib/src/test.rs]
stages:
  - id: 1
    title: "compareTo never runs on an object of another class"
    status: done
    context: [crates/nvs-stdlib/src/ordering.rs, crates/nvs-stdlib/src/instance.rs]
  - id: 2
    title: "no Core\\Test assertion takes a secret value it would print"
    status: open
    context: [docs/rules/security/secret-sinks-refuse.md]
  - id: 3
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: one-class
    stage: 1
    name: "a sort, a min, a heap and assertEquals over two classes throw a LogicError before compareTo runs, and a class with its subclass does too"
    run: [cargo, test, --lib, one_class_order]
    tests: [one_class_order_compare_values_throws_for_two_classes, one_class_order_compare_values_throws_for_a_class_and_its_subclass, one_class_order_assert_equals_throws_for_two_classes]
    timeout: 1800
  - id: close
    stage: 3
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, one-class-ordering-and-secret-reports]
    timeout: 900
---

# an object is ordered only against its own class, and a failed assertion prints no secret

## Why

`release-backlog` found two security bugs and fixed neither:

- **A `compareTo` runs on an object of another class.** `Core\Arr::sort` and
  `Core\Test::assertEquals` call `compareTo(self $other)` without comparing the two run-time classes.
  With a `Price` (`int $cents`) and a `Label` (`int $size`) in one array, `Price::compareTo` read the
  label's `$size` as `$other->cents` and printed `7`. Two properties of different types were not tried.
- **`Core\Test::assertSame` takes a `secret` string and prints it when it fails.** `assertNotSame`
  does the same, because `T` is bound to any type. `rule:security/secret-sinks-refuse` names a test
  report as a sink.

## Standing decisions

**A class and its subclass are two classes here.** `rule:classes/comparable-is-same-class-only`
compares the two run-time classes and throws a `LogicError` when they differ, and it names no
exception for a subclass. The operators already do this. A sort of both runs today, so this breaks such
a program, and the `changes.json` entry says so: give the sort a `comparator`. Declined: accepting a
subclass where the parent's `compareTo` is inherited, which makes the answer depend on which side an
algorithm puts first.

**The check stands in `compare_values` and in `equals`, not in each member.** Each asks
`is_one_class_pair` before it calls `compareTo`, and throws what `operator_order`
(`crates/nvs-stdlib/src/test.rs`) throws. `is_mixed_core_pair` is deleted if nothing else calls it.
Cost: one pointer compare per object comparison, which replaces a wider test.

**A secret argument to an assertion does not compile.** The rule says a sink refuses, so every
`Core\Test` member over `T` or `mixed` that prints its subject refuses a `secret` argument.
`assertEqualsDeep` and the snapshot member keep their placeholder for a `secret` property inside an
object. Cost: a test that compares a secret writes `Core\Secret::reveal()` with a reason. Declined:
redacting in `shown`, because `secret` is a static qualifier and the run time never sees it on a plain
string.

**Lanes.** Both stages edit `crates/nvs-stdlib/src/test.rs`, so they run in order.

## Stages

### 1. compareTo never runs on an object of another class

- [x] `crates/nvs-stdlib/src/ordering.rs:60` `compare_values`: the object row checks the two classes.
- [x] `crates/nvs-stdlib/src/test.rs:5515` `equals`: the same check, for `assertEquals`,
  `assertNotEquals` and `assertCalled`.
- [x] The three Rust tests the check `one-class` names, and a conformance case that sorts two classes
  whose properties have different types.
- [x] The attack under `tests/hostile/` for a sort over two classes, the reference text of `Comparable`,
  and a breaking `website/src/data/changes.json` entry.

### 2. no Core\Test assertion takes a secret value it would print

- [x] List every `Core\Test` member over `T` or `mixed`, and which of them print the value.
- [x] Each of those refuses a `secret` argument while compiling, with the diagnostic other sinks give.
- [x] A conformance case per refused member, and `rule:security/secret-sinks-refuse` names them.
- [ ] `assertCalled` and `assertNeverCalled` print `«redacted»` for a recorded argument whose parameter
  is declared `secret`.
  - [ ] The run time knows which parameters of an interface's methods are `secret`.
  - [ ] `call_shown` redacts them, and a conformance case covers both members, with a double and a
    partial, and a parent interface's method named at the assertion.
- [ ] The reference cards and a breaking `website/src/data/changes.json` entry.

### 3. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

The static half of stage 2 is in. `reject_secret_assertion_argument` in
`crates/nvs-types/src/testing.rs` refuses, with `E0724`, a `secret` argument that a failed assertion
would print. It reports one argument per call. The build, clippy and the new conformance case
`core/test-an-assertion-refuses-a-secret-it-would-print` are green, and both rules say it. No suite ran.
No test is known to go red. A search found no test or example that passes a `secret` to these members.

**A leak is still open.** `assertCalled` and `assertNeverCalled` print the arguments a double recorded,
so a `secret string` parameter's value is printed in plain text when the check fails.

Both nightly reds the pack named for run `50262283050` have an owner. The Windows `start_cost` bound was
restated in `4e44743ab8`, after that run's commit. The macOS `zero_growth` step is in the backlog of
`nightly-is-green`.

### Next

1. The open leak. `record_shown`, `call_shown` and `arguments_shown` are at
   `crates/nvs-stdlib/src/test.rs:6334`, and `REDACTED` is at 5748.
   - The run time has no fact about a `secret` parameter. `secret_returns` is the pattern to copy:
     `record_secret_returns` (`crates/nvs-types/src/check.rs:1122`), `crates/nvs-ir/src/lower/mod.rs:2073`,
     `crates/nvs-ir/src/stored.rs:301`, `crates/nvs-codegen/src/lib.rs:3332` and 3563, and
     `set_secret_returns` (`crates/nvs-runtime/src/object.rs:3620`).
   - That lowering filters by `layout.methods`. Whether an interface's bodiless methods are in it was not
     checked. The double's class conforms to the interface and its parents, so the read can walk
     `conforms()`.
   - Considered: adding the `secret` positions to the name that `method_reference`
     (`crates/nvs-types/src/expr/members.rs:346`) folds. It is smaller, but it reads the interface written
     at the assertion, so a child interface that widens the parameter to `secret` could still leak.
2. The texts. Say that a `secret` value does not compile, and name `Core\Test::assertTrue($a == $b)`, in
   the `about.md` of the 13 members under `docs/examples/core/Test/`, in their cards
   (`ASSERT_SAME_DOC`, `crates/nvs-stdlib/src/test.rs:2373`, and its siblings), and in
   `docs/examples/lang/testing/assertions/details.md` and
   `docs/examples/lang/types/qualifiers-tainted-and-secret/details.md`. `assertContainsText`'s
   `about.md` has the wording to follow. The module doc of `test.rs` and
   `rule:testing/assertions-are-typed` name only the text members as refusing.
3. A breaking `website/src/data/changes.json` entry, then the generated references and stamps. The card
   of `E0724` changed too, and no generated page was rebuilt for it.

Stage 3 also owes the newcomer review of both stages' texts and the classes chapter's perf figures, which
`bun nv proofs --owed --goal one-class-ordering-and-secret-reports` lists. Record the figures with
nothing else running.

### Backlog

- None.
