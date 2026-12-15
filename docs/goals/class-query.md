---
looper: 1
title: "one compile-time class query replaces the three Core\\Program enumeration members"
summary: "Reached when Core\\Program::classes<T, C>() with its five literal filters lists every matching discoverable class by full name as a constant array built once per worker, create() and matches are checked at compile time, PropertyInfo::hasGetHook, hasSetHook and MethodInfo::declaringClass exist, implementing, implementingWith and constructors are gone with every caller moved, and one rule fragment says so."
context: [crates/nvs-stdlib/src/program.rs]
stages:
  - id: 1
    title: "PropertyInfo says which hooks a property has, and MethodInfo names the class that declares a method"
    status: done
    context: [crates/nvs-stdlib/src/reflect.rs, crates/nvs-runtime/src/object.rs, crates/nvs-codegen/src/lib.rs, docs/rules/core-classes/reflect.md]
  - id: 2
    title: "Core\\Program::classes is checked: its row class, membership, the five filters and the literal error"
    status: done
    context: [docs/rules/programs/implementing.md, docs/rules/programs/implementing-with.md, docs/rules/programs/constructors.md, crates/nvs-types/src/program.rs, crates/nvs-types/src/expr/calls.rs, crates/nvs-stdlib/src/registry.rs, crates/nvs-hir/src/requires.rs, crates/nvs-types/src/test_code.rs, crates/nvs-diagnostics/src/code/types_e10.rs]
  - id: 3
    title: "create() and matches are typed and checked against every listed class"
    status: done
    context: [crates/nvs-types/src/program.rs, crates/nvs-types/src/retrieval.rs, crates/nvs-types/src/expr_table.rs, docs/rules/programs/classes.md, docs/rules/attributes/a-retrieval-matches-the-declaration-it-names.md, crates/nvs-diagnostics/src/code/types_e10.rs]
  - id: 4
    title: "a query is one constant array built once per worker, and create() is an ordinary new"
    status: done
    context: [docs/rules/programs/classes.md, crates/nvs-ir/src/lower/expr.rs, crates/nvs-ir/src/ir.rs, crates/nvs-codegen/src/constants.rs, crates/nvs-codegen/src/emit.rs, crates/nvs-runtime/src/array/constants.rs, docs/rules/attributes/payload-is-a-compile-time-constant.md, docs/rules/programs/less-work-is-taken.md]
  - id: 5
    title: "the editor and incremental reload know the query"
    status: done
    context: [docs/rules/programs/classes.md, crates/nvs-lsp/src/index.rs, crates/nvs-cli/tests/live_edit.rs, crates/nvs-hir/src/autoload.rs, crates/nvs-cli/src/script.rs, crates/nvs-cli/src/cache/per_file/manifest.rs]
  - id: 6
    title: "every caller in the tree moves to Core\\Program::classes"
    status: done
    context: [docs/rules/programs/classes.md, crates/nvs-cli/tests/test_only_run.rs, crates/nvs-cli/tests/restrict_use_forms.rs, docs/rules/packaging/a-restriction-limits-where-a-declaration-is-used.md]
  - id: 7
    title: "the three old members are gone, and one rule fragment replaces their three"
    status: done
    context: [docs/rules/programs/classes.md, docs/reference/lang/90-attributes.md, website/src/data/changes.json]
  - id: 8
    title: "the new features have their feature proofs, and the website says so"
    status: open
    context: [docs/rules/programs/classes.md, docs/agent/prose.md, website/src/data/changes.json]
  - id: 9
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: hooks
    stage: 1
    name: "PropertyInfo::hasGetHook and hasSetHook give each property's own and inherited hooks, and MethodInfo::declaringClass names the class that declares an inherited method"
    run: [cargo, test, --lib]
    tests: [property_info_says_whether_a_property_has_a_get_or_a_set_hook, property_info_counts_an_inherited_hook, method_info_names_the_class_that_declares_each_method]
    timeout: 1800
  - id: filters
    stage: 2
    name: "a class query lists every non-abstract discoverable class that matches all its filters, by full class name, and a filter value that is not a non-empty literal does not compile"
    run: [cargo, test, --lib]
    tests: [program_classes_without_a_type_lists_every_discoverable_class, program_classes_lists_by_full_class_name_and_never_an_abstract_class, program_classes_ands_every_filter, program_classes_has_method_counts_an_inherited_method_and_declares_does_not, program_classes_in_namespace_matches_whole_namespace_segments, program_classes_also_is_keeps_the_row_type, program_classes_needs_a_non_empty_literal_for_every_filter, a_program_that_queries_classes_alone_opts_into_the_scan]
    timeout: 1800
  - id: created
    stage: 3
    name: "create() is checked against every listed constructor, and matches is typed by the attribute and exists only with withAttribute"
    run: [cargo, test, --lib]
    tests: [program_classes_create_needs_a_no_argument_constructor_only_where_it_is_called, program_classes_create_takes_the_arguments_c_names, program_classes_create_names_the_class_whose_constructor_does_not_fit, program_classes_create_faces_constructor_visibility, program_classes_matches_lists_every_place_the_attribute_is_written, program_classes_matches_without_with_attribute_does_not_compile, program_classes_with_attribute_needs_a_site_the_query_reads]
    timeout: 1800
  - id: lowered
    stage: 4
    name: "a class query lowers to one constant-array read and no new"
    run: [cargo, test, --lib]
    tests: [a_class_query_lowers_to_one_constant_array_read_and_no_new]
    timeout: 1800
  - id: once
    stage: 4
    name: "reading a class query allocates nothing, its list is built once per worker, and create() builds each listed class with C's arguments, a row passed to a function included"
    run: [cargo, test, --test, program_classes]
    tests: [a_class_query_allocates_nothing_when_the_program_reads_it, a_class_query_is_built_once_per_worker, create_builds_each_listed_class_with_the_arguments_of_c, a_row_passed_to_a_function_still_creates_its_class, matches_gives_each_payload_with_its_member_and_target]
    timeout: 1800
  - id: editor
    stage: 5
    name: "the editor's unused check counts every class a class query can list as used"
    run: [cargo, test, --test, index]
    tests: [a_class_query_keeps_every_class_it_can_list_in_use]
    timeout: 1800
  - id: reload
    stage: 5
    name: "a new class, an added method and a removed attribute under a discoverable folder each change a class query's result on reload, with no restart"
    run: [cargo, test, --test, live_edit]
    tests: [a_new_module_under_a_discovery_directory_joins_classes_without_a_restart, a_method_added_under_a_discovery_directory_changes_classes_without_a_restart, an_attribute_removed_under_a_discovery_directory_changes_classes_without_a_restart]
    timeout: 1800
  - id: test-only
    stage: 6
    name: "a class query never lists a #[TestOnly] class, under nvs test included"
    run: [cargo, test, --test, test_only_run]
    tests: [classes_never_lists_a_test_only_class]
    timeout: 1800
  - id: restrict
    stage: 6
    name: "a class query is a use of every class it lists, so a [[restrict]] row applies to it"
    run: [cargo, test, --test, restrict_use_forms]
    tests: [a_class_query_uses_every_class_it_lists]
    timeout: 1800
  - id: gone
    stage: 7
    name: "Core\\Program has the class query and no other enumeration member"
    run: [cargo, test, --lib]
    tests: [core_program_has_one_class_query_and_no_other_enumeration_member]
    timeout: 1800
  - id: rules
    stage: 7
    name: "every rule citation resolves, and no citation names the three removed rules"
    run: [bun, nv, rules, --check]
    timeout: 600
  - id: proofs
    stage: 8
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, class-query]
    timeout: 1800
  - id: close
    stage: 9
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, class-query]
    timeout: 900
