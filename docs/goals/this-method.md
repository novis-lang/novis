---
looper: 1
title: "Core\\Reflect::thisMethod returns the name of the method that contains the call"
summary: "Reached when Core\\Reflect::thisMethod() is replaced while compiling by the name of the method whose body contains it, an anonymous function gives its enclosing method's name, every place outside a method body and the callable form do not compile with their own code, the help for __METHOD__, __FUNCTION__ and __CLASS__ names the replacement, and the member has its feature proofs, help and pages."
context: [crates/nvs-types/src/paths.rs, crates/nvs-stdlib/src/reflect.rs, docs/rules/programs/relative-paths-resolve-from-their-file.md]
stages:
  - id: 1
    title: "the rule says what Core\\Reflect::thisMethod returns and where it compiles, and its cases are written"
    status: done
    context: [docs/agent/doc-style.md, docs/rules/classes/no-free-functions-or-constants.md, docs/rules/classes/a-constant-value-is-folded-when-the-program-compiles.md, tests/conformance/core/path-this-file-and-this-directory-name-the-file-that-wrote-them.nvst, tests/conformance/reject/path-this-directory-joins-only-a-written-relative-path.nvst]
  - id: 2
    title: the checker replaces every call with the method's name, and every other place does not compile
    status: done
    context: [crates/nvs-types/src/check.rs, crates/nvs-types/src/lib.rs, crates/nvs-types/src/expr/calls.rs, crates/nvs-types/src/expr_table.rs, crates/nvs-ir/src/lower/expr.rs, crates/nvs-diagnostics/src/code/types_e08.rs, crates/nvs-hir/src/members.rs, crates/nvs-diagnostics/src/code/names.rs, crates/nvs-ir/tests/path_constants.rs]
  - id: 3
    title: "the feature proofs, the help and the website for Core\\Reflect::thisMethod"
    status: open
    context: [docs/agent/testing.md, docs/agent/prose.md, docs/examples/core/Reflect/forClass/about.md, benches/members/core/Reflect/forClass.nvs, docs/reference/tools/30-php-differences.md, website/src/data/changes.json]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: names-the-method
    stage: 2
    name: "Core\\Reflect::thisMethod returns the name of the method that contains it, in a method, a constructor, an anonymous function, an extend block and an interface method with a body"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/reflect-this-method-names-the-method-that-contains-it.nvst]
    timeout: 1800
  - id: outside-a-method
    stage: 2
    name: "Core\\Reflect::thisMethod outside a method body, and its callable form, do not compile"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/reject/reflect-this-method-outside-a-method-does-not-compile.nvst]
    timeout: 1800
  - id: lowers-to-a-constant
    stage: 2
    name: "every Core\\Reflect::thisMethod call lowers to a string constant and no call"
    run: [cargo, test, --test, this_method_constant]
    tests: [this_method_lowers_to_a_string_constant]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, this-method]
    timeout: 600
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, this-method]
    timeout: 900
---

# Core\Reflect::thisMethod returns the name of the method that contains the call

## Why

A program cannot get the name of the method it is running in. Novis has no magic constants, so
`__METHOD__` and `__FUNCTION__` are `E0319` like every bare name
(`crates/nvs-hir/src/members.rs:2366`). Only `__FILE__` and `__DIR__` got a replacement:
`Core\Path::thisFile()` and `Core\Path::thisDirectory()`, which the checker replaces with a string
while compiling (`crates/nvs-types/src/paths.rs:274`, `rule:programs/relative-paths-resolve-from-their-file`).

The class already has a syntax: `self::class` and `static::class`. The method does not, so a log
prefix, an error message or a cache key that names its method writes the name by hand as a string.
A rename leaves that string wrong, and nothing checks it. `Core\Reflect` has `forClass`,
`forObject`, `typeOf` and `steps` (`crates/nvs-stdlib/src/reflect.rs:377`), and none of them knows
which method is running.

The user asked for this and chose the shape this goal builds: a member the compiler
replaces with a constant, the way `Core\Path::thisFile` is.

## Standing decisions

