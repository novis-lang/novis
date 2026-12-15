---
looper: 1
title: nvs code reach follows every call that may run a method
summary: "Reached when nvs code reach follows calls through interfaces, overrides, mixed receivers, callable values and Core\\Reflect calls by name to every method they may run, sets atLeast only where a by-name call's class and name are both unknown, and a coverage run of a fixture that reaches a method each such way finds no test that reach leaves out."
context: [crates/nvs-lsp/src/reach.rs, docs/rules/ide/used-by-counts-the-routes-and-tests-that-reach-a-method.md, crates/nvs-lsp/tests/index.rs]
stages:
  - id: 1
    title: "a call through an interface, an override, a mixed receiver or a dynamic class reaches every method it may run"
    status: done
    context: [crates/nvs-types/src/expr_table.rs]
  - id: 2
    title: "a method taken as a callable value is reached by its taker and by every function that runs a callable it fits"
    status: done
    context: [crates/nvs-lsp/src/disk_index.rs]
  - id: 3
    title: "a Core\\Reflect call by name reaches each method it can name, and unused and the refactors count it"
    status: done
    context: [crates/nvs-stdlib/src/reflect.rs, crates/nvs-lsp/src/inline.rs, crates/nvs-lsp/src/signature_change.rs]
  - id: 4
    title: "a coverage run finds no test reach leaves out, and the website and proofs are paid"
    status: open
    context: [crates/nvs-cli/src/code.rs, crates/nvs-cli/tests/code.rs, docs/rules/tooling/nvs-code-answers-about-the-project.md]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: dispatch
    stage: 1
    name: "a call resolved to an interface, abstract or overridden method, a call by name on a mixed receiver, a ClassRefCall and a NewDynamic each reach every method they may run, with atLeast false"
    run: [cargo, test, --test, index]
    tests: [a_call_through_an_interface_reaches_every_implementation, a_call_to_an_overridden_method_reaches_every_override, a_call_on_a_mixed_receiver_reaches_every_method_of_its_name, a_dynamic_class_call_reaches_every_method_below_its_bound]
    timeout: 1800
  - id: callables
    stage: 2
    name: "a method taken as a callable value is reached by the function that takes it, by every function that calls a callable value it fits, and by every function that passes a callable value to a Core parameter, with atLeast false"
    run: [cargo, test, --test, index]
    tests: [a_method_taken_as_a_callable_is_reached_by_its_taker, a_callable_value_is_reached_by_every_function_that_calls_one_it_fits, a_callable_passed_to_core_is_reached_by_the_function_that_passes_it]
    timeout: 1800
  - id: reflect
    stage: 3
    name: "a ClassInfo call or construct reaches each method it can name, atLeast stays only where both its class and its name are unknown, and unused lists no method such a call can name"
    run: [cargo, test, --test, index]
    tests: [a_reflect_call_with_a_literal_name_reaches_each_method_of_that_name, a_reflect_call_on_a_known_class_reaches_each_of_its_methods, a_call_by_name_through_reflect_makes_every_count_at_least, unused_lists_no_method_a_reflect_call_can_name]
    timeout: 1800
  - id: never-too-low
    stage: 4
    name: "over a fixture that reaches a method each way stages 1 to 3 follow, every test a coverage run saw reach a method is in nvs code reach's answer for it, and atLeast is false"
    run: [cargo, test, --test, code]
    tests: [reach_is_never_lower_than_a_coverage_run, reach_sets_at_least_only_for_a_call_whose_class_and_name_are_unknown]
    timeout: 1800
  - id: proofs
    stage: 4
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, reach-follows-dispatch]
    timeout: 1800
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, reach-follows-dispatch]
    timeout: 900
---

# nvs code reach follows every call that may run a method

## Why

A user runs only the tests a change can reach. The tool asks `nvs code reach --json` for each changed
method and narrows the run only when the answer's `atLeast` is false. Almost every answer has
`atLeast: true`, so a change inside one method body runs the whole suite, about 20 minutes.

