---
looper: 1
title: "a derived codec takes nullable list elements, and a class that writes its own decoder needs no constructor parameters"
summary: "Reached when #[Core\\Json\\Derive] and #[Core\\Db\\Derive] accept array<?T> and carry null per element, E0756's help names exactly the forms that compile, a class that writes its own fromJson derives toJson with no constructor parameter per field, the union decline states its real reason, and every feature the goal moved has its feature proofs."
context: [crates/nvs-types/src/derive.rs, docs/rules/core-classes/derive-property-list.md]
stages:
  - id: 1
    title: "an array<?T> property is reachable for both derives, null travels per element, and E0756's help names exactly what compiles"
    status: open
    context: [crates/nvs-runtime/src/object.rs, crates/nvs-stdlib/src/json.rs, crates/nvs-stdlib/src/db/row.rs, crates/nvs-diagnostics/src/code/types_e07.rs]
  - id: 2
    title: "a class that writes its own fromJson needs no constructor parameters, and the union decline gives its real reason"
    status: open
    context: [docs/rules/core-classes/derive-generates-what-is-missing.md]
  - id: 3
    title: "the derive's feature proofs cover both changes, and the website says what changed"
    status: open
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: nullable-elements
    stage: 1
    name: "a derived JSON class with array<?int>, array<?string>, array<?Tag> and array<?Child> encodes and decodes null per element, and a null in an array<int> is one issue under its path"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/json-derive-a-list-of-nullable-elements-carries-null.nvst]
    timeout: 1800
  - id: e0756-help
    stage: 1
    name: "every form E0756's help names compiles under both derives, and a row list element reads null"
    run: [cargo, test, --lib]
    tests: [every_form_the_e0756_help_names_is_reachable, a_row_list_field_reads_a_null_element]
    timeout: 1800
  - id: own-decoder
    stage: 2
    name: "a derived class that writes its own fromJson needs no constructor parameter per field, and one that does not still does"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/json-derive-a-class-with-its-own-fromjson-needs-no-constructor-parameters.nvst]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, derive-gaps]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, derive-gaps]
    timeout: 900
---

# a derived codec takes nullable list elements, and a class that writes its own decoder needs no constructor parameters

## Why

`rule:core-classes/derive-property-list` decides which property types a derived codec carries. Three
places disagree with what a program needs, or with each other.

**A list of nullable elements is refused.** `array<?int>` is `E0756` under `#[Core\Json\Derive]` and
under `#[Core\Db\Derive]`. `json_reachable` (`crates/nvs-types/src/derive.rs:2732`, the array arm at
`:2768`) and `db_reachable` (`:2647`) test the element as written, and a union with `null` is not
reachable as an element. The codec's element (`CodecElement`, `crates/nvs-runtime/src/object.rs:1622`,
built by `list_erasure`, `derive.rs:1566`) has no way to say that one element may be `null`. The
help E0756 prints (`no_mapping_help`, `derive.rs:1182`, JSON text at `:1184` to `:1193`) says "An
`array<T>` or `?T` of any of these is allowed too", which reads as if `array<?T>` were allowed.

**A class with its own decoder still needs a constructor parameter per field.**
`rule:core-classes/derive-generates-what-is-missing` generates only the half a class does not write.
A class that writes its own `fromJson` gets `toJson` alone, so no generated decoder calls `new`. The
checks that every field is a constructor parameter (`E0460` at `derive.rs:2927`, the per-field error
at `:3424`) still run, so a subclass with many inherited keys must list every one of them as a
parameter even though nothing generated reads them.

**The union decline points at the wrong reason.** `derive-property-list.md:85` to `:86` says the key
naming a class "is a naming policy, declined below", and the bullet below it is the `snake_case`
policy, which is a different question. The comment at `derive.rs:2770` to `:2775` says the same.

## Standing decisions

**`array<?T>` is reachable exactly when `T` is.** `json_reachable` and `db_reachable` strip `null`
from an element before they test it. `?array<?T>` follows from the existing `?T` rule. A nullable
element is not the same as a nullable list, and both are written.

- **`CodecElement` gains `nullable: bool`.** `list_erasure` sets it from the element type.
  `CodecElement::leaf` keeps its signature and sets `false`, and a new constructor sets `true`.