**The member is `Core\Reflect::thisMethod(): string` (the user's call: a compile-time member like
`Core\Path::thisFile`).** It sits on `Core\Reflect`, the class that "reads the program's own classes"
(`crates/nvs-stdlib/src/registry.rs:3223`), and the `this` prefix matches `Core\Path::thisFile` and
`thisDirectory`. Declined: the magic constants `__METHOD__` and `__FUNCTION__`, which
`rule:classes/no-free-functions-or-constants` and the no-magic-constants line of
`rule:programs/relative-paths-resolve-from-their-file` already exclude; a home on `Core\Debug`, because
the name is used in production code such as logs and keys, not only while debugging.

**It returns the method's own name, as declared, and nothing else.** In `Shop\Cart::save` it returns
`save`, and in a constructor `constructor`. The qualified form is
`self::class . '::' . Core\Reflect::thisMethod()`. The plain name is the part that has no other
syntax, it is what a `Core\Reflect\MethodInfo` lookup takes, and the qualified form is one
concatenation where splitting a qualified name would be work at run time. Declined: a second member
for the qualified name. Novis has no free functions, so there is no function name to give and no
namespace to add.

**The method is the one whose body contains the call, read from the source.**

- An anonymous function written in a method gives that method's name, as `self::class` gives that
  method's class inside one. The anonymous function has no name of its own, and "the method I am
  written in" is what the reader sees.
- A method an `extend` block adds gives its own name. An interface method with a body gives its
  name.
- Every place that is not inside a method body does not compile, with one new error code: top-level
  script code, a property's default value, a constant's value, an attribute argument and a property
  hook body. A hook is not a method, and giving it a made-up name such as `get` would be a value no
  method has. The help says to write the name as a string there. A method parameter's default value
  follows whatever the defaults rule already allows: if a call does not compile there today, nothing
  changes.
- The safe fallback if one of these cases turns out not to fit: it does not compile. A case that does
  not compile can be allowed later without breaking a program. A wrong name cannot be taken back.

**Every call is replaced while compiling, and the call never runs.** `crate::paths::fold_this`
(`crates/nvs-types/src/paths.rs:274`) is the model, reached from the same arm in
`crates/nvs-types/src/expr/calls.rs:1066`.

- The name is recorded under the call's span in a new `ExprTypeTable` entry beside `written_path`
  (`crates/nvs-types/src/expr_table.rs:4254`), and `nvs-ir` lowers it to `InstKind::ConstStr` beside
  the path at `crates/nvs-ir/src/lower/expr.rs:384`. It is not recorded as `ExprInfo::ClassConst`,
  because `nvs_lsp::index` reads every `ClassConst` as an occurrence of a class constant. It is not
  recorded as a written path, because the path checks read that table.
- The checker learns the method from a new `Env` field set in `check_method`
  (`crates/nvs-types/src/check.rs:1615`) and restored after the body, beside `extend_block`
  (`crates/nvs-types/src/lib.rs:822`). An `Env` field and not a `Ctx` field, because `Ctx` is built
  by hand at about twenty-five sites, and an `Env` field is inherited by an anonymous function's body
  with no extra code. Hook bodies and top-level code are checked outside `check_method`, so they see
  `None`. The fallback, if a body is checked where the `Env` field is wrong: a `Ctx` field set
  everywhere `in_constructor` is.
- The method reference `Core\Reflect::thisMethod`, written with no `()`, does not compile, with the same new code, so the
  helper is never reached. `CoreMethod` needs a symbol, so `nvs_core_reflect_this_method` exists and
  throws, exactly as `nvs_core_path_this_file` does (`crates/nvs-stdlib/src/path.rs:1311`), and a
  Rust unit test asserts that it throws, as `this_file_and_this_dir_throw_without_a_file` does
  (`path.rs:1830`).

**The result is not tainted.** `TextOrigin::Clean("The name is a method of the program itself.")`:
the text comes from the program's source, never from a request.

**The help for the PHP names points at the replacements.** The `E0319` help at
`crates/nvs-hir/src/members.rs:2382` gets one arm for `__METHOD__` and `__FUNCTION__` naming
`Core\Reflect::thisMethod()` and `self::class`, and one for `__CLASS__` naming `self::class`. The
code's card (`crates/nvs-diagnostics/src/code/names.rs:146`) names both. `__LINE__` keeps the
general help: a line number is not part of this goal, and nobody asked for one.

