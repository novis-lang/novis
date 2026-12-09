---
looper: 1
title: "a class value never leaves the compiled unit that wrote it"
summary: "Reached when a class value copied to a child of another unit or back arrives as the receiver's own class of that name or throws, every store throws for a class value at any depth, and an error names a value's kind by its word."
context: [crates/nvs-runtime/src/graph.rs, crates/nvs-runtime/src/value.rs, crates/nvs-stdlib/src/queue.rs, docs/rules/classes/graph-copy.md]
stages:
  - id: 1
    title: "a class value copied to another unit arrives as that unit's own class or throws"
    status: done
    context: [crates/nvs-host/src/isolate.rs, crates/nvs-runtime/src/host.rs, crates/nvs-runtime/src/object.rs]
  - id: 2
    title: "every store throws for a class value at any depth, and a check of a class value reads more than its tag"
    status: done
    context: [crates/nvs-stdlib/src/json.rs, crates/nvs-stdlib/src/session.rs, crates/nvs-runtime/src/helpers.rs, crates/nvs-runtime/src/callable.rs]
  - id: 3
    title: "every thrown error names a value's kind by its word, and the rule and the website say what is true"
    status: done
    context: [crates/nvs-stdlib/src/reflect.rs, crates/nvs-stdlib/src/cache.rs]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: cross-unit
    stage: 1
    name: "a class value sent to a spawned script and one returned from it is the receiver's own class of that name, and a name the receiver does not have throws"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/isolate/a-class-value-sent-to-another-script-is-that-script-s-own-class-or-an-error.nvst]
    timeout: 1800
  - id: stores
    stage: 2
    name: "a class value in a property of an object, at any depth, throws when the object is queued, cached, put in a session or bound to a query"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/class/a-class-value-inside-a-stored-object-is-an-error-at-any-depth.nvst]
    timeout: 1800
  - id: kind-words
    stage: 3
    name: "no error a program can catch contains the text 'got tag'"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/error/a-wrong-value-is-named-by-its-kind-word.nvst]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, class-values-stay-home]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, class-values-stay-home]
    timeout: 900
---

# a class value never leaves the compiled unit that wrote it

## Why

A class value (`class<T>`, `rule:types/class-reference`) is one word: the address of a class
descriptor in the compiled unit that wrote it. The review of 0.0.7 read how such a value moves between
units. None of it was run.

- The graph copy (`rule:classes/graph-copy`) copies a class value as a plain word at every door except
  the encoded one (`walk`, `crates/nvs-runtime/src/graph.rs:320`, the arm at `:355`; the bytes door
  refuses it at `:342`). `Live::admit` (`graph.rs:586`) checks that the receiver has the same class,
  and it runs for objects only.
- The live copy `copy_graph_to` carries arguments into a task and the answer out
  (`crates/nvs-host/src/isolate.rs:784`, `:1719`), and it is used by sockets, server-sent events and
  dispatch (`crates/nvs-stdlib/src/socket.rs:1034`, `crates/nvs-stdlib/src/sse.rs:617`,
  `crates/nvs-runtime/src/dispatch.rs:1448`).
- A child started with `spawn script "file.nvs"` is another compiled unit with its own class table
  (`crates/nvs-stdlib/src/script.rs:897`, `Entry::program` at `crates/nvs-runtime/src/host.rs:306`,
  `resolve` at `crates/nvs-cli/src/script.rs:3752`). A method entry uses the parent's table and is not
  affected.

So a class value sent to a spawned script arrives as an address into the sender's unit. Typed code
compares it against the receiver's own descriptors (`ClassDescIn`, `crates/nvs-ir/src/ir.rs:1720`) and
does not accept it. Erased code does: the property check for a `class<T>` property compares by name
(`SlotCheck::ClassRef`, `crates/nvs-runtime/src/object.rs:7838`), and `new` on the value builds an
object with the sender's layout (`nvs_object_new_dynamic`, `object.rs:5635`). Nothing keeps the
sender's unit loaded while the receiver has the word. A reload that drops the sender's unit leaves the
receiver with an address of freed memory. That is memory safety across an isolation line, which is the
first priority.

Four smaller things were read on the way:

- `holds_class` (`crates/nvs-stdlib/src/queue.rs:3929`) looks for a class value in a job's arguments
  and misses one in a `class<T>` property of a class instance, and one below its depth bound. The JSON
  encoder then writes the class's name as a string (`crates/nvs-stdlib/src/json.rs:1883`), and the job
  gets a string where the code passed a class.
