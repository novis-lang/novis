---
looper: 1
title: "reflection reads every value an attribute payload or a class constant can hold"
summary: "Reached when Core\\Reflect\\AttributeInfo::field, AttributeInfo::fields and ClassInfo::constant return arrays, anonymous objects, class references and enum cases, each the value Core\\Attributes::get gives, folded by the one scoped folder, and every feature the goal moved has its feature proofs."
context: [crates/nvs-types/src/defaults.rs, crates/nvs-runtime/src/object.rs, docs/rules/core-classes/reflect.md, docs/rules/attributes/payload-is-a-compile-time-constant.md]
stages:
  - id: 1
    title: "attribute rows and class constants fold with the scoped folder, and ConstantValue carries every value it folds to"
    status: done
    context: [crates/nvs-types/src/retrieval.rs, crates/nvs-types/src/layout.rs, crates/nvs-types/src/consts.rs, crates/nvs-ir/src/lower/mod.rs, crates/nvs-codegen/src/lib.rs]
  - id: 2
    title: "AttributeInfo::field, AttributeInfo::fields and ClassInfo::constant return those values, and the rules say so"
    status: open
    context: [crates/nvs-stdlib/src/reflect.rs, docs/rules/attributes/a-declaration-names-its-class-with-static.md, docs/rules/attributes/a-retrieval-matches-the-declaration-it-names.md]
  - id: 3
    title: "every changed member has its feature proofs, and the website says what reflection now returns"
    status: open
    context: [docs/examples/core/Reflect-AttributeInfo/field/about.md]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: one-folder
    stage: 1
    name: "an attribute row and a class constant fold through fold_constant_value, and every value it folds a payload or a constant to has a ConstantValue"
    run: [cargo, test, --lib]
    tests: [a_payload_row_folds_with_the_retrievals_folder, a_class_constant_folds_with_its_classs_scope, every_folded_constant_has_a_constant_value]
    timeout: 1800
  - id: reflect-values
    stage: 2
    name: "AttributeInfo::field and ::fields return arrays, anonymous objects, class references, enum cases and property names, each equal to what Core\\Attributes::get gives"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/reflect-a-payload-field-reads-what-core-attributes-get-gives.nvst]
    timeout: 1800
  - id: reflect-constants
    stage: 2
    name: "ClassInfo::constant returns a class reference, an array, an enum case and another class's constant, and a constant with no compile-time value still throws"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/reflect-a-class-constant-reads-a-class-reference-an-array-and-an-enum-case.nvst]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, reflect-payload-values]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, reflect-payload-values]
    timeout: 900
---

# reflection reads every value an attribute payload or a class constant can hold

## Why

`rule:attributes/payload-is-a-compile-time-constant` lets a payload field hold an array, a class
reference (`Foo::class`), a class constant and an enum case. `Core\Attributes::get` returns each of
them, because its call site folds the payload with the scoped folder
`defaults::fold_constant_value` (`crates/nvs-types/src/retrieval.rs:780` to `:798`, the array half
`fold_const_array` at `crates/nvs-types/src/defaults.rs:1086`).

`Core\Reflect` reads the same payloads through a second folder with no scope,
`consts::fold_expr` (`crates/nvs-types/src/layout.rs:923`, `crates/nvs-types/src/consts.rs:383`).
It folds a literal string, integer, boolean or float and nothing else. Every other value becomes
`ConstantValue::Opaque` (`crates/nvs-runtime/src/object.rs:1569`), and a read of it throws
`LogicError`: `AttributeInfo::field` at `crates/nvs-stdlib/src/reflect.rs:3329` and
`ClassInfo::constant` at `reflect.rs:3150` (the throw at `:3198`). A class constant takes the same
scope-less fold (`consts.rs:331`, converted at `crates/nvs-codegen/src/lib.rs:2891`).

So `#[Index(columns: ["email", "name"])]` reads back through `Core\Attributes::get` and throws
through `AttributeInfo::field`. A base class that walks its subclasses' attributes with
`Core\Reflect` cannot read a list, a class reference or an enum case at all. `Core\Attributes::get`
does not help there, because it names the class in source and the base class does not know its
subclasses.

## Standing decisions

**One folder.** The attribute rows of a class descriptor and the value of a class constant fold with
`defaults::fold_constant_value`, the folder `Core\Attributes::get` uses. The fold runs where the checker
already holds `Env` and the declaring class's scope: for a payload, beside `retrieval::fold_payload`
with the attach site's `site_ctx`; for a class constant, where the checker checks the constant's value,
in the declaring class's scope. Its `ConstArg` (`crates/nvs-types/src/defaults.rs:124`) is what the
IR's class descriptor carries for both. `consts::fold_expr` stays only for
`rule:types/constant-in-type-position`, whose literal-only fold is unchanged. A value the scoped
folder does not fold stays `Opaque`, and a read of it throws the `LogicError` it throws today.

**`ConstantValue` gains the values the folder produces, one for one.** Beside the four it has:

- an array: keys and values in written order, each value a `ConstantValue` again, so a list of lists
  and a map of arrays nest;
