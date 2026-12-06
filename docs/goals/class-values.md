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
    status: open
    context: [crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/helpers.rs, crates/nvs-ir/src/lower/convert.rs, crates/nvs-ir/src/lower/expr.rs, crates/nvs-ir/src/lower/mod.rs, tests/conformance/class/]
  - id: 3
    title: every reader of a tag has a class row
    status: open
    context: [crates/nvs-stdlib/src/json.rs, crates/nvs-stdlib/src/test.rs, crates/nvs-stdlib/src/cache.rs, crates/nvs-stdlib/src/session.rs, crates/nvs-stdlib/src/queue.rs, crates/nvs-runtime/src/descriptions.rs]
  - id: 4
    title: the feature proofs, the help and the website
    status: open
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
  payload `0`. A non-nullable store changes only the tag constant. A nullable one costs one `select` on
  the tag byte. Fallback if slot 0 cannot change in one slice: it keeps `Tag::Null` and the handoff names
  the sites, but `as_class_desc` still reads `Tag::Class` only.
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

- [ ] `Tag::Class` in `crates/nvs-runtime/src/value.rs:51`; `Value::class_desc` writes it and
  `as_class_desc` reads it alone (`value.rs:848`, `value.rs:870`).
- [ ] `tag_of` at `crates/nvs-codegen/src/ty.rs:107` and `store_value` at
  `crates/nvs-codegen/src/emit.rs:5687`: a descriptor stores `Tag::Class`, and a nullable one selects
  `Tag::Null` for the zero word. `nvs_class_desc_name` at `crates/nvs-runtime/src/helpers.rs:145`
  expects `Tag::Class`.
- [ ] `value_identical` and `value_hash` at `crates/nvs-runtime/src/identity.rs:225` and
  `identity.rs:367` get the class row, with the four unit tests the check `class-tag` names.
- [ ] `as class<T>` from a `mixed` reads a `Tag::Class` subject (`emit_class_desc_in`,
  `crates/nvs-codegen/src/emit.rs:4112`), and `?class<T>` `as ?string` gives `null` for the zero word
  (`crates/nvs-ir/src/lower/convert.rs:186`).
- [ ] The conformance case the check `compares-by-class` names, with classes `Shape`, `Circle`,
  `Square`: `contains`, `keyOf`, `unique`, `??`, `isset`, `is null` on a `mixed`, `assertSame` and
  `as ?string`.

### 3. every reader of a tag has a class row

**Split:** the list from stage 2 is cut by file into disjoint batches for writing subagents on the
session's model. None of them builds; the session builds once they all end.

- [ ] `Core\Json::encode` writes the name (`crates/nvs-stdlib/src/json.rs:1837`, and the type name at
  `json.rs:6760`).
- [ ] `Core\Test`'s value printing writes the name (`crates/nvs-stdlib/src/test.rs:4835`), and
  `assertSame` reaches identity (`test.rs:4008`).
- [ ] The debug viewer and `crates/nvs-runtime/src/descriptions.rs:158` show the name.
- [ ] `Core\Cache`, the session (`crates/nvs-stdlib/src/session.rs:2020`), `Core\Queue` and every database
  driver's parameter binding throw a `LogicError` that says to convert with `as string`.
- [ ] Every other site on the list has its row, or a one-line reason in the commit body why `Tag::Null`'s
  arm is right for it.
- [ ] The conformance case the check `class-leaves` names.

### 4. the feature proofs, the help and the website

- [ ] `bun nv proofs --owed --goal class-values`, and every proof it names, held to AGENTS.md § *Text an
  end user reads*.
- [ ] A `website/src/data/changes.json` entry for `class<T>`, and `bun nv site --check stale changes
  review` green.

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stage 1 is done (`335a0e3867`). The rule's *At run time* paragraph and the docs of `object.rs`,
`Ty::ClassDesc` and `Value::class_desc` / `as_class_desc` describe the `Tag::Class` encoding. The code
still writes `Tag::Null`, and stage 2 makes it match. The docs name `Tag::Class` in plain backticks,
not as intra-doc links, until the variant exists. Turn them into links when it lands.

The session also fixed the push run's Miri reds on d5a5f4ef98 (`192f0c62ee`): two test helpers took a
pointer into a box before they moved it, and `malloc_trim` ran under Miri. The nightly sweep's six reds
were on 9967a08c26, 339 commits back. Its `supply chain` red is fixed on main (`cargo deny check
advisories` is ok, wasmtime 50.0.4), and its three nvs-lsp tests pass on main.

### Next

Stage 2, from `crates/nvs-runtime/src/value.rs:51` (`Tag`). The survey of tag readers is done (142
sites with a `Tag::Null` arm). Most are option parsers, where a class value falls into the arm for a
wrong type, as any other non-null value does. These need a class row, and they are stage 3's batches:

- **identity and order:** `nvs-runtime/src/identity.rs:225`, `:367` (stage 2); `nvs-stdlib/src/ordering.rs:67`,
  `sort.rs:218` (refuse, as other unordered values are).
- **copy and record:** `nvs-runtime/src/graph.rs:339` (copy as a scalar), `record.rs:192`,
  `array.rs:2341`, `nvs-stdlib/src/signature.rs:945`, `reflect.rs:2535`.
- **text writes the name:** `nvs-runtime/src/helpers.rs:979`, `:2174`, `:3449`, `callable.rs:672`,
  `:774`, `object.rs:8010`, `:8086`, `value.rs:1129`, `descriptions.rs:158`;
  `nvs-stdlib/src/json.rs:1837`, `:6760`, `test.rs:4835`, `ldap/write.rs:557`;
  `nvs-cli/src/dap/condition.rs:246`.
- **a store throws naming `as string`:** `nvs-stdlib/src/cache.rs` (writes), `session.rs:2020`,
  `queue.rs:3580` (args), `nvs-db/src/mysql.rs:3970`, `pg.rs:2085`, `sqlite.rs:387`,
  `tds/rpc.rs:596`, `nvs-cli/src/extensions.rs:1158`, `:1250`.
- **assert and helpers:** `nvs-stdlib/src/test.rs:4117`, `nvs-runtime/src/helpers.rs:145` (expects
  `Tag::Class`), `helpers.rs:3898`, `object.rs:7696`, `nvs-stdlib/src/instance.rs:818`, `:843`.

The survey did not cover tag matches with no `Tag::Null` arm, such as the release sweep and the
retain and release paths. Stage 2 checks that each treats `Tag::Class` as `Tag::Int`.

Tests expected to go red in stage 2: any test that builds `Value::class_desc` and reads its tag as
`Tag::Null`, and the fixture runner's slot 0.

### Backlog

- The push run on d5a5f4ef98 had reds the session did not fix. The ASAN job's nvs-runtime lib tests
  all pass, then LeakSanitizer reports 56 bytes in one unsymbolized allocation. On Linux,
  `zero_growth.rs:371` and `:504` and `cold_memory.rs:1061` read the live heap a few bytes to 1.2 KB
  apart. The nvs-runtime Miri reds in the stream tests are fixed in `192f0c62ee` but not checked
  locally, so the next CI run judges them.