**What it costs** (`rule:programs/memory-priority`). Nothing when the program runs: the call is a
string constant, the same as a string written in quotes. While compiling: one `String` per call site
in the checked unit's table, freed with the unit, and nothing per request. Usability: a name that
follows a rename, with no hand-written string. Simplicity: one `Core` member and no new syntax.

**The new error code** is the next free `E08xx` in `crates/nvs-diagnostics/src/code/types_e08.rs`,
beside `E0837` (`types_e08.rs:647`). Another session may take a number at the same time, so the
session reads the file just before it adds the code.

**Lanes.** One lane, and the stages run in order: stage 2 builds against stage 1's cases, and stage
3's proofs need stage 2's member. Stage 3's examples, bench and attack are disjoint files and go to
writing subagents.

## Stages

### 1. the rule says what Core\Reflect::thisMethod returns and where it compiles, and its cases are written

- [x] `docs/rules/classes/this-method-names-the-method-that-contains-it.md:1`: the rule, written the
  way `docs/agent/doc-style.md` says, from this file's standing decisions: the member, its result,
  which method an anonymous function gives, every place that does not compile, the fold and what it
  costs. Its Declined list: `__METHOD__` and `__FUNCTION__`, a qualified-name member, a home on
  `Core\Debug`, a name inside a hook. Then `bun nv rules --render` and `bun nv rules --check`.
- [x] `docs/rules/programs/relative-paths-resolve-from-their-file.md:50`: the no-magic-constants
  sentence links the new rule for the method's name. `bun nv rules --render` again.
- [x] `tests/conformance/core/reflect-this-method-names-the-method-that-contains-it.nvst:1`: one case
  that prints the name from an ordinary method, a static method, a constructor, an anonymous function
  inside a method, a method an `extend` block adds and an interface method with a body. Its expected
  output is written now and never edited to pass. It pins the rule this goal writes,
  `docs/rules/classes/this-method-names-the-method-that-contains-it.md`.
- [x] `tests/conformance/reject/reflect-this-method-outside-a-method-does-not-compile.nvst:1`: one
  case per place in the standing decisions that does not compile, and the callable form, each
  expecting the new code. The code number is a placeholder until stage 2 takes it, and stage 2 writes
  the real number in.

### 2. the checker replaces every call with the method's name, and every other place does not compile

- [x] `crates/nvs-stdlib/src/reflect.rs:429`: `thisMethod` added to `Core\Reflect`'s methods, no
  parameters, `CoreTy::Str`, `TextOrigin::Clean`, symbol `nvs_core_reflect_this_method`, and its
  reference card `THIS_METHOD_DOC` beside `FOR_CLASS_DOC` (`reflect.rs:443`). The helper throws, and
  a unit test in `reflect.rs`'s test module asserts it, as `path.rs:1830` does.
- [x] `crates/nvs-types/src/lib.rs:822`: the `Env` field for the method's name, set in `check_method`
  (`crates/nvs-types/src/check.rs:1651`) for the body and restored after it.
- [x] `crates/nvs-types/src/paths.rs:261`: `is_this` and `fold_this` get a sibling for
  `Core\Reflect::thisMethod`, in a new module `crates/nvs-types/src/this_method.rs:1` if `paths.rs`
  would mix two topics, called from `crates/nvs-types/src/expr/calls.rs:1066`. With no method it
  reports the new code.
- [x] `crates/nvs-types/src/expr_table.rs:4254`: the entry that records the name under the call's
  span, and `crates/nvs-ir/src/lower/expr.rs:384` lowers it to `ConstStr`.
- [x] `crates/nvs-diagnostics/src/code/types_e08.rs:647`: the new code with its card. The callable
  form reports it too: find where `Core\Path::thisFile(...)` is checked and do the same for this
  member. The reject case's placeholder becomes the real number.
- [x] `crates/nvs-hir/src/members.rs:2382` and `crates/nvs-diagnostics/src/code/names.rs:146`: the
  `__METHOD__`, `__FUNCTION__` and `__CLASS__` help.
- [x] `crates/nvs-ir/tests/this_method_constant.rs:1`: `this_method_lowers_to_a_string_constant`,
  shaped like `crates/nvs-ir/tests/path_constants.rs:64`: a method and an anonymous function in it,
  each call a `ConstStr` and no call instruction. Run it once by name.
- [x] The two `.nvst` cases from stage 1 run once each, by the check's command, and pass.