- `element_has_tag` (`crates/nvs-runtime/src/helpers.rs:2554`) and the parameter check at
  `crates/nvs-runtime/src/callable.rs:1047` accept any class value for a `class<T>` type, because
  they read the tag alone.
- The tag `Tag::Class` has three payload meanings (`crates/nvs-runtime/src/value.rs:919`, `:946`,
  `:975`): a class descriptor, a shape codec and a source constant. `named_class` (`value.rs:891`)
  trusts its caller to know which.
- Errors a program can catch say "got tag 9" (`crates/nvs-stdlib/src/cache.rs:2060`, `:2076`, and 381
  places in 84 files under `crates/`). A tag number is an internal.

## Standing decisions

**The live copy maps a class value to the receiver's class.** `Live` knows the receiver's class table,
as `admit` shows. For a class value it compares the sender's table with the receiver's. When they are
the same table, it copies the word, which is what happens today and costs one pointer compare. When
they differ, it looks the class up by its full name in the receiver's table, as `admit` does for an
object, and writes the receiver's descriptor. A name the receiver does not have throws the error an
object of an unknown class throws. The copy never writes an address of another unit.

**The same answer on the way back.** The answer of a spawned script goes through the same door
(`isolate.rs:1719`), so a class value a child returns is the parent's own class or an error. Sockets,
server-sent events and dispatch stay inside one unit and take the equal-table path.

**Cost.** One name lookup per class value copied, the same lookup `admit` already makes per object.
`Live` does not know the sender's table, and threading it through every caller of `copy_graph_to`
buys one hash lookup per class value, which are rare in a copy. Simplicity wins over that saving. A
copy with no class value pays nothing. The function `declared` in `graph.rs` is the one lookup both
use.

**A store refuses a class value where it encodes.** The refusal moves from `holds_class` into the walk
each store's encoder already makes, so depth and object properties are covered by the walk itself:
the queue's argument encoder, the cache and the session (`encoded`,
`crates/nvs-stdlib/src/session.rs:2020`, which already refuses through `graph.rs:342`), and the
database's parameter binding (`unbindable`, `crates/nvs-db/src/sql.rs:946`, which already says
"Convert it with `as string`"). The queue throws the same error and gives the same advice.
`holds_class` is removed when its last caller is. `Core\Json::encode` keeps writing the name: a
program that encodes a class value to JSON asked for text.

**A check of a class value reads the descriptor.** `element_has_tag` and the callable parameter check
compare the value's class with the type's bound when the type is `class<T>`. `as array<class<Shape>>`
does not compile (E0711, checked by the review), so the first item of stage 2 looks for a program that
reaches either check with a wrong class. If there is none, the item pins that with a conformance case
and a line in the module doc, and changes no code.

**One assertion for the three payloads.** `named_class` gets a debug assertion that its word is a
class descriptor. A separate tag for each payload is in `### Backlog`: it touches every reader of the
tag.

**A kind is named by its word.** One function gives the word for a value's kind, the same word
`Core\Reflect::typeOf` gives (`kind_of`, `crates/nvs-stdlib/src/reflect.rs:2538`): "expected a string,
got a class". Every error a program can catch uses it. An internal assertion that can only fire on a
compiler bug keeps its tag number, because the number is what the person debugging the compiler needs.

**Every "got tag" message is an assertion.** Stage 3's sweep found 381 "got tag" texts under
`crates/`, and every one is a `Fault::fatal` whose doc says the checker refuses the call first, so
each keeps its tag number. `cache.rs:2060` and `:2076` and the queue's are among them. The catchable
errors that named a kind badly were elsewhere: `Core\Bytes::pack` said "a Str", and a malformed
value was a tag number in `Core\Out::capture` and `Core\Json::encode`. The one function is
`nvs_runtime::describe_value` (`crates/nvs-runtime/src/object.rs`), which joined the two describers
the runtime had. Every crate that builds an error text already depends on `nvs-runtime`.
`reflect.rs`'s `kind_of` gives the `TypeKind` ordinal, not a word, so it stays. An enum case in a
`mixed` is its backing integer, so it is named "an int", as `Core\Reflect::typeOf` names it.

**Tests.** The conformance cases of the three checks, with `Shape`, `Circle` and `Square` as fixtures.
One attack under `tests/hostile/lang/concurrency/a-child-shares-nothing/`: a parent sends a class
value to a child script that declares a class of the same name with other properties, and the child
tries to build an object with the parent's layout.

**Website.** Two `website/src/data/changes.json` entries of kind `fixed`: a class value passed to
`spawn script`, and a class value inside an object given to `Core\Queue::push`. One entry of kind
`changed` for the wording of type errors, under the feature the first changed message belongs to.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `graph.rs`. Stage 2 owns the encoders. Stage 3 touches many files for one
mechanical change and runs last, so no other stage rebases over it. No other goal of this review
edits `graph.rs` or `value.rs`.

