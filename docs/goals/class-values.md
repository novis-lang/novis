---
looper: 1
title: A class value is a value of its own at run time
summary: "Reached when a class<T> value carries a tag of its own wherever it is a Value, so Core\\Arr, Core\\Test::assertSame, ??, isset, is null and a mixed compare it by the class it names, a null ?class<T> converts to a null ?string, text outputs write the class name, stores that read a value back throw an error that names as string, and the rule, the help and the website say so."
context: [docs/rules/types/class-reference.md, crates/nvs-runtime/src/value.rs, crates/nvs-codegen/src/ty.rs, crates/nvs-runtime/src/identity.rs]
stages:
  - id: 1
    title: the rule and the module docs say a class value has a tag of its own
    status: done
    context: [crates/nvs-runtime/src/object.rs, crates/nvs-ir/src/ty.rs, docs/agent/doc-style.md]
  - id: 2
    title: a class value is stored under Tag::Class, and identity, hash, ?? and isset read it
    status: done
    context: [crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/helpers.rs, crates/nvs-ir/src/lower/convert.rs, crates/nvs-ir/src/lower/expr.rs, crates/nvs-ir/src/lower/mod.rs, tests/conformance/class/]
  - id: 3
    title: every reader of a tag has a class row
    status: done
    context: [crates/nvs-stdlib/src/json.rs, crates/nvs-stdlib/src/test.rs, crates/nvs-stdlib/src/cache.rs, crates/nvs-stdlib/src/session.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-runtime/src/descriptions.rs]
  - id: 4
    title: the feature proofs, the help and the website
    status: done
    context: [docs/agent/testing.md, docs/agent/prose.md, website/src/data/changes.json]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: compares-by-class
    stage: 2
    name: "Core\\Arr, Core\\Test::assertSame, ??, isset, is null and a mixed compare a class value by the class it names, and a null ?class<T> converts to a null ?string"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/class/a-class-value-compares-by-the-class-it-names-everywhere.nvst]
    timeout: 1800
  - id: class-tag
    stage: 2
    name: "a class value is stored under Tag::Class, identity and hash read its address, and a by-reference slot is never read as a class"
    run: [cargo, test, --lib, class_value]
    tests: [a_class_value_is_identical_only_to_the_same_class, a_class_value_hashes_by_its_class, a_class_value_is_never_null, a_by_reference_slot_is_never_read_as_a_class]
    timeout: 1800
  - id: class-leaves
    stage: 3
    name: "a class value is its name in JSON, a test message and the debug viewer, and a cache, session, queue or database parameter throws an error that names as string"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/class/a-class-value-leaving-the-program-is-its-name-or-an-error.nvst]
    timeout: 1800
---

# A class value is a value of its own at run time

## Why

A `class<T>` value is stored in a `Value` under `Tag::Null`, with the descriptor address in the payload
(`crates/nvs-codegen/src/ty.rs:107`). That encoding was made for late static binding's slot 0, where a
descriptor never left compiled code. `rule:types/class-reference` then made `class<T>` a type written
everywhere, so a class value now sits in arrays, properties, `mixed` and `Core` arguments. Typed
compiled code reads the payload, so `==` is right. Every runtime reader decides by the tag and sees
`null`:

- `Core\Arr::contains([A::class], B::class)` is `true`, `keyOf` finds it at `0`, and `unique` over two
  classes keeps one.
- `$arr['k'] ?? X::class` takes the fallback for a present class, and `isset` is `false`.
- `Core\Test::assertSame(A::class, B::class)` passes.
- `Core\Json::encode` of an `array<class<T>>` writes `[null,null]`.
- A class value in a `mixed` is `== null` and `is null`.
- A `?class<T>` holding `null` converts with `as ?string` to `""` (a missing zero-word row, a separate
  cause).

The rule says two class references compare by descriptor identity and nothing else is ever equal to
one, so each item is a bug against it. The same encoding is also a safety cost: `Value::as_class_desc`
(`crates/nvs-runtime/src/value.rs:870`) reads any non-zero `Tag::Null` payload as a descriptor, and
`Ty::Ref`'s staged slot address uses the same encoding. Only the static type keeps one from being read
as the other.

## Standing decisions

The user's calls (2026-11-30), not to be reopened:

- **A class value has a tag of its own, `Tag::Class`.** Storing the class name as a string was declined:
  a class in a `mixed` would equal the string `"Dog"`, which the rule's equality domain forbids. A
  checker warning alone was declined: `??`, `isset` and `mixed` stay wrong under it. The reporter's ask
  for an interim warning is declined with it, because the runtime is fixed.
