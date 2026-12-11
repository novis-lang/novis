---
looper: 1
title: "a derived codec takes nullable list elements, and a class that writes its own decoder needs no constructor parameters"
summary: "Reached when #[Core\\Json\\Derive] and #[Core\\Db\\Derive] accept array<?T> and carry null per element, E0756's help names exactly the forms that compile, a class that writes its own fromJson derives toJson with no constructor parameter per field, the union decline states its real reason, and every feature the goal moved has its feature proofs."
context: [crates/nvs-types/src/derive.rs, docs/rules/core-classes/derive-property-list.md]
stages:
  - id: 1
    title: "an array<?T> property is reachable for both derives, null travels per element, and E0756's help names exactly what compiles"
    status: done
    context: [crates/nvs-runtime/src/object.rs, crates/nvs-stdlib/src/json.rs, crates/nvs-stdlib/src/db/row.rs, crates/nvs-diagnostics/src/code/types_e07.rs]
  - id: 2
    title: "a class that writes its own fromJson needs no constructor parameters, and the union decline gives its real reason"
    status: done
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
  naming the column and the element's position. Before this goal such an element was admitted
  against the declared type; the throw closes that hole, which security outranks the callers it
  breaks, and `array<?T>` is their fix.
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

**A field with no constructor position carries `None`.** `nvs_runtime::CodecField::param` is
`Option<usize>`. It is `None` only for a field of a class that writes its own `fromJson`, so the
field still reaches the generated `toJson`; `nvs_ir::lower::codec_fields` used to drop such a field.
A sentinel index was declined: it is an invariant every reader would have to remember. Every
generated decoder reads the position through a bounds check that already ends in an internal error.
`DerivedCodec::own_decoder` tells `check_json_sites` to ask nothing about such a class's
constructor, and `ctor_arity` stays the constructor's real count, because a class that also carries
`#[Db\Derive]` reads it for `fromRow`. Cost: eight bytes per codec field per derived class, nothing
per object. The record `FORMAT` moved to 9.

**The "still `E0460`" half of stage 2's case is a reject case already.** A conformance case either
runs or fails to compile, so the case runs the class with `fromJson`, and
`tests/conformance/reject/a-json-derive-subclass-needs-a-parameter-for-each-inherited-field.nvst`
pins the same subclass shape without it.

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
- [x] `crates/nvs-types/src/derive.rs:2647` and `:2768`: strip `null` from the element before the
  test. `derive.rs:1566`: `list_erasure` sets the flag.
- [x] `crates/nvs-runtime/src/object.rs:1622`: `CodecElement::nullable`, its doc and its cost line.
- [x] `crates/nvs-stdlib/src/json.rs:3434` and `:6490`: encode and decode `null` per element.
- [x] `crates/nvs-stdlib/src/db/row.rs:322`: a `NULL` element reads as `null`, with
  `a_row_list_field_reads_a_null_element` in its test block.
- [x] `crates/nvs-types/src/derive.rs:1184` and `crates/nvs-diagnostics/src/code/types_e07.rs:1052`:
  the help and the card, with `every_form_the_e0756_help_names_is_reachable`. Run the two Rust tests
  once by name.
- [x] `docs/rules/core-classes/derive-property-list.md:26` to `:28`: the `array<?T>` line and its
  cost.

### 2. a class that writes its own fromJson needs no constructor parameters, and the union decline gives its real reason

- [x] `tests/conformance/core/json-derive-a-class-with-its-own-fromjson-needs-no-constructor-parameters.nvst:1`:
  a parent and a derived subclass with no constructor parameters that writes its own `fromJson`,
  encoded with the generated `toJson`, and the same subclass without `fromJson`, which is still
  `E0460`. Written first.
  - [x] the case is written and runs green
  - [x] the `E0460` half is pinned by the existing reject case (see the decision)