- an anonymous object: field names and values in written order;
- a class reference, which `nvs-codegen` links to the class's descriptor once per unit, as it links
  a `PropertyDefault::Class` (`crates/nvs-ir/src/lower/mod.rs:412`);
- an enum case of an `int`-backed and of a `uint`-backed enum, as `ConstArg::EnumInt` and
  `ConstArg::EnumUint` carry them, and every other enum case the folder produces in the form it
  produces it;
- `null`, `uint` and `decimal`, which `ConstArg` has and `ConstantValue` lacks.

`constant_value` (`lib.rs:2891`) converts every `ConstArg` variant with no wildcard arm, so a new
variant is a compile error there. `ConstArg::NeverWritten` and `ConstArg::Bytes` cannot appear in a
payload or a constant. They convert to `Opaque`, and the arm says why.

**Each value is the value `Core\Attributes::get` gives.** A class reference is a class value, so
`$info->field("target") === Foo::class` is `true` and a rename moves it. An enum case is the case,
so `===` against the written case is `true`. A class constant reads as its folded value. Reflection
materializes each one with the same tags the call site of `Core\Attributes::get` lowers to, and the
conformance cases compare the two readers field by field.

**A `property<static>` element reads as a string**, the name as written. That is the representation
`rule:attributes/a-declaration-names-its-class-with-static` gives a payload
(`docs/rules/attributes/a-declaration-names-its-class-with-static.md:42` to `:46`), so
`columns: [property<static>]` reads as `array<string>`.

**What it spends.** The fold is compile time only. Per unit, each folded payload and constant is held
once in the descriptor, O(declarations). Per request, `AttributeInfo::field` returns the element of
the `fields` array the request already keeps for that `AttributeInfo` (`memoized`, `reflect.rs:2495`),
so repeated reads share one array and no read copies one. `ClassInfo::constant` keeps a built array
or object in the same memo under the constant's key. A program that reads no payload pays nothing.
`rule:core-classes/reflect`'s `**Memory:**` text says this.

**The exact-declaration rule stays.** `Core\Attributes::get` reads the one declaration it names
(`docs/rules/attributes/a-retrieval-matches-the-declaration-it-names.md:22` to `:24`). A
`Core\Attributes::getInherited`, or a read of a parent's attribute through a subclass, is not added.
Its Declined list gains it with the reason: reflection reads the base class's values, and a walk over
`ClassInfo::parent()` (`rule:core-classes/reflect`) lets the program choose the order.

**Website.** `website/src/data/changes.json` entries: `changed` `Core\Reflect\AttributeInfo::field`,
`changed` `Core\Reflect\AttributeInfo::fields` and `changed` `Core\Reflect\ClassInfo::constant`, each
saying which values it now returns.

**Where each fold runs, as built.** A payload folds in `attributes::record_reflected_payload`
(`crates/nvs-types/src/attributes.rs:937`), with the checker's own `ctx` at the attach site, which is
the scope `site_ctx` gives `fold_payload`. A class constant folds in `consts::record_reflected_value`
(`consts.rs:430`): the signature's type-directed value first (`ConstSig::value`, so `uint`, `decimal`
and a `class<T>` reference keep their form), and `fold_constant_value` in the declaring class's scope
where that is `None`. Both record into `ExprTypeTable::reflected_values`, keyed on the attribute's
span and the constant's name span. The layout rows carry `Option<ConstArg>`, `None` from the layout
pass, and `nvs-ir` fills them (`lower/mod.rs`, the `constants:` and `attributes:` rows). `Foo::class`
in a payload folds to a string, because that is what `Core\Attributes::get` gives; only a
`class<T>`-typed class constant folds to a class reference.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `crates/nvs-types/src/defaults.rs`, `retrieval.rs`, `layout.rs` and
`consts.rs`, `crates/nvs-runtime/src/object.rs` and `crates/nvs-codegen/src/lib.rs`. Stage 2 owns `reflect.rs` and
needs stage 1. `derive-gaps` edits `object.rs` too (`CodecElement`, `:1622`), so the two goals run in
chain order and neither runs as a side goal beside the other.

## Stages

### 1. attribute rows and class constants fold with the scoped folder, and ConstantValue carries every value it folds to

- [x] `crates/nvs-types/src/layout.rs:923` and `crates/nvs-types/src/retrieval.rs:780`: the attribute
  row's field values come from `fold_constant_value` with the attach site's scope, and the descriptor
  carries the `ConstArg`. `rule:attributes/retrieval-folds-while-checking`. Test
  `a_payload_row_folds_with_the_retrievals_folder` in `retrieval.rs`'s test block.
- [x] `crates/nvs-types/src/consts.rs:331`: the reflective value of a class constant comes from the
  scoped fold in the declaring class's scope, and `fold_const` keeps serving type position alone.
  The module doc at `consts.rs:375` to `:382` says which folder serves which reader. Test
  `a_class_constant_folds_with_its_classs_scope`.
- [x] `crates/nvs-runtime/src/object.rs:1552`: the new `ConstantValue` variants, and the doc of
  `Opaque` (`:1561` to `:1569`) rewritten for what is still opaque.