## Stages

### 1. a class value copied to another unit arrives as that unit's own class or throws

- [x] `tests/conformance/isolate/a-class-value-sent-to-another-script-is-that-script-s-own-class-or-an-error.nvst:1`:
  a class value as an argument, inside an array, and as the answer; a class both units declare, and one
  only the sender declares. Written first. `rule:classes/graph-copy`.
- [x] `crates/nvs-runtime/src/graph.rs:355`: the `Live` door maps the value as § *The live copy maps a
  class value to the receiver's class* says. The other doors are unchanged.
- [x] `crates/nvs-runtime/src/graph.rs:586`: `admit` and the new mapping share the lookup by name, so
  an object and a class value of the same unknown class give the same error.
- [x] `tests/hostile/lang/concurrency/a-child-shares-nothing/`: the attack of § *Tests*, with the next
  free number. Its comments follow AGENTS.md § *Text an end user reads*.
- [x] `crates/nvs-runtime/src/value.rs:891`: the debug assertion in `named_class`.

### 2. every store throws for a class value at any depth, and a check of a class value reads more than its tag

- [x] `crates/nvs-runtime/src/helpers.rs:2554` and `crates/nvs-runtime/src/callable.rs:1047`: the
  search of § *A check of a class value reads the descriptor*, then the fix or the pinning case.
- [x] `tests/conformance/class/a-class-value-inside-a-stored-object-is-an-error-at-any-depth.nvst:1`:
  a class value in a property of an object, two objects deep and in an array of objects, given to the
  queue, the cache, a session and a query parameter.
  `rule:concurrency/a-cached-value-is-copied-across-the-boundary`.
- [x] `crates/nvs-stdlib/src/queue.rs:3929`: the queue's encoder refuses the value where it walks, and
  `holds_class` goes. `crates/nvs-stdlib/src/json.rs:1883` is unchanged for `Core\Json::encode`.
- [x] `tests/conformance/class/a-class-value-leaving-the-program-is-its-name-or-an-error.nvst:1`: the
  existing case stays green, and gets the queue beside the stores it already names.

### 3. every thrown error names a value's kind by its word, and the rule and the website say what is true

**Split:** an `Explore` subagent first lists every `got tag` under `crates/`, as `file:line` and one
of *thrown* or *assertion*. The session lands the one function and converts `cache.rs` and `queue.rs`
itself. Then writing subagents convert the rest, one per crate folder, side by side. Their files are
disjoint, none of them builds, and the session builds once they all end.

- [x] `crates/nvs-stdlib/src/reflect.rs:2538`: the function that gives a kind's word is reachable from
  every crate that builds an error text, without a new dependency between crates. If `nvs-runtime`
  needs it, it lives there and `reflect.rs` calls it.
- [x] `crates/nvs-stdlib/src/cache.rs:2060`, `:2076` and the queue's messages: converted by the
  session, as the shape the subagents follow.
- [x] Every *thrown* hit of the list: converted. Every *assertion* hit: unchanged.
- [x] `tests/conformance/error/a-wrong-value-is-named-by-its-kind-word.nvst:1`: one wrong value per
  kind against three members of different classes, and the message holds the word.
- [x] `docs/rules/classes/graph-copy.md:1`: the rule says what the live door does with a class value,
  and what a store does. `docs/rules/types.md:3201`: `rule:types/class-reference` says a class value
  belongs to its unit.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*. The pages of `spawn script`,
  `class<T>` and `Core\Queue::push` are reread and stamped with `bun nv site --stamp`.
  `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal class-values-stay-home`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done. The `cross-unit`, `stores`, `kind-words` and `proofs` checks are green.

Stage 3 found that every "got tag" message is an internal assertion (see § *Standing decisions*), so
none changed. `nvs_runtime::describe_value` is the one function that names a value in a catchable
error: "a string", "`null`", "a `bytes` value", "a `class<Box>` value". The covariant checks, the call
of a non-callable, `Core\Bytes::pack`, `Core\Out::capture` and `Core\Json::encode` use it. Seven
conformance cases changed their expected text from "a value of type `string`" or "a Str" to it, and
each was run once by name and passes. `tests/conformance/error/a-wrong-value-is-named-by-its-kind-word.nvst`
is new.

