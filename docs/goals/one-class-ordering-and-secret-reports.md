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

- [ ] List every `Core\Test` member over `T` or `mixed`, and which of them print the value.
- [ ] Each of those refuses a `secret` argument while compiling, with the diagnostic other sinks give.
- [ ] A conformance case per refused member, and `rule:security/secret-sinks-refuse` names them.
- [ ] The reference cards and a breaking `website/src/data/changes.json` entry.

### 3. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. `one_class` in `crates/nvs-stdlib/src/ordering.rs` is the one check, and
`compare_values`, `equals` and `operator_order` call it. The build, clippy, the three `one_class_order`
tests, nine conformance cases by name and the new attack are green. No suite ran. No test is expected
to go red.

### Next

Stage 2. The members are rows of `CLASS` in `crates/nvs-stdlib/src/test.rs`, from `assertSame` at 704
to `assertCompletes` at 1234, and `shown` at 5775 prints a value. `assertNull`, `assertNotNull` and
`assertMatchesInline` take a `mixed`. The sink to copy is `E_SECRET_DEBUG_ARGUMENT` at
`crates/nvs-types/src/expr/quals.rs:1573`, and `crates/nvs-types/src/testing.rs:1641` already judges
the four ordering members by name.

Stage 3 also owes the newcomer review of stage 1's texts and the classes chapter's perf figures, which
`bun nv proofs --owed --goal one-class-ordering-and-secret-reports` lists. Record the figures with
nothing else running.

### Backlog

- None.