- **The goal runs before `contains-index`.** Both change `crates/nvs-runtime/src/identity.rs` and
  `crates/nvs-stdlib/src/arr.rs`, and the value index hashes through `value_hash`.
- **Where a class value leaves the program:** a text output writes the class's name, because
  `class<T> → string` is total (JSON, a `Core\Test` failure message, the debug viewer, a log). A store
  that reads a value back (`Core\Cache`, the session, `Core\Queue`, a database parameter) throws a
  `LogicError` whose message says to convert with `as string`. Reading the name back would give a
  `string`, not the class, and a descriptor address is valid only inside its compiled unit.

The session's calls, each with its fallback:

- **The payload is the descriptor address, and it is never refcounted.** A sweep, a retain and a release
  treat `Tag::Class` as they treat `Tag::Int`. `Value::tag()` returns `Tag::Class` (it is not folded the
  way an enum tag is).
- **One encoding, everywhere a `Ty::ClassDesc` becomes a `Value`**, the late-static-binding slot 0
  included. A non-null descriptor is `Tag::Class`; the zero word of a `?class<T>` is `Tag::Null` with
  payload `0`. Every store selects the tag on the word being zero (`Emitter::class_tag_word`), because
  `class<T>` and `?class<T>` are one `Ty::ClassDesc` below the checker. The shape codec and the source
  carrier ride a `Ty::ClassDesc` word too, so `Value::shape_codec` and `Value::source_const` take the
  same encoding and their readers read `Tag::Class`.
- **`Value::fits_tag` is the one check of a declared tag.** A slot whose tag is `Tag::Class` also takes
  the `null` zero word: a callable parameter's nibble (`nvs_ir::lower::param_tag_nibble` gives
  `ClassDesc` 13), a property's declared tag and a `SlotCheck::Tag`.
- **`mixed as class<T>` also reads a string in the `mixed` by name**, as `string as class<T>` does. A
  subject that is not a string passes the candidate's own name to `nvs_str_eq`, so the call never reads
  another type's payload.
- **`Core\Reflect::TypeKind` gets a `Class` case (10).** Its roster is one case per tag, so a class value
  has its own case. Two examples and one conformance case that match on it exhaustively gained the arm.
- **`Ty::Ref` keeps `Tag::Null`**, and `as_class_desc` reads `Tag::Class` alone, so a staged
  by-reference slot can never be read as a descriptor.
- **Identity is the address, and the hash is the address.** A class value is truthy. Ordering one stays
  refused, at run time as every other unordered value is.
- **`as class<T>` from a `mixed`** reads a `Tag::Class` subject by identity, as a `Ty::ClassDesc` one is,
  in `emit_class_desc_in` (`crates/nvs-codegen/src/emit.rs:4112`).
- **Decoding JSON into a `class<T>` property is not in this goal.** If `#[Json\Derive]` accepts such a
  property today, the session records a gap under `data/gaps/` and goes on.
- **The rule is written once**, as a paragraph *At run time* in `rule:types/class-reference`, and the
  module docs that state the old encoding are rewritten to point at it.
- **A diagnostic record has a node of its own for a class value, `Node::Class { name }`**
  (`crates/nvs-render/src/lib.rs`). It renders `class(Circle)` in plain text and HTML, and
  `{"$classValue":"Circle"}` in JSON, because `$class` alone is an object's key. The debugger and the
  spool name its type `class<Circle>`. A text node was declined: `Core\Debug::render` printed
  `string(6) "Circle"`, which shows a class as a string. Fallback: a text node again.
- **A value that crosses into an extension throws an `ExtensionError`, not a `LogicError`,** because
  every other refusal in `crossed()` (`crates/nvs-cli/src/extensions.rs`) throws that class. The
  message says to convert with `as string`. Fallback: a `LogicError` through a second return shape.
- **The byte carrier refuses a class value in one place, the shared graph walk** (`graph.rs`, `Door::Bytes`).
  That covers `Core\Cache`, the session and `Core\Serialize::encode`. The live copy still moves the word.
  `Core\Queue` checks its arguments before the JSON encoder runs. A database parameter is refused in
  `nvs_db::sql::unbindable`, which all four drivers reach. A signed payload (`signature.rs`) throws too,
  because reading it back gives exact types.