### 3. the feature proofs, the help and the website for Core\Reflect::thisMethod

**Split:** the three examples, the bench and the attack go to writing subagents, one each or one for
the three examples, after `bun nv proofs --id 'Core\Reflect::thisMethod'` has printed their paths.
They share no file, so they run side by side, and none of them builds.

- [ ] `docs/examples/core/Reflect/thisMethod/about.md:1`: what the member returns, the anonymous
  function case, the places it does not compile, and the qualified form with `self::class`. Held to
  AGENTS.md § *Text an end user reads*.
- [ ] Three examples under `docs/examples/core/Reflect/thisMethod/`, each with its `.out`: a log line
  that names its method; an anonymous function that gives its enclosing method's name; the qualified
  name built with `self::class`.
- [ ] `benches/members/core/Reflect/thisMethod.nvs:1`: the call against a string literal, with its
  growth, which is flat.
- [ ] The attack under `tests/hostile/`, at the path `bun nv proofs --id` names: code tries to get the
  name of a method at run time through the callable form, and it does not compile.
- [ ] `docs/reference/tools/30-php-differences.md:86`: § *Porting a program* says what replaces
  `__FILE__`, `__DIR__`, `__CLASS__`, `__METHOD__` and `__FUNCTION__`. Then `bun nv site --stamp` on
  the page.
- [ ] `website/src/data/changes.json:1`: one entry, kind `new`, `Core\Reflect::thisMethod`.
- [ ] `bun nv proofs --owed --goal this-method` names nothing, and `bun nv proofs --comments` passes
  on every `.nvs` and `about.md` this stage wrote.

### 4. the goal is verified once, and every failure is fixed

- [ ] The newcomer review ([prose.md](../agent/prose.md) § *A newcomer reads it*) of every page,
  `about.md`, help card and diagnostic this goal wrote, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. `Core\Reflect::thisMethod` is a `Core` member
(`crates/nvs-stdlib/src/reflect.rs`, its card `THIS_METHOD_DOC`, its symbol registered in the
module's `address` table and asserted to throw by `this_method_throws_when_it_is_called`). The
fold is `crates/nvs-types/src/this_method.rs`, reached from `infer_static_call` in
`crates/nvs-types/src/expr/calls.rs` before the method-reference branch. `Env::this_method` is set
in `check_method` and put back at both exits. The table is `ExprTypeTable::this_method`
(`rare_facts.this_methods`), lowered to `ConstStr` in `crates/nvs-ir/src/lower/expr.rs`. The new
code is `E1026` in `crates/nvs-diagnostics/src/code/types_e10.rs`: `E08xx` is full.

Two things the stage text did not say:

- The callable form is `Core\Reflect::thisMethod` with no `()`. Novis writes a static method
  reference that way, and `(...)` is the parse error `E0136`. The reject case and the rule now use
  the reference.
- A constant's value, a property's default value and an attribute argument are never checked as
  expressions. `this_method::refuse_written` is called at each (`check.rs`'s `Const` arm,
  `defaults::eval_property_default`, `attributes::check_value`) and reports `E1026` in place of
  `E0472` and `E0725`, for a call written as the whole value.

The rule's record is `shipped`. Build, clippy, `rules --check`, both new Rust tests and the whole
conformance suite (4464 cases, via the `names-the-method` check's command) are green. The nightly
reds are still run `49004866603` at `a786f45b5d`, from before this goal. No test is expected to go
red; a test that lists every `Core` member or code may need the new row, and `bun nv close` names it.

### Next

Stage 3, per its **Split:** line. Run `bun nv proofs --id 'Core\Reflect::thisMethod'` first for the
paths. `about.md` at `docs/examples/core/Reflect/thisMethod/about.md:1` is the session's own; the three
examples, the bench (`benches/members/core/Reflect/thisMethod.nvs:1`, model
`benches/members/core/Reflect/forClass.nvs`) and the attack go to writing subagents. The attack uses
`Core\Reflect::thisMethod` with no `()`, never `(...)`. Then
`docs/reference/tools/30-php-differences.md:86`, `website/src/data/changes.json:1` and the help card's
wording in `crates/nvs-stdlib/src/reflect.rs` (`THIS_METHOD_DOC`) and `E1026`'s card, both reread
for the newcomer review.

### Backlog