- [x] `crates/nvs-codegen/src/lib.rs:2891` and `:2912`: `constant_value` and `attribute_desc` convert
  every variant and link a class reference to its descriptor. Test
  `every_folded_constant_has_a_constant_value`. Run the three tests once by name.

### 2. AttributeInfo::field, AttributeInfo::fields and ClassInfo::constant return those values, and the rules say so

- [ ] `tests/conformance/core/reflect-a-payload-field-reads-what-core-attributes-get-gives.nvst:1`: a
  payload with a list of strings, a list of `property<static>`, a nested list, an anonymous object,
  `Foo::class`, an enum case and a class constant, read by `field`, by `fields` and by
  `Core\Attributes::get`, compared with `===`. Written first.
- [ ] `tests/conformance/core/reflect-a-class-constant-reads-a-class-reference-an-array-and-an-enum-case.nvst:1`:
  constants holding `Foo::class`, an array, an enum case and `self::OTHER`, and one with no
  compile-time value that still throws `LogicError`.
- [ ] `crates/nvs-stdlib/src/reflect.rs:3150` to `:3223` and `:3291` to `:3471`: materialize each
  variant, `field` reads the memoized `fields` array, and the reference cards of the three members
  (rows at `reflect.rs:664`, `:1818`, `:1828`) say what they return and drop the throw for these
  values. `rule:core-classes/reflect`.
- [ ] `docs/rules/core-classes/reflect.md:45`: a paragraph on the values the three members return, and
  the `**Memory:**` text of § *What it spends*.
- [ ] `docs/rules/attributes/a-declaration-names-its-class-with-static.md:46`: reflection reads a
  `property<static>` element as the string written.
- [ ] `docs/rules/attributes/a-retrieval-matches-the-declaration-it-names.md:45`: the Declined bullet
  for `Core\Attributes::getInherited`. Then `bun nv rules --render`.

### 3. every changed member has its feature proofs, and the website says what reflection now returns

**Split:** three writing subagents, one per member, each in its own folder under
`docs/examples/core/Reflect-AttributeInfo/` or `docs/examples/core/Reflect-ClassInfo/`. None of them
builds, and the session builds once they all end.

- [ ] For `Core\Reflect\AttributeInfo::field`, `Core\Reflect\AttributeInfo::fields` and
  `Core\Reflect\ClassInfo::constant`: `about.md` rewritten for the new values, an example that reads a
  list and a class reference, and whatever else `bun nv proofs --id '<feature>'` names as owed.
  `rule:testing/feature-proofs`.
- [ ] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal reflect-payload-values`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done: every item is ticked, `clippy --all-targets -D warnings` is green, and
`looper check --name one-folder` passed. The nightly CI failures of run 48605834825 (sha 4232997)
were all fixed by commits already on `main`; the push run on `e3a5a4e8ea` has `asan` and `lint`
green.

- Every payload and class constant reaches the descriptor as an `nvs_runtime::ConstantValue`
  (`object.rs:1552`, with `scalar()`), linked by `Classes::link_reflected` (`lib.rs:2455`).
- `reflect.rs` takes an interim change only: scalars read through `scalar()`, and an array, an
  object, a class reference and `null` still give the old throw (`reflect.rs:3203`, the
  `ClassInfo::constant` read; `:2195` to `:2210`, the payload field rows read `null` for them).
  `hasValue` is `scalar().is_some()` (`:2154`). Stage 2 replaces all three.
- The three stage 1 tests passed, run once by name: `a_payload_row_folds_with_the_retrievals_folder`
  (`retrieval.rs:890`, whose test block holds the shared `FIXTURE` and `checked`),
  `a_class_constant_folds_with_its_classs_scope` (`consts.rs`, its `tests` block at the end) and
  `every_folded_constant_has_a_constant_value` (`crates/nvs-codegen/src/lib.rs`'s `tests`).

Expected red until stage 2: none known. A test that asserted a `uint`, `decimal` or enum constant
reads as opaque through `ClassInfo::constant` or `static::NAME` would now see the value.
`reflect.rs:6275`'s `hasValue` agreement test may move once stage 2 lets arrays and class
references read.

### Next

1. Stage 2, item 1: the conformance case
   `tests/conformance/core/reflect-a-payload-field-reads-what-core-attributes-get-gives.nvst`, written
   first, then item 2's constant case. Run each once by name with `bun nv suite tests/conformance/
   --case <path>`; both are red until item 3 lands.
2. Item 3 in `crates/nvs-stdlib/src/reflect.rs`: materialize `Array`, `Object`, `Class` and `Null`
   at `:3203` and in the payload rows at `:2195`, through the `memoized` cache (`:2505`) for a built
   array or object, and `attribute_fields` (`:2780`) for `field`. `hasValue` becomes
   `!matches!(value, Opaque)`. Rewrite the three reference cards (rows near `:664`, `:1818`, `:1828`).
3. Items 4 to 6, the three rule fragments, then `bun nv rules --render`.

### Backlog