`rule:classes/graph-copy` and `rule:types/class-reference` say what a class value does at the live
door and in a store. `website/src/data/changes.json` has four entries. The about.md pages of
`spawn script` and `Core\Queue::push` say what happens to a `class<T>` value, are newcomer-reviewed and
stamped. The stage-1 to stage-3 cases now carry `// covers:` markers. The perf figures of every json,
bytes, out and queue member were recorded with the release binary.

No test is expected to go red. Stage 1's run named
`tests/conformance/core/task-after-response-deadline-of-zero-or-less-is-already-over.nvst` red; it
spawns no class value.

### Next

Stage 4 closes the goal. This goal is not the chain's full gate unless the pack says so: run
`cargo build`, `cargo clippy --all-targets -- -D warnings`, the goal's own cases by name (the four
checks above), and `bun nv close --goal class-values-stay-home`. Fix each red it names. Before
deleting this file, move the decision under § *Standing decisions* that only this file holds
(*Every "got tag" message is an assertion*) into `describe_value`'s doc, which already says it.

### Backlog`: it touches every reader of the
tag.

**A kind is named by its word.** One function gives the word for a value's kind, the same word
`Core\Reflect::typeOf` gives (`kind_of`, `crates/nvs-stdlib/src/reflect.rs:2538`): "expected a string,
got a class". Every error a program can catch uses it. An internal assertion that can only fire on a
compiler bug keeps its tag number, because the number is what the person debugging the compiler needs.

**Every "got tag" message is an assertion.** Stage 3's sweep found 381 "got tag" texts under
`crates/`, and every one is a `Fault::fatal` whose doc says the checker refuses the call first, so
each keeps its tag number. `cache.rs:2060` and `:2076` and the queue's are among them. The catchable
errors that named a kind badly were elsewhere: `Core\Bytes::pack` said "a Str", and a malformed
value was a tag number in `Core\Out::capture` and `Core\Json::encode`. The one function is
`nvs_runtime::describe_value` (`crates/nvs-runtime/src/object.rs`), which joined the two describers
the runtime had. Every crate that builds an error text already depends on `nvs-runtime`.
`reflect.rs`'s `kind_of` gives the `TypeKind` ordinal, not a word, so it stays. An enum case in a
`mixed` is its backing integer, so it is named "an int", as `Core\Reflect::typeOf` names it.

**Tests.** The conformance cases of the three checks, with `Shape`, `Circle` and `Square` as fixtures.
One attack under `tests/hostile/lang/concurrency/a-child-shares-nothing/`: a parent sends a class
value to a child script that declares a class of the same name with other properties, and the child
tries to build an object with the parent's layout.

**Website.** Two `website/src/data/changes.json` entries of kind `fixed`: a class value passed to
`spawn script`, and a class value inside an object given to `Core\Queue::push`. One entry of kind
`changed` for the wording of type errors, under the feature the first changed message belongs to.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `graph.rs`. Stage 2 owns the encoders. Stage 3 touches many files for one
mechanical change and runs last, so no other stage rebases over it. No other goal of this review
edits `graph.rs` or `value.rs`.

## Stages

### 1. a class value copied to another unit arrives as that unit's own class or throws

- [x] `tests/conformance/isolate/a-class-value-sent-to-another-script-is-that-script-s-own-class-or-an-error.nvst:1`:
  a class value as an argument, inside an array, and as the answer; a class both units declare, and one
  only the sender declares. Written first. `rule:classes/graph-copy`.
- [x] `crates/nvs-runtime/src/graph.rs:355`: the `Live` door maps the value as § *The live copy maps a
  class value to the receiver's class* says. The other doors are unchanged.
- [x] `crates/nvs-runtime/src/graph.rs:586`: `admit` and the new mapping share the lookup by name, so
  an object and a class value of the same unknown class give the same error.
- [x] `tests/hostile/lang/concurrency/a-child-shares-nothing/`: the attack of § *Tests*, with the next
  free number. Its comments follow AGENTS.md § *Text an end user reads*.
- [x] `crates/nvs-runtime/src/value.rs:891`: the debug assertion in `named_class`.

### 2. every store throws for a class value at any depth, and a check of a class value reads more than its tag

- [x] `crates/nvs-runtime/src/helpers.rs:2554` and `crates/nvs-runtime/src/callable.rs:1047`: the
  search of § *A check of a class value reads the descriptor*, then the fix or the pinning case.
- [x] `tests/conformance/class/a-class-value-inside-a-stored-object-is-an-error-at-any-depth.nvst:1`:
  a class value in a property of an object, two objects deep and in an array of objects, given to the
  queue, the cache, a session and a query parameter.
  `rule:concurrency/a-cached-value-is-copied-across-the-boundary`.