---

# one compile-time class query replaces the three Core\Program enumeration members

## Why

`Core\Program` has three members that list a program's classes: `implementing<T>()`,
`implementingWith<I, A>($member)` and `constructors<T, C>()` (`crates/nvs-stdlib/src/program.rs:126`,
`:136`, `:146`). Each answers one fixed question. A program that needs a class list by another fact
(a method it has, an attribute on any of its methods, a namespace) cannot get one, because nothing
else lists classes, and `implementingWith` reads one attribute on one named member only.

The user decided on 2026-12-15 to replace all three with one general query,
`Core\Program::classes<T, C>(...)`, whose filters are optional and combine, and whose rows stay small.
In the same goal, `Core\Reflect\PropertyInfo` learns whether a property has a `get` or `set` hook,
and `Core\Reflect\MethodInfo` names the class that declares a method, so a program can read the rest
of a listed class through `Core\Reflect\ClassInfo::forClass($class->name)`.

Novis is pre-alpha: the three old members go with no old names and no rename help, and
`website/src/data/changes.json` is the record.

## Standing decisions

Every decision below is the user's or follows from one of theirs. None is reopened.

**The shape.**

```nvs
$found = Core\Program::classes<Plugin>(
    hasMethod: 'render',
    declares: 'writableRows',
    withAttribute: Core\Route::class,
    inNamespace: 'App\Admin',
    alsoIs: [Auditable::class],
);
foreach ($found as $class) {
    $class->name;      // string: the full class name
    $class->matches;   // only with withAttribute
    $class->create();  // T
}
```

- **`<T>` is optional.** Membership is `is`, as `implementing` decides today: implements or extends,
  and a concrete `T` lists itself (`nvs_hir::implementors`, `crates/nvs-hir/src/hierarchy.rs:1775`).
  Without `<T>` the query lists every discoverable class and the row's `T` is `object`. `T` takes an
  interface or a class; any other type does not compile (`E0743`, unchanged).
- **The second type parameter `C`** is a callable type that returns `T`:
  `Core\Program::classes<Tab, callable(Db, User): Tab>()` gives `$class->create($db, $user)`. Without
  `C`, `C` is `callable(): T`. A `C` that is not a callable returning `T` is `E0838` (unchanged code,
  card rewritten).