Reproduced on `main` with a neutral project: `Priced` is an interface, `Cart::price` implements it and
calls `Tax::rate`, and a test calls `price` on a `Priced` value. `reach 'Shop\Tax::rate'` answers no
test and `atLeast: true`, because `crates/nvs-lsp/src/reach.rs:70` only sets the flag when a visited
method overrides a called one, and never follows that method's callers. The same happens for a method
taken as a callable value anywhere, and for every method that shares a name with a call on a `mixed`
receiver (`crates/nvs-lsp/src/index.rs:5871`).

A call by name through `Core\Reflect\ClassInfo::call` was no edge and no unfollowed call, so reach
answered `atLeast: false` with no tests for a method only such a call runs: a wrong complete answer.
Commit `503fafe34f` stopped that: while the index holds a `ClassInfo` `call` or `construct`, every
answer sets `atLeast` (`index.rs:5862`, `SymbolIndex::named_at_run_time`, `index.rs:3794`). Stage 3
narrows that to the calls whose class and name are both unknown.

## Standing decisions

**The answer is never too low. The user decided this.** `routes` and `tests` are every route and test
that may reach the method: a call is followed to every method it may run. A count may be too high, and
a test it names may never run the method. `atLeast` means the set may be too low, and it is set only
for a `ClassInfo` `call` or `construct` whose class and name are both unknown. The used-by lens shows
the same set, and its "static" mark is unchanged. A coverage report's count stays exact where one exists.
`rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method` is rewritten to this: the paragraph
at line 23 and "A count read off the graph is never too high" go, and the Declined bullet at line 60
("Following a call through a `callable` value or a `mixed` receiver") is replaced by a Declined bullet
*A lower bound*: a tool that selects tests by it skips a test it should run, and "at least" was on
almost every answer.

**What each kind of call reaches,** walking backwards from a method `M` in `reach.rs:53`:

- *Dispatch.* A call resolved to any method `M` overrides, from `SymbolIndex::overridden`
  (`index.rs:3670`), is a call that may run `M`, so its callers are followed like `M`'s own. That
  covers an interface method, an abstract method and a parent's method. A call resolved to a method
  that overrides `M` is not followed, because it never runs `M`, and `parent::m()` already resolves
  to the parent's method.
- *A `mixed` receiver.* `ExprInfo::ErasedCall { name }` and a call by name the checker did not
  resolve (`index.rs:5871`) are a call to every method named `name`. The index already posts it under
  `::name`. Reach follows each such entry's caller, so `Indexed::unfollowed` needs a caller per
  entry, as an `Occurrence` has.
- *A dynamic class.* `ExprInfo::ClassRefCall` and `ExprInfo::NewDynamic` are a call to the method or
  constructor they resolved to, and to every override of it below their bound (`SymbolIndex::overriders`,
  `index.rs:3710`). When the walk reaches one of those, the call is followed.
- *A callable value.* A method taken as a callable value (`ExprInfo::CallableRef`) is reached by the
  function that takes it, as a closure's call is (`rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method`
  line 30). It is also reached by every function that calls a callable value through
  `ExprInfo::CallThroughSignature` whose parameter count the method accepts, and by every function
  that passes a value that is not a fresh method reference or closure to a Core method parameter of
  a `callable` type. An erased `callable` fits every method. **Safe fallback** if the parameter-count
  fit misses a case: every function that calls a callable value.
- *Reflection.* A `ClassInfo` `call` or `construct` names its method by its `name` argument. A string
  literal names every method of that name. A `ClassInfo` the index can trace to its class names every
  method and the constructor of that class and of every class below it: the receiver is
  `Reflect::forClass(X::class)`, `Reflect::forClass('X')` or `Reflect::forObject($x)` with `$x` of a
  class type, written in the call or in a local assigned exactly once. With both known, it names that
  one method. With neither known, `atLeast` stays, as commit `503fafe34f` sets it. `Core\Program`
  names no method by a string: `implementing` returns objects whose calls are dispatch, and
  `constructors` returns callables.