- **JSON.** The encoder writes `null` for a `null` element whose element is nullable
  (`crates/nvs-stdlib/src/json.rs:3434`). The decoder (`decode_list`, `json.rs:6490`) accepts `null`
  for such an element and keeps it, and a `null` for an element that is not nullable is one issue
  under the element's path, as today.
- **Db.** A PostgreSQL array column with a `NULL` element reads as `null` in an `array<?T>` field
  (`crates/nvs-stdlib/src/db/row.rs:322`). An `array<T>` field without `?` throws for a `NULL` element,
  naming the column, as today.
- **Cost.** One flag check per element, and no allocation. The rule says so in its `**Memory:**`
  text.

**E0756's help names exactly what compiles.** The JSON help and the Db help (`derive.rs:1184` to
`:1198`) and the card (`crates/nvs-diagnostics/src/code/types_e07.rs:1052`) list the element forms as
`?T`, `array<T>` and `array<?T>`. The test `every_form_the_e0756_help_names_is_reachable` compiles a
derived class with one property per form each help names and expects no diagnostic. The help text
follows AGENTS.md § *Text an end user reads*.

**The constructor check runs only when the decoder is generated.** When the class itself declares
`fromJson`, the derive generates `toJson` alone, and neither `E0460` (`derive.rs:2927`) nor the
per-field error (`:3424`) is reported. When the derive generates `fromJson`, both checks run as
today. `#[Db\Derive]` generates only `fromRow`, so it always checks. A generated decode still always
calls `new`: the Declined bullet *Building the object without its constructor*
(`derive-property-list.md:72` to `:75`) stays. The rule's sentence at `:13` says the requirement
holds for a generated decoder.

**Unions stay declined.** Neither a union of two kinds nor a union of two classes is added. The
second bullet (`derive-property-list.md:85` to `:86`) gets its real reason: a decode needs a key in
the document naming the class, and a tagged-union feature that writes and reads that key is not
part of the language now. The comment at `derive.rs:2770` to `:2775` says the same in one sentence.

**Website.** `website/src/data/changes.json` entries: `changed`
`lang:attributes/core-json-derive-and-core-json-field-a-class-with-a-json-codec` for `array<?T>` and
for a class that writes its own `fromJson`, and `changed` `Core\Db\Connection::queryAs` for
`array<?T>` in a row field.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `derive.rs`'s reachable and erasure code, `object.rs`'s `CodecElement`,
`json.rs` and `row.rs`. Stage 2 owns `derive.rs`'s constructor checks and the rule. Both edit
`derive.rs`, so they run in order. The goal runs after `reflect-payload-values`, which edits
`object.rs`. `db-time-and-schema` edits `derive.rs` and `row.rs` and runs after this goal.

## Stages

### 1. an array<?T> property is reachable for both derives, null travels per element, and E0756's help names exactly what compiles

- [x] `tests/conformance/core/json-derive-a-list-of-nullable-elements-carries-null.nvst:1`: a derived
  class with `array<?int>`, `array<?string>`, an `array<?Tag>` of an enum and an `array<?Child>` of a
  derived class, encoded and decoded with `null` elements, and a `null` in an `array<int>` that is one
  issue under its path. Written first. `rule:core-classes/derive-property-list`.
  - [x] decode and encode of each nullable element form, and `?array<?int>` beside them
  - [x] a list built in code encodes its `null` elements
  - [x] a `null` in `array<int>` is one issue at `plain.1`
  - [x] a wrong non-`null` value in a nullable element is still an issue at its path
- [ ] `crates/nvs-types/src/derive.rs:2647` and `:2768`: strip `null` from the element before the
  test. `derive.rs:1566`: `list_erasure` sets the flag.
- [ ] `crates/nvs-runtime/src/object.rs:1622`: `CodecElement::nullable`, its doc and its cost line.
- [ ] `crates/nvs-stdlib/src/json.rs:3434` and `:6490`: encode and decode `null` per element.
- [ ] `crates/nvs-stdlib/src/db/row.rs:322`: a `NULL` element reads as `null`, with
  `a_row_list_field_reads_a_null_element` in its test block.