- **The filters**, all optional, all combined with AND, in a trailing options bag on the registry row:
  - `hasMethod: 'name'`: the class declares or inherits a method of that name. It gives the answer
    `Core\Reflect\ClassInfo::hasMethod` gives for that class (`crates/nvs-stdlib/src/reflect.rs:710`),
    so any visibility and static methods count, and a property hook is no method.
  - `declares: 'name'`: the class itself declares a method of that name. An inherited method does not
    count.
  - `withAttribute: X::class`: `X` is written on the class itself, on one of its methods or on one of
    its properties. A promoted constructor parameter is a property. A method or property counts when
    `Core\Attributes::get<X>` would find `X` on it for that class
    (`rule:attributes/a-retrieval-matches-the-declaration-it-names`), so an inherited method or property
    counts and an attribute on a parent class does not. An `X` that is not an attribute declaration is
    `E1008` (unchanged). An `X` whose declared sites include none of class, method and property is a new
    error (§ *Diagnostics*).
  - `inNamespace: 'App\Admin'`: the full class name starts with that namespace followed by `\`. The
    match is by whole namespace segments, so `App\Admin` does not list `App\AdminTools\Page`. A leading
    `\` is ignored. Names compare as the compiler compares class names.
  - `alsoIs: [A::class, B::class]`: every listed class must also be each of these types, by `is`. The
    row type stays `T`. Each entry is an interface or a class (`E0743`).
- **Every filter value is a literal**: a string literal, an `X::class` literal, or an array literal of
  `X::class` literals. A value that is not a literal, an empty string and an empty array do not
  compile (§ *Diagnostics*). `implementingWith` silently gives `null` for a non-literal member today;
  that behaviour goes with it.
- **The order is by full class name, always.** No sort option.
- **The listing scope is `implementing`'s, unchanged**: only a class in a
  folder with `discoverable` (`rule:programs/autoload`), the entry, and files it `require`s; never an
  abstract class; never a `#[TestOnly]` class, under `nvs test` too
  (`rule:testing/a-test-only-declaration-is-test-code`). A query is a use of every class it lists, so a
  `[[restrict]]` row of `package.toml` applies to it as it does to `implementing` today
  (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`,
  `crates/nvs-cli/tests/restrict_use_forms.rs:97`). The opt-in scan stays: a program that calls no
  `classes` (and no other scanning member) does no scan (`crates/nvs-hir/src/requires.rs:1322`).

**The row class is `Core\Program\FoundClass<T, C, A>`.** It is a generic `Core` class on the roster
`GENERIC_CLASSES` (`crates/nvs-stdlib/src/registry.rs:4528`), invariant in all three parameters. `A` is
the attribute declaration of `withAttribute`, or `null` without it. A program that writes the row
type in a signature may leave out trailing parameters: `FoundClass<T>` is
`FoundClass<T, callable(): T, null>`, and `FoundClass<T, C>` is `FoundClass<T, C, null>`. The roster
entry records the defaults, and only this entry has any. Fallback if the roster cannot take defaults
without a wide change: a written row type names all three, and the rule says so.

- **`name`** is a read-only property, `string`.
- **`matches`** is a read-only property, `array<{member: string, target: string, attribute: A}>`, one
  entry per place `A` is written on the class. `target` is `'class'`, `'method'` or `'property'`.
  `member` is the method or property name, and `''` for the class itself. The order is the class
  first, then the class's own members in the order written, then inherited members from the nearest
  parent outward, each in the order written. A repeatable attribute written twice is two entries.
  Reading `matches` on a row whose `A` is `null` is a new error (§ *Diagnostics*).
- **`create(...)`** is a method whose parameters are `C`'s and whose result is `T`. It is checked
  against every listed class at the query: each constructor must accept `C`'s arguments as a written
  `new` would (`E0839`, unchanged code), and faces the constructor visibility a written `new` faces at
  the query (`E0471`). Without `C`, a listed class whose constructor needs an argument does not compile,
  and the error is on the `create()` call, so a query that never calls `create()` lists such classes
  freely (`E0744`, unchanged code, card rewritten to say so).
- Nothing else is on the row. Everything else comes from
  `Core\Reflect\ClassInfo::forClass($class->name)`.

**`Core` properties a program reads.** `CoreClass` (`crates/nvs-stdlib/src/registry.rs:1978`) gains a
`properties` list: name, type and card per property, each a slot of the instance. Its `slots` doc
(`:1994`) says no `Core` instance has a property a program can reach; that sentence changes to name
this list. `FoundClass` is the only class that fills it, so every other class pays nothing. A write
to such a property does not compile, under the code the checker already gives a write to a read-only
property. Completion and hover read the list as they read `instance` methods.

**`create()` dispatch.** A row holds its class's id in a hidden slot. For each pair of a listed class and
a `C` that any query in the program lists, codegen emits one function that takes `C`'s parameters and
runs the written `new Class(...)` with them, defaults filled as a written `new` fills them. It is
registered on that class's descriptor under `C`. `$class->create(...)` reads the function from the
descriptor of the row's class and calls it. Because `FoundClass` is invariant and no program can make a
row, every row's `C` is the `C` of a query that registered the function, so the lookup always finds
one. No code address is ever a value. Fallback if per-descriptor registration does not fit
`ClassTable`: one program-wide table keyed by class id and `C`, built once per worker. A `switch` on a
position in the query's list was declined: a row passed to another function no longer knows its query.

**Speed.** The rows of a query without `withAttribute` are one constant array, built once per worker
(core) from a recipe when the program loads, as the program's other constant arrays are
(`crates/nvs-runtime/src/array/constants.rs:1`, `crates/nvs-codegen/src/constants.rs:1`). Reading it costs
one reference count and allocates nothing (`rule:classes/a-constant-value-is-folded-when-the-program-compiles`).
`FieldDefault` (`crates/nvs-runtime/src/object.rs:1139`) gains the recipe for a `FoundClass` row: its
class, its name and its hidden class id. A row object carries the same owner bias as a constant array,
so a request never frees it. A row has no writable property and no method that changes it, so one
row shared by every request on a worker shows a request nothing another request did.

- **Attribute payloads in `matches`.** Stage 4 first checks whether a payload, an anonymous object
  resolved into the constant pool (`rule:attributes/payload-is-a-compile-time-constant`), can be
  written to or observed changing by a program. If no program can change one, the payloads are part of
  the same constant and a `withAttribute` query also allocates nothing. If a program can, a
  `withAttribute` query builds its list at each evaluation where the call stands: one row object, one
  `matches` array and one payload object per match, charged to the request and freed with the array,
  as `implementingWith` does today. Request isolation outranks the saving, so the second branch is
  taken whenever the check is not a proof. The rule records which branch holds and what it spends.
- **`create()`** costs the `new` it runs plus one descriptor read and one indirect call.
- **The proof is a count**, never a clock (`rule:programs/less-work-is-taken`): the lowering test counts
  one constant-array read and no `new` per query, and the codegen test counts zero allocations for
  reading a query in a loop.
- **Compile cost**: one function per listed class per distinct `C`, and the scan the program already
  opted into.

**Diagnostics.** Three new codes in `crates/nvs-diagnostics/src/code/types_e10.rs` (its highest is
`E1026` at `:321`; take the highest plus one when the stage lands, since other goals allocate there too):
a filter value that is not a non-empty literal; `matches` read on a row of a query without
`withAttribute`; a `withAttribute` declaration that can never be written on a class, method or
property. Each gets its card, and each message is held to AGENTS.md § *Text an end user reads*.
`E0743`, `E0744`, `E0838`, `E0839`, `E0471` and `E1008` are reused, and the cards of `E0744`, `E0838`
and `E0839` are rewritten to name `classes`. `E0798` and `E0728` stay with `Core\Attributes`, where
they belong; no query raises them. No code is retired.

**The rule home.** One new fragment, `docs/rules/programs/classes.md` (its token is `programs/classes` once it exists),
replaces `docs/rules/programs/implementing.md`, `implementing-with.md` and `constructors.md`. Stage 2
writes it with status `designed` and owner `class-query` in `data/rules/programs/classes.json`, and
stage 7 flips it to `shipped` and deletes the three. It carries the shape, the scope, the order, the
row, the cost of § *Speed* with the payload branch that holds, and this Declined list:
- **An OR or NOT filter.** Two queries and a merge give OR, and a loop that skips gives NOT.
- **Abstract classes in the list.** An abstract class cannot be created, and `<T>` with an abstract
  class already lists its concrete classes.
- **Free functions in the list.** A function has no class to create and no row to read.
- **A sort option.** The order is by full class name; any other order is the program's own sort.
- **An `extending<T>()` member** (moved from `implementing.md`). `<T>` with `is` covers extending.
- **A route listing, `Core\Router::routes()`** (moved from `implementing-with.md:39-41`).
  `classes(withAttribute: Core\Route::class)` gives each route method's `#[Route]`, and a second query
  gives its `#[Access]`.
- **A retrieval that takes an instance** and **an interface that requires an attribute** (moved from
  `implementing-with.md`), with their reasons.
- **Class names to pass to `Core\Reflect::construct`** (moved from `constructors.md`).

The Declined entry *A hierarchy reader on `Core\Reflect\ClassInfo`* of `implementing.md` is not
carried over as declined. Its reason was that a program could not obtain a list to filter; the query
gives one, and the new rule says so in one sentence beside the reflection members it points to.

**The two reflection members** (`rule:core-classes/reflect`).
- `Core\Reflect\PropertyInfo::hasGetHook(): bool` and `hasSetHook(): bool`: true when the property has
  that hook, its own or inherited. The runtime has each class's hooks, own and inherited
  (`ClassDesc.hooks`, `crates/nvs-runtime/src/object.rs:623`; `hook_row` at `:2730`). The row gets two
  bool slots beside `readonly` (`crates/nvs-stdlib/src/reflect.rs:1636`), filled where the row is built
  (`:2140`). Cost: two values per property row, built once per process with the rest of the
  description. The fragment's Declined bullet *More modifiers on `PropertyInfo`*
  (`docs/rules/core-classes/reflect.md:111`) keeps `static`, a default value and an observer, and
  stops listing hooks.
- `Core\Reflect\MethodInfo::declaringClass(): string`: the full name of the class that declares the
  method. `ClassInfo::methods` lists inherited methods too. The runtime `MethodRow`
  (`crates/nvs-runtime/src/object.rs:947`) records no declaring class today, so it gains the declaring
  class's id, set where inherited rows are merged (`ClassTable::set_methods`, `object.rs:3883`, called
  from `crates/nvs-codegen/src/lib.rs:1922` and `:4385`). The `MethodInfo` row gets one slot beside
  `class` (`reflect.rs:1274`). Cost: one id per method row per class, for the program's lifetime.