**Every follow is an edge read off the index, never a second walk.** Each visited method costs its
own postings plus one lookup per method it overrides. **Memory:** the index adds the caller to each
`unfollowed` entry, and one entry per callable call, per callable passed to Core, and per `ClassInfo`
call, with its class and name when known, for as long as the file is indexed.
`crates/nvs-lsp/src/disk_index.rs:106`'s `FORMAT` moves by one for each stage that changes what is
written: `code-writes-fast` sets it to 13 first, so stage 2 sets it to 14 and stage 3 to 15 if both change it.

**`unused`, `delete`, `inline` and `signature` count a method a by-name call can name as used.** The
same names stage 3 records feed `SymbolIndex::unused` (`index.rs:3536`) and the checks at
`crates/nvs-lsp/src/inline.rs:484` and `crates/nvs-lsp/src/signature_change.rs:208`. This was the
session's call: a method that a `ClassInfo` call reaches by a computed name is otherwise listed as
unused and deleted, and the program throws when it runs. With both class and name unknown, no
method is listed as unused, which is what such a project's answers already say.

**The proof is a coverage run.** `reach_is_never_lower_than_a_coverage_run` in
`crates/nvs-cli/tests/code.rs` writes a project with one test per way stages 1 to 3 follow: an
interface call, a parent call, a `mixed` call, a `ClassRefCall`, a `NewDynamic`, a callable stored in a
property and called later, a callable passed to `Core\Arr::map`, a `ClassInfo::call` with a literal
name and one on a known class with a computed name. It runs `nvs test` with the JSON report and
`--coverage-lcov` (`rule:testing/coverage-report`), and for each test and each method whose body a
test reached, it checks that `nvs code reach --json` names that test and has `atLeast: false`.
`reach_sets_at_least_only_for_a_call_whose_class_and_name_are_unknown` adds one `ClassInfo::call` on
a `ClassInfo` from a parameter with a computed name and checks that every answer has `atLeast: true`.

**Lanes.** Every stage changes `crates/nvs-lsp/src/index.rs` and `reach.rs`, so the stages run in
order. The goal runs after `code-writes-fast`, which changes `index.rs`, `disk_index.rs`,
`crates/nvs-cli/src/code.rs` and `rule:tooling/nvs-code-answers-about-the-project`.

**Gate.** Stage 1 starts only when `docs/goals/code-writes-fast.md` is gone.

**Dispatch needs no flag on the call; every call may run an override.** Stage 1's session decided
this. A `ClassRefCall` resolves to `T`'s method, which is already an occurrence, so dispatch follows it
from every override below `T`. Telling a call that dispatches (`$x->f()`, `$cls::f()`) from one that
does not (`T::f()`, `new T()`) would need a flag per occurrence on disk and a second kind of edge, for
a count that may be too high anyway. So a direct `T::f()` and a `new T()` also count as calls that
may run an override: the count stays a bound from above, and the index stays one kind of edge
(*Simplicity*). A `new` is an edge of its own, `Indexed::constructs`, from the method that writes it
to the constructor its class declares or inherits, because before this stage no `new` reached a
constructor at all. `FORMAT` is 14 after stage 1, so stage 2 sets 15 and stage 3 16 if they change
what is written.

**A call of a callable value is one more `unfollowed` entry, posted under one key.** Stage 2's
session decided this. A `Call` node whose callee is not a function name (`ConstFetch`) or a closure
written in place (`Fn`) records `()`, or `()N` where the checker proved it through a signature of `N`
parameters (`CallThroughSignature`). A `Core` call whose `callable` parameter gets a value that is not
a `CallableRef` or a `Fn` node records `()`; a named or spread argument counts on any `Core` call that
has a `callable` parameter, because the flat walk cannot tell which parameter it lands on. Every such
entry is posted under the one key `()` (`unfollowed_key`), so `SymbolIndex::calls_a_value` is one
lookup, and reach reads it once per walk and filters it by `fits`: `()` fits every method, `()N` a
method with at least `N` parameters. No arity is kept on `Declaration`: a variadic method is never a
callable value (`E0793`), and a call with fewer arguments than a method requires only makes the count
higher. This keeps `Occurrence` one shape and `Declaration`'s layout unchanged (*Simplicity*).