- **A `class<T>` slot's check is a row of its own, `SlotCheck::ClassRef`, and it refuses `null`.** A
  `?class<T>` is a union, so its `null` arm admits the zero word. A wrong class throws the
  `RuntimeError` every erased property write already throws, not a `LogicError`, so one write path
  has one error class. Fallback: reuse `SlotCheck::Class` with a descriptor branch.

## Stages

### 1. the rule and the module docs say a class value has a tag of its own

- [x] `docs/rules/types/class-reference.md` gets the paragraph: a class value is a value of its own with
  its own tag, compares and hashes by its class everywhere, and where it leaves the program (text writes
  the name, a store throws naming `as string`). What it spends: nothing per request.
- [x] The decision at `crates/nvs-runtime/src/object.rs:73` is rewritten: the called class travels in
  slot 0 as a `Tag::Class` value. `nvs_ir::Ty::ClassDesc`'s doc at `crates/nvs-ir/src/ty.rs:315`, and
  `Value::class_desc` / `as_class_desc` at `crates/nvs-runtime/src/value.rs:848`, say the same.

### 2. a class value is stored under Tag::Class, and identity, hash, ?? and isset read it

**Split:** first, a read-only subagent lists every `match` or `matches!` on a `Value`'s tag in
`crates/` (about 137) as `file.rs:NN what it does with Tag::Null`, so stage 3 starts from a list. The
session writes stage 2 itself; the files of this stage are one group.

- [x] `Tag::Class` in `crates/nvs-runtime/src/value.rs:51`; `Value::class_desc` writes it and
  `as_class_desc` reads it alone (`value.rs:848`, `value.rs:870`).
- [x] `tag_of` at `crates/nvs-codegen/src/ty.rs:107` and `store_value` at
  `crates/nvs-codegen/src/emit.rs:5687`: a descriptor stores `Tag::Class`, and a nullable one selects
  `Tag::Null` for the zero word. `nvs_class_desc_name` at `crates/nvs-runtime/src/helpers.rs:145`
  expects `Tag::Class`.
- [x] `value_identical` and `value_hash` at `crates/nvs-runtime/src/identity.rs:225` and
  `identity.rs:367` get the class row, with the four unit tests the check `class-tag` names.
- [x] `as class<T>` from a `mixed` reads a `Tag::Class` subject (`emit_class_desc_in`,
  `crates/nvs-codegen/src/emit.rs:4112`), and `?class<T>` `as ?string` gives `null` for the zero word
  (`crates/nvs-ir/src/lower/convert.rs:186`).
- [x] The conformance case the check `compares-by-class` names, with classes `Shape`, `Circle`,
  `Square`: `contains`, `keyOf`, `unique`, `??`, `isset`, `is null` on a `mixed`, `assertSame` and
  `as ?string`.

### 3. every reader of a tag has a class row

**Split:** the list from stage 2 is cut by file into disjoint batches for writing subagents on the
session's model. None of them builds; the session builds once they all end.

- [x] `Core\Json::encode` writes the name (`crates/nvs-stdlib/src/json.rs:1837`, and the type name at
  `json.rs:6760`).
- [x] `Core\Test`'s value printing writes the name (`crates/nvs-stdlib/src/test.rs:4835`), and
  `assertSame` reaches identity (`test.rs:4008`).
- [x] The debug viewer and `crates/nvs-runtime/src/descriptions.rs:158` show the name.
- [x] `Core\Cache`, the session (`crates/nvs-stdlib/src/session.rs:2020`), `Core\Queue` and every database
  driver's parameter binding throw a `LogicError` that says to convert with `as string`.
- [x] Every other site on the list has its row, or a one-line reason in the commit body why `Tag::Null`'s
  arm is right for it.
- [x] The conformance case the check `class-leaves` names.
- [x] A `class<T>` slot checks the class, not only the tag: `SlotCheck` gets a class-reference row that
  tests the descriptor against `T` (`crates/nvs-runtime/src/object.rs`, `SlotCheck::admits`), with a
  conformance case where an erased write of a `class<Rock>` into a `class<Shape>` property throws.

### 4. the feature proofs, the help and the website

- [x] `bun nv proofs --owed --goal class-values`, and every proof it names, held to AGENTS.md § *Text an
  end user reads*.