**Incremental reload.** A query's result depends on every listed class's declaration: its name, its
methods and the attributes the filters read. A change under a discoverable folder (a new class, a
method added, an attribute removed) must recompute the result. Today a compiled unit records the
directories the scan listed (`crates/nvs-hir/src/autoload.rs:624`, `crates/nvs-cli/src/script.rs:4097`),
which covers a new file but not a changed declaration in a file already listed. Stage 5 writes the
three tests first and fixes what they show: the key of a function that holds a query includes a digest
of what the query's filters read from each listed class.

**The editor.** Completion, hover and signature help read the registry rows, so the options bag, the
`FoundClass` properties and `create` show with no special case once stage 2's rows exist. The
whole-program unused check (`crates/nvs-lsp/src/index.rs:3467`) treats `classes` as it treats
`implementing` today.

**Feature proofs.** Every new member owes `about.md`, Novis and Rust tests, three examples, one bench
with its growth, one attack under `tests/hostile/`, and its help in the binary
(`rule:testing/feature-proofs`). `bun nv proofs --id '<feature>'` lists what one owes. The new features
are `Core\Program::classes`, `Core\Program\FoundClass::create`, the reference section that replaces the
two in `docs/reference/lang/90-attributes.md` (`:3093`, `:3383`), `PropertyInfo::hasGetHook`,
`hasSetHook` and `MethodInfo::declaringClass`. The removed features' examples, attacks and benches are
deleted (stage 7). Every comment in a `.nvs` file the website publishes follows AGENTS.md § *Text an
end user reads*, with neutral names (`Blog`, `Shop`, `Plugin`, `App\Admin`, `example.com`).

**Website.** `website/src/data/changes.json` gets: one `new` entry for `Core\Program::classes` and
`Core\Program\FoundClass::create`; three `removed` entries, one each for `implementing`,
`implementingWith` and `constructors`, each with `instead` naming the `classes` call that replaces it;
one `new` entry for `hasGetHook` and `hasSetHook`; one `new` entry for `declaringClass`. Then `bun nv site
--check stale`, `changes` and `review` are green.

**Lanes.** Stage 1 touches `reflect.rs`, `object.rs`'s method rows and `nvs-codegen/src/lib.rs` only,
and may run as a side goal while stages 2 to 4 run. Stage 4 also edits `object.rs` (`FieldDefault`),
so if stage 1 runs on a side branch it merges `main` before it lands. Stages 2 to 8 run in order: each
builds on the last. `crates/nvs-types/src/expr/calls.rs` and `crates/nvs-ir/src/lower/expr.rs` are
shared with any chain goal that checks or lowers calls, so a side branch merges `main` before it lands.

**How stage 2 built the registry rows** (a session's call, by the ordering's simplicity).
- `FoundClass`'s defaults are a sibling roster, `GENERIC_DEFAULTS` with `TypeDefault`
  (`crates/nvs-stdlib/src/registry.rs`, beside `GENERIC_CLASSES`), read through
  `class_type_defaults`. A third column on `GENERIC_CLASSES` would change its twelve readers, and
  `CoreTy` has no `null` type to state a default with.
- Each filter option is typed `?string` (`alsoIs` `?array<string>`) with default
  `Const::NeverWritten`. The checker reads each value off the call's AST as a literal, so the
  option types only let the argument check pass; no value reaches a helper.
- `classes`' registry return type is `array<FoundClass<T, C, mixed>>`, for the card. The checker
  builds the real type, as `expand_with` does.
- `create`'s row is `create(mixed ...$arguments): T`, for the card. Stage 3 checks the arguments
  against `C`.
- The new code is `E1027` (`E_CLASS_QUERY_FILTER_NOT_LITERAL`), and the rule fragment names it.

**How stage 2 built the checker** (a session's call, by the ordering's simplicity).
- **The filters are written as the options bag, `classes<Plugin>({ hasMethod: 'render' })`.** A
  named argument fills a parameter and never an option of a bag (`map_arguments`,
  `crates/nvs-types/src/expr/args.rs`), so the `hasMethod: 'render'` form of § *The shape* is
  `E_UNKNOWN_ARG_NAME` there. Every `Core` options bag is written this way
  (`rule:core-api/shape-rules`). Teaching named arguments to fill a bag for one member was declined:
  it is a second call grammar for one member. The rule fragment's example and every later stage write
  the braces.
- The list without `T` is `nvs_hir::concrete_classes` (every non-abstract class outside `Core`) kept
  to `SymbolKind::Class`, then the same test-only and `discoverable` filter as `implementing`
  (`crate::test_code::listed_classes`).
- `withAttribute` is read by `crate::retrieval::written_on_class`: `sites_for` on the class itself,
  each own property and promoted parameter, and each method name that carries an attribute anywhere
  on the `extends` chain, read where it is declared. `X::class` resolves through
  `crate::attributes::declaration_named`, which reports `E1008` for a name that is not an attribute.
- A written `C` that is not a callable returning `T` is `E0838` already, in `expand_classes`'
  `returns`. Stage 3 rewrites its card.
- The record is `ExprInfo::ProgramClasses { classes, maker, attribute }`, tag 42, recorded instead of
  `ExprInfo::Call`. `nvs-ir` does not read it yet. A query is a use of each listed class's type in
  `deprecated::template`, so a `[[restrict]]` row already sees it.
- `lower_generic_interface` (`crates/nvs-types/src/lower.rs`) fills a left-out trailing parameter
  from `class_type_defaults`, so `FoundClass<Plugin>` is the type the query returns.