- [x] `crates/nvs-stdlib/src/queue.rs:3929`: the queue's encoder refuses the value where it walks, and
  `holds_class` goes. `crates/nvs-stdlib/src/json.rs:1883` is unchanged for `Core\Json::encode`.
- [x] `tests/conformance/class/a-class-value-leaving-the-program-is-its-name-or-an-error.nvst:1`: the
  existing case stays green, and gets the queue beside the stores it already names.

### 3. every thrown error names a value's kind by its word, and the rule and the website say what is true

**Split:** an `Explore` subagent first lists every `got tag` under `crates/`, as `file:line` and one
of *thrown* or *assertion*. The session lands the one function and converts `cache.rs` and `queue.rs`
itself. Then writing subagents convert the rest, one per crate folder, side by side. Their files are
disjoint, none of them builds, and the session builds once they all end.

- [x] `crates/nvs-stdlib/src/reflect.rs:2538`: the function that gives a kind's word is reachable from
  every crate that builds an error text, without a new dependency between crates. If `nvs-runtime`
  needs it, it lives there and `reflect.rs` calls it.
- [x] `crates/nvs-stdlib/src/cache.rs:2060`, `:2076` and the queue's messages: converted by the
  session, as the shape the subagents follow.
- [x] Every *thrown* hit of the list: converted. Every *assertion* hit: unchanged.
- [x] `tests/conformance/error/a-wrong-value-is-named-by-its-kind-word.nvst:1`: one wrong value per
  kind against three members of different classes, and the message holds the word.
- [x] `docs/rules/classes/graph-copy.md:1`: the rule says what the live door does with a class value,
  and what a store does. `docs/rules/types.md:3201`: `rule:types/class-reference` says a class value
  belongs to its unit.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*. The pages of `spawn script`,
  `class<T>` and `Core\Queue::push` are reread and stamped with `bun nv site --stamp`.
  `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal class-values-stay-home`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done, and the `cross-unit` and `stores` checks are green.

Stage 2's search found no wrong class reaching `element_has_tag`: `as array<class<T>>` is E0711.
The bare-callable check already reads the class through the whole declared type, alone and in an
array. `a-callable-parameter-of-a-class-reference-type-checks-the-class.nvst` pins it, and
`element_has_tag`'s doc says why. The search found two compiler panics instead, now fixed in
`crates/nvs-types/src/expr/type_test.rs` (`conversion_only_part`). `is array<class<T>>`, `is
?array<class<T>>` and `is { k: class<T> }` are E0867, and `as { k: class<T> }` is E0711
(`tests/conformance/reject/a-class-reference-inside-an-array-or-a-shape-is-no-type-test-target.nvst`).
The E0711 help text changed, so two existing reject cases were updated.

The queue now encodes with `crate::json::stored` (`crates/nvs-stdlib/src/json.rs`), which stops
the encoder's own walk at a class value with the queue's `LogicError`. `holds_class` is gone. The
case that was really broken is a `toJson` that writes a class value: a derived class with a
`class<T>` property is E0756, and a class with neither is refused by JSON. The cache and the session
already refused at any depth. A query parameter refuses every object and array.

No test is expected to go red. Stage 1's run named
`tests/conformance/core/task-after-response-deadline-of-zero-or-less-is-already-over.nvst` red; it
spawns no class value, and the gate reads it.

### Next

Stage 3 from its first item: `kind_of` in `crates/nvs-stdlib/src/reflect.rs` (near `:2538`), then
the "got tag" messages in `crates/nvs-stdlib/src/cache.rs` (near `:2060`, `:2076`) and the queue,
then the sweep. The list of "got tag" sites goes to an `Explore` subagent first. The
`website/src/data/changes.json` entries of § *Website* also name the two fixes above: the
`spawn script` class value and a `toJson` class value in `Core\Queue::push`. Add a line for
`is array<class<T>>` (E0867) under `rule:types/type-test`'s feature.

### Backlog

- A tag of its own for a shape codec and for a source constant, so `Tag::Class` means one thing. It
  touches every reader of the tag in the runtime and the code generator.
- `new $c()` over a `class<Shape>` whose bound declares no constructor skips the subclass's
  constructor. A promoted `string` property with a default stays null, and `echo` of it aborts the
  process ("null reference produced", `crates/nvs-runtime/src/string.rs:676`). Shape: `abstract
  class Shape` with no constructor, `final class Circle extends Shape { public function
  constructor(public string $label = "x") {} }`, then `var $k = Circle::class as class<Shape>; echo
  (new $k())->describe();`. It is outside this goal's lanes and needs a goal of its own
  (`rule:types/class-reference-sites`).