- [x] A `website/src/data/changes.json` entry for `class<T>`, and `bun nv site --check stale changes
  review` green.

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stage 4 is done (`292031e725` and the perf commit). `Core\Reflect::TypeKind`'s about.md, card and
first example show the `Class` case. The `class<T>` details page
(`docs/examples/lang/types/callable-classes-object-shapes/details.md`) says how a class value
behaves in a `mixed` and where it leaves the program. `changes.json` has a breaking entry with
`instead`, and the newcomer review is stamped. All 125 stale perf figures are recorded, so
`bun nv proofs --owed --goal class-values` owes nothing and `site --check stale changes review` is
green.

Stages 1, 2 and 3 are done (`335a0e3867`, `a75457010e`, `415636de3b` and the slot-check commit).
A `class<T>` slot's check is `SlotCheck::ClassRef(label)` (`crates/nvs-runtime/src/object.rs`,
`SlotCheck::admits`; `nvs_ir::lower::slot_check` makes it from `CheckedTy::ClassRef`, and
`deep_check` always keeps it). An erased or reflective write of a class outside `T` throws a
`RuntimeError`, pinned by
`tests/conformance/class/an-erased-write-to-a-class-reference-property-checks-the-class.nvst`, and
the rule's *At run time* paragraph says so. The check `class-leaves` is green. `cargo build` and
`cargo clippy --all-targets -- -D warnings` are clean.

The nightly CI reds the sweep named are not this goal's. The run (47514315830) tested `9967a08c26`,
346 commits old. Its `supply chain` red is fixed by `4dd94ddd91` (wasmtime 50.0.4), and the Windows
proofs and tests are green on the push run of `d5a5f4ef98`. What stays red on Linux and macOS is the
memory suites (Backlog).

### Next

1. **Stage 5.** Close the goal as the pack says: at a close, `cargo build`, `cargo clippy
   --all-targets -- -D warnings`, this goal's tests by name (the three checks `compares-by-class`,
   `class-tag`, `class-leaves`, and
   `tests/conformance/class/an-erased-write-to-a-class-reference-property-checks-the-class.nvst`),
   then `bun nv close --goal class-values`. Before deleting the goal file, move each standing
   decision only its prose holds into `rule:types/class-reference` or a module doc.

Tests that may go red at the gate: a Rust test that builds `Value::class_desc`, `shape_codec` or
`source_const` and reads its tag as `Tag::Null`, and a test that pins `Core\Reflect::TypeKind`'s ten
cases or its card text. Stage 3 adds: a `.out` or Rust test that pins `Core\Debug::render` or a
log record of a class value as a string, and one that pins an ordering message naming a class as
`` `class` against `class` `` (it now reads "cannot order a class"). The slot check adds: a Rust test
that matches `nvs_ir::ir::SlotCheck` or `nvs_runtime::SlotCheck` exhaustively, or pins a
`class<T>` slot's check as `Any` (`crates/nvs-ir/src/lower/tests.rs`).

### Backlog

- **The memory suites are red on Linux and macOS CI, and the cause is CPU load.** First red at
  `21e721cfdc`, green at `9967a08c26`, so the cause is in the cold-memory work between them
  (`git log 9967a08c26..21e721cfdc -- crates/nvs-cli/src crates/nvs-host/src`). `zero_growth`'s
  cases differ by ±1203 bytes between rest 2 and rest 10 (`zero_growth.rs:371`, `:504`).
  `cold_memory`'s `a_long_idle_after_many_programs_leaves_the_rest_of_a_few` keeps 312 or 336 bytes
  (`cold_memory.rs:1061`), and `the_first_connection_and_job_leave_nothing_at_the_long_idle` 64
  (`:1101`). All pass in WSL when the machine is idle, with `RUST_BACKTRACE=1` too. Under load,
  `cold_memory.rs:1061` reproduced in WSL at 336 bytes on its first run: start one `sh -c 'while :;
  do :; done'` per two-times-`nproc`, then run `cargo test --test cold_memory` in the WSL copy
  (`/var/tmp/nvs-target-wsl-src/mnt-e-mwl`, `CARGO_TARGET_DIR=/var/tmp/nvs-target-wsl`, from
  `bash -l`). The twelve spawned jobs likely spread over more threads under load, and each keeps
  per-thread state. That is a guess, not a finding. A `bun nv linux-test --load` flag would make the
  reproduction one command.
- The ASAN job's nvs-runtime lib tests all pass, then LeakSanitizer reports 56 bytes in one
  unsymbolized allocation. The nvs-runtime Miri reds in the stream tests are fixed in `192f0c62ee`
  but not checked by CI yet.