**A `ClassInfo` call is one `unfollowed` entry of one of four shapes.** Stage 3's session decided
this. `reflected_symbol` (`crates/nvs-lsp/src/index.rs`) writes `<reflect>Class::name` with both
known, `<reflect>Class` with the class alone, `::name` with the name alone (the entry a `mixed`
receiver's call already is, so reach and `unfollowed` need nothing new for it), and
`NAMED_AT_RUN_TIME` with neither. A `construct` always knows its name, `constructor`, so it never
sets `atLeast`: with its class unknown it may run every constructor, which `::constructor` says.
Every `<reflect>` entry is posted under one key, as `()` is, and `SymbolIndex::reflection_names`
judges an entry against a method: its name fits, and the method's class is the traced class, a type
above it (an inherited method) or a class below it (a `forObject` on a variable is a bound). The
runtime checks that `call`'s object is exactly the described class, so the "below" half only counts
for `forObject`; it is kept for both, since the count may be too high (*Simplicity*).
`SymbolIndex::unfollowed` reads both lists, and is true for every method while a
`NAMED_AT_RUN_TIME` entry exists, so `unused`, `inline`, `signature` and `typed_parameter` follow
without a change of their own. A variable receiver is traced only when one `LocalDecl` with a value
or one plain `=` in the same method gives it a value.

## Stages

### 1. a call through an interface, an override, a mixed receiver or a dynamic class reaches every method it may run

**Does:** § *What each kind of call reaches*: dispatch, a `mixed` receiver and a dynamic class.

- [x] `crates/nvs-lsp/src/reach.rs:53`: for each visited method, follow the callers of each method
  `SymbolIndex::overridden` names, and stop setting `at_least` for an override (`reach.rs:70`). The
  module doc (`reach.rs:1`) says what is followed and what it spends.
  `rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method`.
- [x] `crates/nvs-lsp/src/index.rs:609`: each `unfollowed` entry keeps its caller, filled at
  `index.rs:5871` and `index.rs:5876`; `disk_index.rs` writes and reads it. Reach follows the callers
  of the `::name` entries for the visited method's name.
- [x] `crates/nvs-lsp/src/index.rs:5825`: `ExprInfo::ClassRefCall` and `ExprInfo::NewDynamic`
  (`crates/nvs-types/src/expr_table.rs:197`) record an edge to their target and a flag that the call
  also reaches the target's overriders. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/tests/index.rs:776`: the four tests of the `dispatch` check, beside
  `a_callable_value_makes_the_count_at_least`. Then `cargo test --test index reaches_every` once.
- [x] `docs/rules/ide/used-by-counts-the-routes-and-tests-that-reach-a-method.md:23`: the rewrite of
  § *The answer is never too low*, for dispatch and `mixed` receivers.

### 2. a method taken as a callable value is reached by its taker and by every function that runs a callable it fits

**Does:** § *What each kind of call reaches*: a callable value.

- [x] `crates/nvs-lsp/src/index.rs:5876`: a `CallableRef` is an edge from its taker to the method.
  Each `CallThroughSignature` records its caller and parameter count, and each Core call with a
  `callable` parameter given a value that is not a fresh reference or closure records its caller.
  `crates/nvs-lsp/src/disk_index.rs:106`: `FORMAT` moves by one.
- [x] `crates/nvs-lsp/src/reach.rs:53`: a visited method that is taken as a callable value follows
  those callers whose parameter count it accepts. It no longer sets `at_least`. Then `cargo build` and
  `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/tests/index.rs:776`: `a_callable_value_makes_the_count_at_least` is rewritten to
  `a_method_taken_as_a_callable_is_reached_by_its_taker`, and the other two tests of the `callables`
  check go beside it. Then `cargo test --test index callable` once.
- [x] `docs/rules/ide/used-by-counts-the-routes-and-tests-that-reach-a-method.md:23`: the callable
  sentence of § *What each kind of call reaches*.

### 3. a Core\Reflect call by name reaches each method it can name, and unused and the refactors count it

**Does:** § *What each kind of call reaches*: reflection, and § *`unused`, `delete`, `inline` and
`signature` count a method a by-name call can name as used*.

- [x] `crates/nvs-lsp/src/index.rs:5862`: record each `ClassInfo` `call` or `construct` with its
  caller, its class when the receiver traces to one, and its name when it is a string literal. Only
  the call with neither keeps the `NAMED_AT_RUN_TIME` entry (`index.rs:6222`).
- [x] `crates/nvs-lsp/src/reach.rs:53`: a visited method that such a call can name follows its caller.
  Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-lsp/src/index.rs:3536`, `crates/nvs-lsp/src/inline.rs:484` and
  `crates/nvs-lsp/src/signature_change.rs:208`: a method a recorded call can name counts as used, and
  every method does while a `NAMED_AT_RUN_TIME` entry exists.
- [x] `crates/nvs-lsp/tests/index.rs:811`: the three new tests of the `reflect` check beside
  `a_call_by_name_through_reflect_makes_every_count_at_least`, whose fixture's `ClassInfo` comes from
  a parameter so both stay unknown. Then `cargo test --test index reflect` once.
- [x] `docs/rules/ide/used-by-counts-the-routes-and-tests-that-reach-a-method.md:29`: the reflection
  sentence becomes § *What each kind of call reaches*'s reflection bullet. The `unused` sentence of
  `docs/rules/tooling/nvs-code-answers-about-the-project.md:8` names a method a by-name call can name.

### 4. a coverage run finds no test reach leaves out, and the website and proofs are paid

**Does:** § *The proof is a coverage run*, and what the goal owes the website.

- [ ] `crates/nvs-cli/tests/code.rs:1`: the two tests of the `never-too-low` check, per § *The proof
  is a coverage run*. Then `cargo test --test code reach` once.
- [ ] `crates/nvs-cli/src/code.rs:445`: the help text of `reach` says the answer names every route and
  test that may reach the method, and when `at least` is printed. `crates/nvs-cli/src/code.rs:2000`:
  the `at least` line says that a call by a name known only when the program runs may reach more.
- [ ] `docs/rules/tooling/nvs-code-answers-about-the-project.md:247`: the `reach` bullet says what the
  answer promises.
- [ ] `website/src/content/docs/tools/cli/index.mdx:92`: reread and stamp (`bun nv site --stamp`).
  `website/src/data/changes.json:1`: a `changed` entry for `nvs code reach` and the used-by lens.
- [ ] `bun nv proofs --owed --goal reach-follows-dispatch` names nothing.

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Written on 2026-12-15. Stages 1 to 3 are done. Stage 3: `occurrences` in
`crates/nvs-lsp/src/index.rs` writes each `ClassInfo` `call`/`construct` through `reflected_symbol`
(with `described_class`, `assigned_once`, `positional_arg`, `written_text`, `class_of`), as
§ *A `ClassInfo` call is one `unfollowed` entry of one of four shapes* says. `SymbolIndex::reflected`
and `SymbolIndex::reflection_names` read the `<reflect>` entries; `reach` follows them and
`SymbolIndex::unfollowed` counts them, and every method while `named_at_run_time`. `FORMAT` is 16.
Both rules say it. Green, run once by name: `cargo test --test index reflect` (4 tests; `BY_NAME`'s
`ClassInfo` now comes from a parameter of `Caller::run`, and the test also checks `unused` lists no
method). Build and clippy are green.

### Next

Stage 4, all five items, from `crates/nvs-cli/tests/code.rs`: the two `never-too-low` tests per
§ *The proof is a coverage run*. `REFLECT` in `crates/nvs-lsp/tests/index.rs` shows the receiver
shapes that trace (`forObject` on a typed local assigned once, `forClass(X::class)?->call`,
`forClass('X')?->construct`). `ClassInfo::call` throws unless the object is exactly the described
class, so the coverage fixture's computed-name call must pass an object of that exact class. Then
the `reach` help text at `crates/nvs-cli/src/code.rs:445` and `:2000`, the rule's `reach` bullet,
the website stamp and `changes.json`, and `bun nv proofs --owed --goal reach-follows-dispatch`.
Tests expected to go red at the gate: none known; `code_reach_says_at_least_when_a_call_is_not_followed`
in `nvs-cli` was not rerun, and its `ClassInfo` comes from a parameter, so it should stay "at least".

### Backlog