- [x] `crates/nvs-types/src/derive.rs:2927` and `:3424`: both checks run only when the decoder is
  generated. `rule:core-classes/derive-generates-what-is-missing`.
  - [x] `check_class_format` and `check_constructor_parameter` skip both checks for an own decoder
  - [x] `CodecField::param` is `Option<usize>`, so the field reaches the generated encoder
  - [x] `check_json_sites` asks nothing about an own-decoder class's constructor
- [x] `docs/rules/core-classes/derive-property-list.md:13`: the requirement holds for a generated
  decoder, and `:85` to `:86`: the union bullet's reason. `crates/nvs-types/src/derive.rs:2770`: the
  comment. Then `bun nv rules --render`.
  - [x] the requirement, its cost and the union bullet in the rule
  - [x] `derive-generates-what-is-missing.md` names the own-decoder case
  - [x] the comment and `bun nv rules --render`

### 3. the derive's feature proofs cover both changes, and the website says what changed

**Split:** one writing subagent writes the two examples under the JSON derive's feature folder that
`bun nv proofs --id` prints. The session writes the rest.

- [x] For `lang:attributes/core-json-derive-and-core-json-field-a-class-with-a-json-codec`: its
  `about.md` names `array<?T>` and a class that writes its own `fromJson`, with one example for each.
  For `Core\Db\Connection::queryAs`: its `about.md` names `array<?T>`. Each at the paths
  `bun nv proofs --id '<feature>'` prints. `rule:testing/feature-proofs`.
  - [x] examples 12 and 13, blessed and inside the comment bounds
  - [x] both `about.md` files under 200 words, and `details.md` names both changes
  - [x] the newcomer review of every changed text, findings fixed, stamped
- [x] Each page `bun nv site --check stale` names after the change, reread and stamped with
  `bun nv site --stamp`.
  - [x] `syntax/attributes/json.mdx` and `decodeAs`'s `about.md` name both changes, reviewed
  - [x] the 14 stale keys reread and stamped; `site --check stale review changes` green
- [x] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal derive-gaps`, and every proof it names is written.
  - [x] `reviewed` paid for both features
  - [ ] perf for the six `Core\Json` members, recorded on an idle CPU

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 3 is all but its perf (`d78f148bbc`). Examples 12 and 13 show `array<?int>` and a class with
its own `fromJson`. Both `about.md` files, `details.md`, `decodeAs`'s `about.md` and
`syntax/attributes/json.mdx` name the changes, each reviewed by a newcomer reader and stamped.
`changes.json` has the three entries; the Db one is `breaking` and `security`, because the
feature's behaviour hash did not move and the throw closes a type hole. `site --check stale review
changes` is green. `proofs --owed --goal derive-gaps` names only perf for six `Core\Json` members
(`json.rs` moved). The one `--record-perf` run failed its calibration while another session's
`cargo` was building.

Stages 1 (`2bb559a4cd`) and 2 (`cab231378a`) are done, with the record `FORMAT` at 9.

Nightly run 48605834825 is still the newest scheduled run, and its failures were fixed after it
(`ea5665beec`, `e459bcad95`, `2cfdcc93bc`). Check the next nightly for
`no_request_waits_for_the_whole_queue` on macOS and for ASAN.

Tests that may go red at the gate: a test or `.out` that pins E0756's old help or card text; any row
test that read a `NULL` element into an `array<T>` field and expected it to pass; a stdlib or
runtime test that formats an internal-error message with a bare constructor position (it now prints
`Some(n)`); and a record or view snapshot that pins `FORMAT` 8.

### Next

Finish stage 3: once `tasklist | grep rustc` is empty, run `bun nv proofs --record-perf --group
'Core\Json'` with nothing else running, read its `unit =` line, and commit the ledger. Then `bun nv
proofs --gate --goal derive-gaps` (the `proofs` acceptance check) and set stage 3 done. Then stage
4: build, clippy, the three acceptance checks of stages 1 and 2 by name, and `bun nv close --goal
derive-gaps`.

### Backlog