**How stage 5 met § *Incremental reload*** (a session's call, by the ordering's simplicity).
- **No digest of its own per query.** The checker reads every listed class's file to test the
  filters, so that file is in the program's read set, and its digest is already in the unit's key
  and the manifest. A new file changes the listing a unit records. The three `reload` tests and the
  miss case "a method added to a scanned class" were green before any change to the key. The rule
  fragment's paragraph *An edit under a scanned folder* records it.
- **Completion of the filters reads `ExprInfo::ProgramClasses`** as the call of
  `Core\Program::classes` (`option_key_at`, `crates/nvs-lsp/src/completion.rs`), and hover answers a
  `Core` class's `properties` row (`core_property`, `crates/nvs-lsp/src/hover.rs`).

**The goal file's edit claim (d40).** The user released the claim the retired interactive session of
`has-key-read` held on this file, so the loop commits this goal's file and its handoff itself.

**How stage 4 built the rows** (a session's call, by the ordering's security first, then latency).
- **A row of a query without `withAttribute` is immortal and built once per unit**, not once per
  core. An object built per core would join the live list of whichever context is current while
  the set is built, and a teardown sweep would free it under the set. An immortal row is on no
  list, every core reads it without writing a count, and `Core\Reflect`'s descriptions already
  stand on the same soundness argument (`crates/nvs-runtime/src/descriptions.rs`). The owner bias
  of § *Speed* is therefore not needed: a release of an immortal writes nothing.
- **The recipe owns the row**, `FoundRow.built: Option<Arc<ImmortalRow>>`, so the arena lives as
  long as every core's set that points into it; a set drops its arrays before its recipes.
  `ImmortalRow` carries its own `unsafe impl Send` and `Sync`, argued as the descriptions are.
- **A recipe is keyed before it is linked**, so a key never prints an address and a placed
  function's recorded `ConstArray` read stays stable across compiles.
- **The payload branch is the second**: an anonymous object is writable, so a `withAttribute` query
  builds its rows at each evaluation.
- **`create()`'s function is a static method `create$<key>` on the listed class**, with `<key>` a
  digest of `C`'s parameter types. That is the per-descriptor registration § *`create()` dispatch*
  names: the method table already maps a name to code, and `CallVirtual` already looks a name up
  on a `ClassDesc`. No new table and no new instruction.