- [ ] `crates/nvs-types/src/derive.rs:1184` and `crates/nvs-diagnostics/src/code/types_e07.rs:1052`:
  the help and the card, with `every_form_the_e0756_help_names_is_reachable`. Run the two Rust tests
  once by name.
- [ ] `docs/rules/core-classes/derive-property-list.md:26` to `:28`: the `array<?T>` line and its
  cost.

### 2. a class that writes its own fromJson needs no constructor parameters, and the union decline gives its real reason

- [ ] `tests/conformance/core/json-derive-a-class-with-its-own-fromjson-needs-no-constructor-parameters.nvst:1`:
  a parent and a derived subclass with no constructor parameters that writes its own `fromJson`,
  encoded with the generated `toJson`, and the same subclass without `fromJson`, which is still
  `E0460`. Written first.
- [ ] `crates/nvs-types/src/derive.rs:2927` and `:3424`: both checks run only when the decoder is
  generated. `rule:core-classes/derive-generates-what-is-missing`.
- [ ] `docs/rules/core-classes/derive-property-list.md:13`: the requirement holds for a generated
  decoder, and `:85` to `:86`: the union bullet's reason. `crates/nvs-types/src/derive.rs:2770`: the
  comment. Then `bun nv rules --render`.

### 3. the derive's feature proofs cover both changes, and the website says what changed

**Split:** one writing subagent writes the two examples under the JSON derive's feature folder that
`bun nv proofs --id` prints. The session writes the rest.

- [ ] For `lang:attributes/core-json-derive-and-core-json-field-a-class-with-a-json-codec`: its
  `about.md` names `array<?T>` and a class that writes its own `fromJson`, with one example for each.
  For `Core\Db\Connection::queryAs`: its `about.md` names `array<?T>`. Each at the paths
  `bun nv proofs --id '<feature>'` prints. `rule:testing/feature-proofs`.
- [ ] Each page `bun nv site --check stale` names after the change, reread and stamped with
  `bun nv site --stamp`.
- [ ] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal derive-gaps`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1's first item is done: the conformance case
`tests/conformance/core/json-derive-a-list-of-nullable-elements-carries-null.nvst` is committed and
is **expected red** until the stage's compiler and runtime items land (today `array<?T>` is `E0756`).
Nothing in `derive.rs`, `object.rs`, `json.rs` or `row.rs` has changed yet.

This session first fixed the nightly CI sweep (run 48605834825 and push run 48703480598). Clippy,
the miri partial test, Chromium, the extension timeout and the accept-share test were already fixed
on HEAD by earlier commits. Three fixes landed here:
- `ea5665beec`: the cost guards' release build compiles again (`script.rs` read the debug-only
  `nvs_host::counts`).
- `e459bcad95`: `skip_idle` waits for each core's next wait, so an `idle 1 0` line no longer
  reports a busy core as resting (`crates/nvs-host/src/worker.rs`). The zero-growth failures on
  aarch64 and macOS came from this. The cause was shown on Windows; aarch64 itself was not run.
- `2cfdcc93bc`: `no_request_waits_for_the_whole_queue` uses a gated client. This removes a real
  race, but the macOS log showed +1 `resolved` per loaded file, which that race did not reproduce.
  If it fails again, the next suspect is the server's own FSEvents watcher: make the test client
  declare `workspace.didChangeWatchedFiles.dynamicRegistration`, so the server starts no OS watcher.

The ASAN job's log ended mid-run with no report; the next push run's ASAN was green.

### Next

Stage 1 from its second item: `crates/nvs-types/src/derive.rs` (`db_reachable` at `:2647`,
`json_reachable` at `:2732`, `list_erasure` at `:1566`), then `crates/nvs-runtime/src/object.rs:1622`,
`crates/nvs-stdlib/src/json.rs:3434` and `:6490`, `crates/nvs-stdlib/src/db/row.rs:322`, the help at
`derive.rs:1184` and the card at `crates/nvs-diagnostics/src/code/types_e07.rs:1052`. Recheck each
anchor with `bun nv peek --locate` first. Check the next nightly for the walk test and ASAN.

### Backlog