**A class query is a use of each listed constructor** (a session's call, by security first). A
`[[restrict]]` row on `Class::constructor` did not see a query, so a row's `create()` ran a restricted
constructor with no error. The query names each listed constructor in `deprecated::template`
`resolved`, whether or not `create()` is called, because a row passed to another function no longer
knows its query. Cost: a query that never calls `create()` is refused by a constructor row too
(`a_class_query_that_creates_uses_each_listed_constructor`).

## Stages

### 1. PropertyInfo says which hooks a property has, and MethodInfo names the class that declares a method

**Split:** the three features' examples, attacks, benches and `.nvst` cases go to one writing subagent
once the members build. Its brief names AGENTS.md § *Text an end user reads* and the directories below.

- [x] `crates/nvs-stdlib/src/reflect.rs:1625` and `:1636`: rows `hasGetHook` and `hasSetHook` beside
  `isReadonly`, two slots after `readonly`, slot constants beside `PROPERTY_READONLY_SLOT` (`:313`),
  cards beside `PROPERTY_IS_READONLY_DOC` (`:1658`), bodies beside `:3806`, `address()` arms beside
  `:2650`. `rule:core-classes/reflect`, `rule:core-api/reference-card`.
- [x] `crates/nvs-stdlib/src/reflect.rs:2140`: the row fills both bits from the class's hooks
  (`crates/nvs-runtime/src/object.rs:2730`, `hook_row`), own and inherited.
- [x] `crates/nvs-runtime/src/object.rs:947` and `:3883`: `MethodRow` gains the declaring class's id,
  set at the merge of inherited rows, with the `crates/nvs-codegen/src/lib.rs:1922` and `:4385` callers.
  Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.
- [x] `crates/nvs-stdlib/src/reflect.rs:1229` and `:1274`: `MethodInfo::declaringClass` row, slot,
  card, body and `address()` arm; the row is filled at `:2165`.
- [x] `crates/nvs-stdlib/src/reflect.rs:8123`: the three tests of the check `hooks`, beside the
  `isReadonly` tests. Then `cargo test --lib property_info_` and `cargo test --lib method_info_names`
  once each.
- [x] `docs/rules/core-classes/reflect.md:24` and `:111`: one sentence for the two hook members, one for
  `declaringClass`, and the Declined bullet no longer lists hooks.
- [x] Feature proofs for the three members: `docs/examples/core/Reflect-PropertyInfo/hasGetHook/about.md:1`,
  `docs/examples/core/Reflect-PropertyInfo/hasSetHook/about.md:1` and
  `docs/examples/core/Reflect-MethodInfo/declaringClass/about.md:1`, each with three examples beside
  it; one attack each under `tests/hostile/core/Reflect-PropertyInfo/` and
  `tests/hostile/core/Reflect-MethodInfo/`; `benches/members/core/Reflect-PropertyInfo/hasGetHook.nvs:1`,
  `hasSetHook.nvs:1` and `benches/members/core/Reflect-MethodInfo/declaringClass.nvs:1`; three `.nvst`
  cases each beside
  `tests/conformance/core/reflect-property-info-says-which-properties-are-lateinit-and-readonly.nvst:1`.
  `bun nv proofs --id 'Core\Reflect\PropertyInfo::hasGetHook'` and the two others name nothing.
- [x] `website/src/data/changes.json:1`: the two `new` entries of § *Website* for these members.

### 2. Core\Program::classes is checked: its row class, membership, the five filters and the literal error

**Split:** none. The checker work shares `crates/nvs-types/src/program.rs` throughout.

- [x] `docs/rules/programs/classes.md:1` and `data/rules/programs/classes.json:1` (new): the fragment
  of § *The rule home*, status `designed`, owner `class-query`. Then `bun nv rules --render`.
- [x] `crates/nvs-stdlib/src/registry.rs:1978` and `:4528`: the `properties` field of § *`Core`
  properties a program reads* (empty on every existing class), and the `FoundClass` roster entry
  with its defaults.
- [x] `crates/nvs-stdlib/src/program.rs:118` and `:173`: the `classes` row with its options bag, the
  `Core\Program\FoundClass` class (`// rank:` after Program's 560) with `name`, `matches` and the
  `create` instance row, their cards, and aborting bodies as `:298` has for the old members.
  `rule:core-api/reference-card`.
- [x] `crates/nvs-types/src/expr/calls.rs:1100` and `crates/nvs-types/src/program.rs:68`: `classes`
  dispatches to a new `expand_classes` beside `expand` (`:90`). It reuses `selector_of` (`:528`) for
  `T` and each `alsoIs` entry, and `listed_implementors` (`crates/nvs-types/src/test_code.rs:159`) for
  the list, extended to every discoverable class when `T` is absent.
- [x] `crates/nvs-types/src/program.rs:90`: the five filters of § *The shape*, the literal check and
  the row type `FoundClass<T, C, A>`. A new `ExprInfo` variant beside `ProgramInstances`
  (`crates/nvs-types/src/expr_table.rs:1766`) records the listed classes and `C` and `A`.
- [x] `crates/nvs-diagnostics/src/code/types_e10.rs:321`: the literal-value code with its card.
- [x] `crates/nvs-hir/src/requires.rs:1322`: `classes` joins `PROGRAM_SCAN_MEMBERS`; a test beside
  `constructors_alone_opts_the_program_into_the_scan` (`:4180`),
  `a_program_that_queries_classes_alone_opts_into_the_scan`.
- [x] `crates/nvs-types/src/program.rs:1161`: the seven checker tests of the check `filters`, beside
  the `program_implementing_*` tests, on neutral classes (`Plugin`, `App\Admin\Page`). Then
  `cargo test --lib program_classes_` once.

### 3. create() and matches are typed and checked against every listed class

**Split:** none.

- [x] `crates/nvs-types/src/program.rs:445` and `:565`: `create(...)` on a `FoundClass` receiver is
  checked per § *The row class*: `constructor_fitting` for each listed class against `C` (`E0839`),
  visibility (`E0471`), and without `C` the no-argument demand at the `create()` call (`E0744`).
  `docs/rules/programs/classes.md`.
- [x] `crates/nvs-types/src/program.rs:221` and `crates/nvs-types/src/retrieval.rs:863`: `matches`
  gathers every place `A` is written on each listed class, in the order of § *The row class*, with
  `fold_payload` per place.
- [x] `crates/nvs-types/src/expr_table.rs:1790`: the `ExprInfo` of stage 2 carries the per-class
  matches.
- [x] `crates/nvs-diagnostics/src/code/types_e10.rs:321`: the two codes for `matches` without
  `withAttribute` and an attribute with no class, method or property site, with cards; the cards of
  `E0744`, `E0838` and `E0839` (`types_e07.rs:864`, `types_e08.rs:661`, `:676`) name `classes`.
- [x] `crates/nvs-types/src/program.rs:1161`: the seven tests of the check `created`. Then
  `cargo test --lib program_classes_` once.
- [x] `tests/conformance/reject/program-classes-needs-a-literal-for-every-filter.nvst:1`,
  `program-classes-matches-needs-with-attribute.nvst:1` and
  `program-classes-create-names-the-class-whose-constructor-does-not-fit.nvst:1`: one reject case per
  new or reworded refusal.

### 4. a query is one constant array built once per worker, and create() is an ordinary new

**Split:** none. The three `.nvst` cases may go to a writing subagent once the codegen test is green.

- [x] Check of § *Speed*, first: can a program write to or observe a change in an attribute payload
  (`rule:attributes/payload-is-a-compile-time-constant`)? Record the branch that holds in
  `docs/rules/programs/classes.md`.
  - [x] An anonymous object's fields are writable (`rule:types/shape-type`), so the second branch
    holds, and the rule's **Memory** bullet says so.
- [x] `crates/nvs-runtime/src/object.rs:1139`: the `FieldDefault` recipe for a `FoundClass` row (and
  for a payload, if the first item proved it immutable), and the owner bias on the row object.
  - [x] `FieldDefault::Found(FoundRow)`, its codec tag 12, `FORMAT` 15.
  - [x] The row is immortal (`ImmortalRow`, `crates/nvs-runtime/src/descriptions.rs`), so it needs
    no owner bias: a retain or release of it writes nothing.
  - [x] `FoundClass`'s `SLOT_TYPES` row, `NotReadBack(PROGRAM_CLASS)`.
- [x] `crates/nvs-ir/src/lower/expr.rs:403` and `:4142`: the query's `ExprInfo` lowers to one
  `ConstArray` read (`crates/nvs-ir/src/ir.rs:2802`), or to a per-evaluation build for a
  `withAttribute` query under the second branch.
  - [x] Without `withAttribute`: one `ConstArray` of `Found` rows (`found_rows`).
  - [x] `$class->name` reads the slot (`nvs_stdlib::core_property_slot`).
  - [x] With `withAttribute`: a per-evaluation build of rows with `matches`
    (`lower_found_rows_with`).
- [x] `crates/nvs-codegen/src/emit.rs:5423` and `crates/nvs-codegen/src/lib.rs:1922`: the `create`
  functions per listed class and `C`, registered on the class descriptor, and the `create()` call as
  a descriptor read and an indirect call, per § *`create()` dispatch*.
  - [x] `ExprTypeTable::found_makers`, a program row recorded at the query (`FORMAT` 16).
  - [x] `link` makes one static `create#<key>` per class and `C` (`lower_found_create`).
  - [x] The call: `Lowering::lower_found_create_call`, a `CallVirtual` on the row's `class` slot.
- [x] `crates/nvs-ir/src/lower/tests.rs:8290`: `a_class_query_lowers_to_one_constant_array_read_and_no_new`
  beside the enumeration's release test. Then `cargo test --lib a_class_query_lowers` once.
- [x] `crates/nvs-codegen/tests/program_classes.rs:1` (new): the five tests of the check `once`, the
  first counting allocations. Then `cargo test --test program_classes` once.
- [x] `tests/conformance/core/program-classes-lists-every-class-that-matches-a-query.nvst:1`,
  `program-classes-create-builds-each-class-with-the-arguments-you-pass.nvst:1` and
  `program-classes-matches-gives-each-attribute-with-its-place.nvst:1`, each writing `->create(` or
  `->matches` as its question needs.
  - [x] The `create` and `matches` cases, green under `target/debug/nvs test`.
  - [x] The listing case, with its classes in `autoload` folders.

### 5. the editor and incremental reload know the query

**Split:** none. The two groups share no file: the editor items, then the reload items.

- [x] `crates/nvs-lsp/src/index.rs:3467`: `classes` sets `scanned` as the three old members do; a test
  in `crates/nvs-lsp/tests/index.rs:1`, `a_class_query_keeps_every_class_it_can_list_in_use`. Then
  `cargo test --test index a_class_query` once.
- [x] `tests/lsp/completion/a-class-query-offers-its-filters.lspt:1`,
  `tests/lsp/hover/a-found-class-row-shows-its-properties.lspt:1` and
  `tests/lsp/diagnostics/a-class-query-filter-that-is-not-a-literal.lspt:1`
  (`rule:ide/an-lsp-answer-is-frozen-as-an-lspt-case`).
- [x] `crates/nvs-cli/tests/live_edit.rs:480`: the test moves to `classes` under the name
  `a_new_module_under_a_discovery_directory_joins_classes_without_a_restart`, and the two new tests of
  the check `reload` go beside it. Run `cargo test --test live_edit classes` once before the fix, to see
  which are red.
- [x] `crates/nvs-cli/src/script.rs:4097`, `crates/nvs-cli/src/cache/per_file/manifest.rs:261` and
  `crates/nvs-config/src/cache.rs:389`: per § *Incremental reload*, the digest of what each query
  reads from its listed classes joins the key, so the two new tests go green. A case beside
  `crates/nvs-cli/tests/whole_hit.rs:309`, "a method added to a scanned class", is a miss.

### 6. every caller in the tree moves to Core\Program::classes

**Split:** an `Explore` subagent first lists every call of the three old members outside
`crates/**/src` and `docs/goals/`, as `path:line`. Then writing subagents by disjoint group: (a) the
conformance cases, (b) the Rust tests and their fixtures, (c) `examples/` and the `.lspt` cases. None
builds; the session builds once they end. The old members' own feature-proof directories are not
moved here; stage 7 deletes them.

- [x] `tests/conformance/core/program-implementing-enumerates-every-implementor.nvst:1` and the other
  24 cases that call an old member (10 more under `tests/conformance/core/`, 8 under
  `tests/conformance/lang/`, 6 under `tests/conformance/reject/`): each is rewritten onto `classes`
  and renamed to say the same thing of `classes`, or deleted where stage 3's or 4's cases already pin
  it. Its expected output is never edited to pass.
- [x] `crates/nvs-types/src/program.rs:688`: the 13 `program_implementing_*` and
  `program_constructors_*` tests are deleted where a `program_classes_*` test pins the same fact, and
  moved onto `classes` otherwise.
- [x] `crates/nvs-cli/tests/test_only_run.rs:61` and `crates/nvs-cli/tests/restrict_use_forms.rs:97`:
  the tests of the checks `test-only` and `restrict`, moved and renamed. Then `cargo test --test
  test_only_run classes` and `cargo test --test restrict_use_forms a_class_query` once each.
- [x] `crates/nvs-cli/tests/bundle.rs:208`, `crates/nvs-ir/src/lower/tests.rs:8290`, `crates/nvs-lsp/tests/completion.rs:537`,
  `crates/nvs-lsp/src/definition.rs:2303`, and the fixtures
  `crates/nvs-cli/tests/fixtures/bundle-autoload/app.nvs:4` and
  `crates/nvs-cli/tests/fixtures/test-only/clock.nvs:32`: each moves to `classes`.
- [x] `examples/commands.nvs:5`, `examples/program.nvs:2`, `examples/program/Module.nvs:4` and
  `examples/routes.nvs:5`: each moves to `classes`.
- [x] The four `.lspt` cases that name `implementing`:
  `tests/lsp/completion/an-autoload-bag-offers-the-features-not-yet-written.lspt:16`,
  `tests/lsp/signature/an-autoload-call-shows-every-feature.lspt:21`,
  `tests/lsp/references/an-attribute-declaration-lists-its-uses-and-its-retrievals.lspt:16` and
  `tests/lsp/definition/a-calls-type-argument-answers-the-class-it-names.lspt:10`.
- [x] `tests/hostile/lang/programs/autoload-find-a-class-by-its-namespace/03-name-a-class-of-another-module.nvs:43`
  and `tests/hostile/lang/testing/testonly-code-that-only-tests-can-use/01-production-code-reaches-for-test-only-code.nvs:57`
  move to `classes`. Then `cargo build` and `cargo clippy --all-targets -- -D warnings`.

### 7. the three old members are gone, and one rule fragment replaces their three

**Split:** an `Explore` subagent lists every citation of the three old rules, `programs/implementing`,
`programs/implementing-with` and `programs/constructors`, and every `seeAlso` naming them (64
files on 2026-12-15, 21 of them under `crates/`). Two writing subagents then sweep them, one for
`crates/` and one for `docs/`, `tests/` and `data/`. The reference chapters are the session's own.

- [x] `crates/nvs-stdlib/src/program.rs:126`, `:136`, `:146`, `:183`, `:197`, `:216`, `:248` and
  `:298`: the three rows, their cards, shapes and bodies are deleted. A test beside them,
  `core_program_has_one_class_query_and_no_other_enumeration_member`.
- [x] `crates/nvs-types/src/program.rs:90`, `:179`, `:329` and `crates/nvs-types/src/expr_table.rs:1766`,
  `:1790`, `:1807`: the old expansions and their `ExprInfo` variants are deleted; the lowering arms at
  `crates/nvs-ir/src/lower/expr.rs:4142`, `:4268` and `:4338` go with them.
- [x] `crates/nvs-hir/src/requires.rs:1322` and `crates/nvs-lsp/src/index.rs:3454`: only `classes` is
  left in each list; the scan tests at `requires.rs:4149` and `:4180` are deleted.
- [x] `docs/rules/programs/implementing.md:1`, `implementing-with.md:1`, `constructors.md:1` and their
  `data/rules/programs/*.json` are deleted; `data/rules/programs/classes.json:1` is `shipped`; every
  citation the subagent listed now names the new fragment's token. Then `bun nv rules --render` and
  `bun nv rules --check`.
- [x] `docs/reference/lang/90-attributes.md:3093` and `:3383`: the two sections become one,
  `` `Core\Program::classes<T>()`: every class that matches a query ``; `docs/reference/core/Program.md:6`,
  `docs/reference/lang/10-programs.md:1232`, `95-testing.md:1796`, `docs/reference/tools/35-packages.md:178`
  and `docs/reference/tools/50-agents.md:412` name `classes`.
- [x] The old features' proofs are deleted: `docs/examples/core/Program/implementing/`,
  `implementingWith/`, `constructors/`,
  `docs/examples/lang/attributes/core-program-implementing-i-every-class-that-is-an-i/`,
  `docs/examples/lang/attributes/core-program-implementingwith-i-t-member-every-implementor-with-one-attribute/`,
  the five matching `tests/hostile/` directories, and `benches/members/core/Program/implementing.nvs`,
  `implementingWith.nvs`, `constructors.nvs` and the four `benches/members/lang/attributes/core-program-implementing*`
  files. `docs/examples/lang/attributes/chapter.md:5`,
  `docs/examples/lang/programs/autoload-find-a-class-by-its-namespace/about.md:10` and `details.md:21`,
  and `docs/examples/lang/testing/testonly-code-that-only-tests-can-use/about.md:14` and `details.md:28`
  name `classes`.
- [x] `website/src/data/changes.json:1`: the three `removed` entries of § *Website*, each with
  `instead`. `website/src/content/docs/syntax/attributes/commands-and-discovery.mdx:4` and
  `website/src/content/docs/syntax/programs/namespaces.mdx:29` name `classes`. Then `cargo build`,
  `cargo clippy --all-targets -- -D warnings` and `cargo test --lib core_program_has_one` once.

### 8. the new features have their feature proofs, and the website says so

**Split:** once the session lists what is owed with `bun nv proofs --owed --goal class-query`, one
writing subagent per feature writes its about.md, three examples, attack and bench, side by side, as
their directories are disjoint. Each brief names AGENTS.md § *Text an end user reads*, the neutral
names, and § *Feature proofs*. The session reviews each against prose.md § *A newcomer reads it*.

- [x] `docs/examples/core/Program/classes/about.md:1` and three examples beside it: plugins that have
  a `render` method, every page under `App\Admin` with its `#[Route]` methods read from `matches`, and
  tabs created with `create($db, $user)`.
- [x] `docs/examples/core/Program-FoundClass/create/about.md:1` and three examples beside it.
- [x] The reference section of `docs/reference/lang/90-attributes.md:3093` gets its example directory
  under `docs/examples/lang/attributes/`, as `bun nv proofs --owed` names it.
- [x] `tests/hostile/core/Program/classes/01-reach-a-hidden-class-through-a-filter.nvs:1`: an attack
  that tries to reach a `#[TestOnly]` class, an abstract class and a class outside a `discoverable`
  folder through every filter, and gets none.
  `tests/hostile/core/Program-FoundClass/create/01-create-a-class-with-a-private-constructor.nvs:1`:
  an attack that tries a private constructor through `create()`, and the program does not compile.
- [x] `benches/members/core/Program/classes.nvs:1` and its `.scale.nvs`: a query read in a loop,
  growing with the listed classes, declaring 0 allocations (or the per-evaluation count of the second
  branch of § *Speed*).
- [ ] `website/src/data/changes.json:1`: the `new` entry for `classes` and `create`. Each handwritten
  page that names the query is reread and stamped (`bun nv site --stamp`). Then `bun nv site --check
  stale`, `changes` and `review` are green.
- [ ] `bun nv proofs --owed --goal class-query` names nothing.

### 9. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of `docs/agent/prose.md` § *A newcomer reads it*, over every page, about.md
  and example the goal wrote, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 8's proofs are written, in three commits. `Core\Program::classes`, `FoundClass::create` and the
section `lang:attributes/core-program-classes-t-every-class-that-matches-a-query` each have about.md,
three examples with `.out`, one attack and one bench; all run green under
`bun nv proofs --run --nvs target/debug/nvs.exe --id <feature>`. Measured with `nvs run --count`: a
plain query reads with 0 allocations (`classes.nvs`, with a `.scale.nvs` that grows the classes),
`create` costs 1, and a `withAttribute` query 12 per evaluation (the section's bench). `changes.json`
has the `new` entry. All 25 texts of the three features and `commands-and-discovery.mdx` had the
newcomer review; every finding is fixed and stamped, and the help cards of `classes` and `create`
now name the second type argument. The `static` fragment is corrected (a `property<static>` element
is `mixed` in `matches`, pinned by
`tests/conformance/reject/a-class-query-reads-a-property-of-static-field-as-mixed.nvst`), and a query
is now a use of each listed constructor (Standing decisions; `restrict_use_forms`, two tests green).

### Next

- [ ] `docs/goals/class-query.md:653` (stage 8, changes.json item): `bun nv site --check changes` is
  red on `Core\Test\SentMail::*` behaviour hashes and on "tests moved" for
  `lang:attributes/an-attribute-is-declared-with-the-places-it-may-be-used`,
  `core-command-and-core-option-the-command-table`, `lang:programs/autoload-find-a-class-by-its-namespace`
  and `tools:editor/nvs-lsp`. Find whether this goal moved them (stage 6/7 callers) and give each a
  `changed` entry or an `unseen` record.
- [ ] `website/site.lock.json:1`: `bun nv site --check stale` (32 left): the pages and about.md of the features above,
  `Core\Reflect\PropertyInfo::hasGetHook`/`hasSetHook` (this goal's stage 1), the `TestOnly` section
  and `tools/editor/index.mdx`. Reread each, then `bun nv site --stamp`.
- [ ] `data/proofs/reviewed.json:1`: `bun nv site --review` still lists texts from batch B's review whose findings are not fixed:
  `lang:programs/autoload-…` about.md and details.md ("`App` is removed", "either" pointing at another
  paragraph), `lang:testing/testonly-…` about.md and details.md (what a call on `mixed` gives),
  `help:tools:agents/a-worked-session` (`strlen` never said to come from PHP),
  `help:tools:packages/restrictions-…` (`Shop\Door\Lock` reads as a class), `syntax/programs/namespaces.mdx`
  ("the first part of a class name" is wrong) and `changes.json` ("the largest" has no noun). Fix,
  then `bun nv site --review --stamp`.
- [ ] `data/perf/members.ndjson:1`: `bun nv proofs --owed --goal class-query`: after the above only `perf` is left, the stale or
  missing perf records, which `bun nv proofs --record-perf` pays on the release binary
  (`bun nv relink --build` first; `target/release/nvs` does not know `classes`).

Tests expected red until the gate looks at them: the reference and `nvs meta` snapshots that list every
`Core` member, any test that pins record `FORMAT` 16, the `ExprTypeTable` dump snapshot, the E0743,
E0744, E0838, E0839, E1008 and E0728 card snapshots, `data/perf/members.md`, and any deprecation or
restriction snapshot where a class query now also names a constructor.

### Backlog

- `$row->create(...)`, the first-class callable of `create`, does not compile (`E0793`: the card row
  declares a variadic parameter). Record it in `docs/rules/programs/classes.md`'s Declined list: a
  closure that calls `$row->create` with its arguments gives the same callable, and the ordering
  favours no second path.
