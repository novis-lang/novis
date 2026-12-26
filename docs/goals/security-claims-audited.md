---
looper: 1
title: "every security claim has a list of the paths that could break it, each with a guard"
summary: "Reached when each claim in SECURITY.md has its surface listed from the source of truth, every path on it names a test or a check that goes red when the claim breaks, every uncovered path got one, and every confirmed finding is fixed and has its CVSS 4.0 vector."
context: [SECURITY.md, docs/rules/security/a-security-fix-carries-a-cvss-4-0-vector.md]
stages:
  - id: 1
    title: "a register has each claim's paths, and a check reads it"
    status: done
    context: [tools/nv/cmd/lints.ts]
  - id: 2
    title: "no tainted or secret value reaches a place that must refuse it"
    status: open
    context: [docs/rules/security/sink-predicate.md, docs/rules/security/secret-sinks-refuse.md, docs/rules/security/unclassified-parameter-refuses-tainted.md]
  - id: 3
    title: "no request, isolate or reload reaches another one's data"
    status: open
    context: [docs/rules/security/isolate-shares-nothing.md, docs/rules/config/a-request-keeps-the-unit-it-resolved.md]
  - id: 4
    title: "no code passes its capabilities, its sandbox or a closed door"
    status: open
    context: [docs/rules/security/capability-declaration-is-one-table.md, docs/rules/security/closed-doors.md, docs/rules/packaging/an-extension-is-a-sandboxed-wasm-component.md]
  - id: 5
    title: "every unsafe block of the runtime states what it needs, and each caller gives it"
    status: open
    context: [crates/nvs-runtime/src/object.rs]
  - id: 6
    title: "every unsafe block of the other crates states what it needs, and each caller gives it"
    status: open
    context: [crates/nvs-stdlib/src/json.rs, crates/nvs-stdlib/src/reflect.rs]
  - id: 7
    title: "no request takes down the process or passes its limits"
    status: open
    context: [docs/rules/errors/escalation-ladder.md]
  - id: 8
    title: "every protocol and platform default is the safe one"
    status: open
    context: [docs/rules/http-server/an-unsafe-or-unbounded-default-is-a-defect.md]
  - id: 9
    title: "a build, a release and a package contain only their sources"
    status: open
    context: [.github/workflows/release.yml]
  - id: 10
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: register
    stage: 1
    name: "every claim of SECURITY.md has rows, and every row's guard exists"
    run: [bun, nv, security-claims, --check]
    timeout: 300
  - id: covered
    stage: 9
    name: "no path of any claim is unexamined or without a guard"
    run: [bun, nv, security-claims, --check, --complete]
    timeout: 300
  - id: close
    stage: 10
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, security-claims-audited]
    timeout: 900
---

# every security claim has a list of the paths that could break it, each with a guard

## Why

Earlier reviews read what had changed since a release and found real holes. Their reports say what was found.
Nothing says which paths were examined, so no review can tell what is left, and the next one reads the same
code again.

[SECURITY.md](../../SECURITY.md) § *What counts as a vulnerability* makes eight claims. This goal takes one at
a time. It lists every path that could break the claim, from the table the code itself reads. It then gives
each path a guard: a test or a check that goes red when the claim breaks.

The four goals before this one build the searches. A path that one of them covers names that search as its
guard, so this goal reads what no search can judge.

## Standing decisions

**A security hole is fixed in the open.** Novis is Pre-Alpha, and the user decided that a public fix is no
problem, also where a client can reach the hole. So every hole this goal finds is fixed like a bug, and the
private handling in [user-report.md](../agent/user-report.md) § *A security item* does not apply to it.

- The session that confirms a hole fixes its cause before it takes another item. The fix, its test and the
  register's row are one commit.
- The fix has a `website/src/data/changes.json` entry with `security: true` and its CVSS 4.0 vector
  (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). The user publishes the advisory from it.
- A hole whose fix does not fit the session is the first item of `### Next`, and its row stays `unexamined`.
  So the check `covered` is red while one is open.
- No hole waits for the user, and nobody asks a decision about its disclosure.

**A failing test is the proof.** A finding is confirmed by the smallest test that shows the claim broken, on a
server and data of the test's own. No session writes anything that does more with it. A finding nobody
reproduced is a question in `### Backlog`, and it is never called a hole.

**A session that is stopped says so.** Where a model refuses an item or a safeguard stops it, the session does
not ask again in other words. It writes the item and the stop into `### Backlog`, goes on, and the user
decides who does the item.

**One reads, another doubts.** A `reader` subagent lists a claim's suspect paths. A second `reader` gets each
path with the claim and without the first one's reasons, and looks for what makes it safe. The session
reads every path on which the two differ, and writes the test.

**Every cause is searched for once more.** A confirmed finding is described as a pattern, and an `Explore`
subagent searches the tree for it before the fix is written.

**The register is data.** `data/security-claims.json` has one row per path: the claim, the path in a few words,
its `file:line` or table, its state and its guard. A state is `unexamined` or `guarded`. The guard is a test's
name, a conformance case, a fuzz target or a `bun nv` check. `bun nv security-claims --check` fails on a claim
with no row and on a guard that does not exist. `--complete` also fails on an `unexamined` row.

**A path is a row of a table the code reads, where there is one.** The check then compares the two, so a new
sink, capability or sandbox import with no row fails. Where no table exists, the row names the folder.

**The registry's four tables are compared by a Rust test.** Macros and functions build many members of the
registry, so a parser of its text would miss some and pass. `crates/nvs-stdlib/tests/security_claims.rs` reads
the registry itself. `bun nv security-claims --check` reads every other table from text, so CI's `lint` job needs
no built `nvs`. The row forms are in `rule:security/a-claim-lists-its-paths`.

**`unsafe` is read by function and not by block.** There are about 2,700 uses. A row is one file. It is
`guarded` when each of its blocks has a `SAFETY` reason that names what the caller gives, each caller was
read, and a search of the earlier goals or Miri runs the file.

**A `tainted` attribute name is refused where it is written, and not in a map variable.** The type of an array
does not say whether its keys are `tainted`, and refusing every such map would refuse the common one with a
visitor's `href`. `rule:core-classes/html-attributes` states the bound and the declined ways.

**Applications on one shared store share its keys.** An application's name is an absolute path. In the key it would
split one login limit per install path and start it again at each release. `rule:core-api/two-cache-tiers` says it, and
the pages of `put` and `consume` tell the program to start its keys with its own name.

**An extension that is a source returns no `Core\Uri`.** It is the one class that crosses and gives free text back as
plain. `rule:security/extension-declares-sink-or-source` has the reason and the declined way.

**A `mixed` parameter of `Core` refuses a `secret` value by default.** A list names the classes that take one, so a new
member fails closed. `Core\Str::format` does not return a `secret string` instead, because `.` already does that.
`rule:security/secret-sinks-refuse` has the reason.

**An array says that its keys come from outside: `array<tainted string, T>`.** The type of an `array<int>` had no place for
it, and a visitor's key became plain text. It is an error and no run-time check, because a check would make `is array<int>`
false for a map. It costs a second key type to learn, and nothing at run time. Six published programs needed it.

**A decoded array keeps the plain type `array<T>`.** A decoder takes only a list there, so asking
`array<tainted string, T>` of a class would refuse correct programs for keys no document can reach.
`rule:security/taint-propagation` has the reason.

**A callable whose result contains a `secret` becomes no bare `callable` and no `mixed`.** The checker knows the
signature of each anonymous function and method reference, so the refusal is a compile error and costs nothing at run time. A
throw at the call would miss `Core\Task::all`, which calls the callable itself. It costs a program the full type,
`callable(): secret string`. A `Core` parameter declared `callable` still takes one, because `Core\Arr::sort` may compare by
a secret.

**`as` to a written signature compiles only where an assignment does.** A callable has no signature at run time, so `as` could
only trust the text. A test such as `$f is callable(): string` is the checked way.

**Lanes.** Stage 1 comes first. Stages 2 to 9 share only the register, and run in order.

**The split in stages 2 to 9.** Two `reader` subagents per part of the surface, as above, on their own model.
The session keeps the judgment, the tests and the register.

## Stages

### 1. a register has each claim's paths, and a check reads it

- [x] `tools/nv/cmd/security-claims.ts:1`: the check, with its test `tools/nv/test/security-claims.test.ts:1` over
  fixed data. The claims are the bullets of `SECURITY.md:65`.
- [x] `data/security-claims.json:1`: the rows of every table named in stages 2 to 9, each `unexamined`.
- [x] `tools/nv/cmd/verify.ts:1133`, `tools/nv/cmd/ci.ts:337` and the `lint` job of
  `.github/workflows/ci.yml:1258` run `--check`.
- [x] A rule fragment, `docs/rules/security/a-claim-lists-its-paths.md:1`, says what the register is and that a new
  path owes a row.

### 2. no tainted or secret value reaches a place that must refuse it

- [ ] The qualifier of every parameter in the registry (`crates/nvs-stdlib/src/registry.rs:185`). Each `Neutral` one
  is read: does its value reach output, a path, a query, a command, a log or a template?
- [ ] Every result that depends on a tainted argument is tainted, through arrays, objects, callbacks, generators,
  `match`, exceptions, reflection, serialization and the compiler's own rewrites.
- [ ] Every way to print, log, dump, throw, store, compare or encode a `secret` value, the test report and the debug
  viewer's records included.
- [ ] Every function that makes a value clean checks what its name says, for the place it is used in.

### 3. no request, isolate or reload reaches another one's data

- [ ] Each `core` and `process` row of `data/shared-state.json`, which `requests-stay-apart` writes: its key can
  never be equal for two users or two programs.
- [ ] Sessions, the cache, the database and HTTP pools, queues, schedules, topics and channels: who may read an entry,
  and what a client can choose of its key.
- [ ] The compile records and the artifact cache: everything a stored fact depends on is in its key
  (`crates/nvs-types/src/below.rs:1`).
- [ ] Bytes a store gives back that become values or code. Session values and the shared cache tier decode with no
  MAC (`crates/nvs-runtime/src/graph.rs:1172`), so whoever writes the store can plant a well-typed object of
  any class the program declares. The artifact cache trusts an unkeyed BLAKE3 sum. Each is safe only while
  nobody else can write the store or the data folder. So the check of
  `rule:config/ownership-is-the-trust-boundary` is read in its code, and a test shows that a data folder another
  user can write is refused before any session, cache entry or artifact is read from it. A plain cache value or
  session value that a seal would close for a small cost is a finding.
- [ ] The debug viewer and the reload endpoint: who may connect, and what they may ask.

### 4. no code passes its capabilities, its sandbox or a closed door

- [ ] Each row of `CAPABILITIES` (`crates/nvs-stdlib/src/registry.rs:2172`), and each member with no row that reaches
  a file, the network, a process or the environment.
- [ ] Paths: links, `..`, case, short names and device names on Windows, and a file changed between its check and its
  use (`crates/nvs-runtime/src/beneath.rs:1`).
- [ ] Network: the checked address is the one that is connected, over redirects, proxies and every client
  (`rule:http-server/allow-url-pins-the-address`).
- [ ] Each import an extension gets, and its limits (`crates/nvs-ext/tests/load.rs:1`).
- [ ] Each of the closed doors has a test that tries it (`crates/nvs-stdlib/tests/capability.rs:507`).

### 5. every unsafe block of the runtime states what it needs, and each caller gives it

- [ ] `crates/nvs-runtime/src/object.rs:1` and `crates/nvs-runtime/src/revoke.rs:1`.
- [ ] `crates/nvs-runtime/src/string.rs:1`, `crates/nvs-runtime/src/array.rs:1` and
  `crates/nvs-runtime/src/value.rs:1`.
- [ ] `crates/nvs-runtime/src/alloc.rs:1`, `crates/nvs-runtime/src/throwable.rs:1`,
  `crates/nvs-runtime/src/helpers.rs:1` and `crates/nvs-runtime/src/dispatch.rs:1`.
- [ ] The other files of the crate. An `Explore` subagent lists them with their counts first.
- [ ] Each `Send` and `Sync` written by hand has a reason that holds for every field.

### 6. every unsafe block of the other crates states what it needs, and each caller gives it

- [ ] `crates/nvs-stdlib/src/json.rs:1`, `crates/nvs-stdlib/src/reflect.rs:1` and `crates/nvs-stdlib/src/arr.rs:1`.
- [ ] The other files of `nvs-stdlib`. An `Explore` subagent lists them with their counts first.
- [ ] `crates/nvs-codegen/src/lib.rs:1` and `crates/nvs-ext/src/lib.rs:1`: no byte runs as code before the whole
  file is verified, and no page is writable and executable at once.
- [ ] `crates/nvs-host/src/stack.rs:1`, `crates/nvs-host/src/scheduler.rs:1`, `nvs-config` and `nvs-cli`.
- [ ] `crates/nvs-ir/src/ir.rs:3535`: what each `Helper` is listed to do is what it does: whether it runs a program's
  code, throws, waits or keeps an argument. A test compares the list with a run where that is possible.

### 7. no request takes down the process or passes its limits

- [ ] Each limit in `crates/nvs-config/src/defaults.rs:534`: every loop and allocation of a `Core` member that grows
  with its input is counted.
- [ ] Each `panic`, `unwrap`, index and recursion on input of a request or a program, outside the parts that contain a
  panic.
- [ ] Work that grows faster than its input: hashing, regular expressions, sorting, decompression, templates and the
  compiler itself.
- [ ] What a client can keep with no login: connections, streams, uploads, sessions and waiting requests.

### 8. every protocol and platform default is the safe one

- [ ] Request heads and bodies: a proxy in front and this server never disagree on where a request ends
  (`crates/nvs-server/src/heads.rs:1`).
- [ ] Cookies, sessions, CSRF, CORS, redirects and the response headers of `crates/nvs-server/src/secure.rs:1`.
- [ ] TLS and SSH: versions, names, host keys and every setting that relaxes a check.
- [ ] `Core\Jwt`, passkeys, passwords, signatures and random values: the algorithm, the comparison's time and the
  source of randomness.
- [ ] `Core\Process`: arguments on Windows, inherited handles and the environment.
- [ ] Mail and HTTP headers, and log lines: no value adds a line or a header.

### 9. a build, a release and a package contain only their sources

- [ ] `.github/workflows/release.yml:1`, `build.yml`, `image.yml` and `release-promote.yml`: permissions, pinned
  actions, secrets a pull request can read, and caches a pull request can write.
- [ ] The registry client: signatures, the log's proofs, an older index, and a name that looks like another one.
- [ ] `nvs` updates, install scripts, the container image and the editor extension.
- [ ] `vendor/:1`: each patched crate differs from its release by the named patch only.
- [ ] `bun nv security-claims --check --complete` is green.
- [ ] `SECURITY.md:128`, § *How the claims are checked*, names the register and the searches.
- [ ] Each fix that changes a feature has its `website/src/data/changes.json` entry, with `security: true` and its
  vector where it is a security fix.

### 10. the goal is verified once, and every failure is fixed

- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 1 is done. Stage 2 is open. Every parameter row of the register is `guarded`. **Six leaks of a mark are confirmed and
not fixed, and one of them also breaks memory safety.** Each was seen in the output of a small program on the debug build. They
are the first items of `### Next`. The last session read the code of the callable leaks, found the one of `secret mixed`, and settled the
design of the fix (§ *Standing decisions*). It changed no code, no test and no row of the register.

The holes found before are fixed, each with a case and an entry in `changes.json`. The last two came from the suspects of
`calls.rs`:

- A method reference to `Core\Json::encode` or `Core\Serialize::encode` gave a visitor's text as a plain `string`. Its type is
  now `callable(mixed): tainted string` (`reference_gives_outside_text`, `crates/nvs-types/src/expr/quals.rs`).
- An `extend` block on a generic `Core` class gave text out of a `V` as a plain `string` and could print a `secret` one. Text out of a
  type variable is now `tainted` (`carries_unchecked`), and an added member refuses a `secret` type argument with `E0895`
  (`reject_secret_at_added_member` and `reject_secret_at_added_static`).

The other suspects are no holes, by programs that ran. The encoder reference, `Core\Sse`'s `send` and `Core\Reflect`'s `call` and `set`
refuse a `secret`. An object with a `secret` property given to an encoder reference throws at run time.

Checked: the build, clippy, the two new cases, the checks of the register, the rules and the changelog, and `nvs check` over the
7,679 published programs. It reported a type or mark error in 18, and by their names each is written to show an error. They were
not compared with a run before the change. The older conformance cases and the Rust tests did not run.

The debugger shows no secret any more, but the result of a method that returns `secret mixed` has no test there.

The three red jobs of the nightly run 51765271013 ran on 7d05d59a4c. Their fixes, dc97f8bab8 and db6e557a43, are on `main` and not
pushed, so the sweep names these jobs until a push. The next push shows whether both hold.

### Next

In the snippets, `V::s()` returns `secret string`, `V::t()` returns `tainted string`, and `K` is an empty class. Each fix needs its
case, its `changes.json` entry with a CVSS vector, and the search of its pattern that § *Standing decisions* asks for.

- [ ] `crates/nvs-types/src/expr/operators.rs:2478`, `reject_untestable_object_target`: **`as` to a written signature checks
  nothing, and a wrong one reads a value at the wrong type.** With `V::one()` that returns `int`,
  `callable $f = V::one; string $x = ($f as callable(): string)();` reads the number as a pointer and the process stops.
  `callable(): int` as `callable(): string` does the same, and so does a `mixed` value after `is object`. The same conversion
  drops `tainted` and `secret`. Fix, not built: accept a `Ty::CallableSig` target only where `is_assignable` does, and
  report `E0711` for the rest, with `is` in the help. `as callable` from a signature needs the same question, so that the next
  item holds there. `E0709` for `as ?callable(): string` says that the conversion cannot fail, which is wrong too
  (`nullable_conversion_is_total`, `:2243`). A search found no published program that uses the form.
  `mixed as int|(callable(): string)` is safe: a call of its result gives `mixed`. `mixed as {f: callable(): string}` throws.
- [ ] `crates/nvs-types/src/expr/quals.rs:1800`, `contains_secret`, and `crates/nvs-types/src/expr/assign.rs:548`: a call through a
  bare `callable` gives a `secret` result as plain `mixed`. `callable $f = V::s; echo $f();` prints it. So do
  `fn() => V::s()`, `$f->call(null)`, a callable that a method returns, one that returns `array<secret string>`, and
  `Core\Json::encode(Core\Task::all({a: $f}))`. Fix, not built:
  - `contains_secret` reads the `ret` of a `Ty::CallableSig`. That refuses `mixed`, and it marks a property or a method
    whose type is such a callable.
  - The arm at `:548` refuses a signature whose `ret` contains a `secret`, with a help that names the full type.
    `Core\Task::runAfterResponse` already refuses one, because it takes `callable(): mixed`.
  - A `Core` parameter or option declared `callable` still takes one: `check_arg_admitting_quals`
    (`crates/nvs-types/src/expr/args.rs:968`, whose `admitted.core` tells a `Core` row), the options at `:1333` and the
    generic path at `:2588`. `Core\Arr::sort` with `{by: fn(int $x) => V::s()}` must stay allowed. A `Core\Task::all` field
    keeps its own type and must stay allowed too.
  - Not checked: what `Core\Cli::ask`'s `validate` and `Core\Cli::select`'s `labels` print of a secret result.
    `Core\Out::capture`'s `through` throws and does not print it.
- [ ] `crates/nvs-types/src/expr/args.rs:477`, `key_values`: `Core\Arr::groupCounts($a, {by: $b})` with `$b` a bare `callable`
  gives a `tainted` or a `secret` result as a plain key. Fix, not built: a bare `callable` gives `mixed` there, so
  `check_key_marks` refuses it as it refuses a written function that returns `tainted`.
- [ ] `crates/nvs-types/src/narrow.rs:86`, a place to start and not a confirmed cause: a `secret mixed` variable loses the mark
  after `is object` and after `is callable`. `secret mixed $m = {a: V::s()}; if ($m is object) { echo $m->a; }` prints the
  secret, and `secret mixed $m = V::s; if ($m is callable) { echo $m(); }` does too. `is {a: string}` is refused with
  `E0851`, and what `is` with a `tainted` shape gives was not run. Neither `object` nor `callable` can have the mark, so
  refusing the test is the likely fix.
- [ ] `crates/nvs-types/src/expr/type_test.rs:559`, `qualified_atom`, and `:458`, `reject_unanswerable_target`: `is` with a generic class
  tests the class alone. A `mixed` that has an `Iterator<tainted string>` passes `is Iterator<string>`, and one that has a
  `Core\ObjectMap<K, tainted string>` passes `is Core\ObjectMap<K, string>`. An `object` that has a `Core\ObjectMap<K, secret string>`
  passes it too. `as` with these types was not run. Published code that may use the form is in
  `extensions/spreadsheet/nvs/Sheet.nvs`, `Template.nvs` and `Workbook.nvs`, and in four cases about `Core\ObjectMap` and `Iterable`.
- [ ] `crates/nvs-types/src/expr/assign.rs:420`: a `Core\ObjectMap<K, secret string>` becomes an `object`, also inside an
  `array<object>`, and `Core\Debug::dump` and `Core\Log::write` then print the value. The `Ty::Class` arm returns `true`, and the
  `Ty::Shape` arm beside it asks `contains_secret`. Suggested fix, not built: ask it for a class with type arguments too.
  `callable(): object` also takes a function that returns such a map. An array literal at `array<object>` is refused with `E0824`.
- [ ] `data/security-claims.json:1`: the rows by folder that are still `unexamined`: the debug viewer, the compiler's
  rewrites, a throw, the log, `out.rs`, `reflect.rs`, `secret.rs`, `serialize.rs`, `taint.rs` and `test.rs`. The second reader
  found tests for most of them. Open each test before its row names it:
  `tests/conformance/reject/every-sink-a-marked-value-can-reach-refuses-it.nvst`,
  `tests/conformance/reject/log-write-refuses-a-secret-field.nvst`,
  `tests/conformance/reject/a-secret-value-cannot-cross-the-graph-copy.nvst`,
  `tests/conformance/core/test-an-assertion-refuses-a-secret-it-would-print.nvst` and
  `crates/nvs-codegen/tests/qualifiers_at_run_time.rs`. The last session read these five and found that each covers its path. It
  also read these, which fit as guards:
  - the debug viewer: `a_dump_is_one_spool_dump_line_with_no_byte_of_a_secret` (`crates/nvs-stdlib/src/debug.rs:1219`)
  - a throw: `a_secret_property_on_an_object_in_a_frame_is_redacted_in_the_uncaught_record` (`crates/nvs-runtime/src/floor.rs:758`)
  - `reflect.rs`: `tests/conformance/core/reflect-a-secret-constants-value-is-refused-at-every-site.nvst`
  - `secret.rs` and `taint.rs`: `reveal_and_the_password_helpers_are_the_only_launderers_of_secret` and
    `the_launderer_that_names_no_sink_is_one_class` (`crates/nvs-types/src/core_lib.rs:1967`)
  - `test.rs`: `tests/conformance/core/test-a-call-record-redacts-a-secret-argument.nvst` and
    `tests/conformance/core/test-a-secret-property-is-redacted-but-still-compared.nvst`

  The other parts of the debug viewer, and the compiler's rewrites, have no guard chosen.
- [ ] `data/security-claims.json:35`: the rows of `json.rs` and `quals.rs`. The key cases above,
  `tests/conformance/reject/a-method-reference-to-an-encoder-gives-tainted-text.nvst` and
  `tests/conformance/reject/an-extend-block-keeps-the-marks-of-its-type-arguments.nvst` are guards of `quals.rs`. The
  leaks above hold that row back. `a_tainted_operand_gives_a_tainted_result_in_every_form`
  (`crates/nvs-types/tests/taint_every_form.rs:519`) covers `match`, `yield` and `catch` for `tainted`, and
  `a_throwable_message_is_tainted_and_a_new_error_takes_one` covers a message. For `json.rs`, these were read and fit:
  `tests/conformance/reject/json-encode-refuses-a-secret.nvst`,
  `tests/conformance/core/a-json-derive-decodes-a-secret-property-and-refuses-to-encode-it-at-run-time.nvst` and
  `tests/conformance/core/json-encode-each-throws-for-a-secret-value.nvst`. A guard for its decoded input is not chosen.
- [ ] `crates/nvs-types/src/expr/quals.rs:2318`, `reject_secret_at_added_member`: its arm for a block on a generic interface, such as
  `extend Iterator as Walks` with a class that implements `Iterable<secret string>`, has no case. The snippets for it did not compile.
- [ ] `docs/examples/lang/types/qualifiers-tainted-and-secret/about.md:1`: the page now names `array<tainted string, int>`, and
  no example shows it yet.

These may be red in the full gate:

- After the callable fixes: a case or a Rust test that puts a function with a `secret` result into a `callable`, or that
  gives `Core\Arr::groupCounts` a bare `callable`.
- A case or a Rust test with an `extend` block on a generic `Core` class whose body gives text out of a type variable as a plain
  `string`, or one that compares the type of a method reference to an encoder, or the text of E0895's card.
- A page or test that reads `docs/examples/lang/classes/extend-blocks/about.md`, which does not name the two new limits yet.
- A case or a Rust test that converts to a shape with an array field, or tests for one, and then reads its keys as
  `string` or its array as a plain `array<T>`.
- A test that reads the reference card of `Core\Test::request`, or `website/src/data/core.json`, because the text of
  `cookies` changed.
- A Rust test in `crates/nvs-types/src/core_lib.rs`, `generics.rs`, `tests/enum_tables.rs` or `crates/nvs-lsp` that compares
  the type of a `Core` array parameter with a plain `array<T>`, or the text of E1017 or of E0401 at a tainted key.
- A conformance case or a Rust test that puts `$mixed as array<int>` into a plain `array<int>`, or reads its keys as `string`.
- A test that reads the plain text of a key from `nvs_jobs`, on a server only `bun nv db-matrix` reaches. No such read
  was found by search.
- A Rust test that compares the report of `nvs test` where a message has several lines, because each line is indented now.
- A Rust or `.nvst` test that loads an extension whose manifest requests a file or a host and returns a `Core\Uri`. None
  was found by search.
- A doc or website check over the changed examples and cards. `data/proofs`, `website/src/data/core.json` and the `unseen`
  stamps of `changes.json` were not written again for the changed members, `Core\Queue::push` included.
- A conformance case or a Rust test with a program inside it that uses a changed member in a form the searches did not
  match.
- The attacks `tests/hostile/core/Session/getSecret/01-read-secrets-that-should-not-open.nvs` and
  `tests/hostile/package/Novis-Rest-Session/01-plant-forged-tokens-in-the-session.nvs`, whose reserved keys throw now.
- `crates/nvs-stdlib/tests/taint_signatures.rs` and `crates/nvs-stdlib/tests/security_claims.rs`, not run since the
  earlier changes of this stage.
- A Rust test in `crates/nvs-types/tests/secret.rs`, `qualifiers_hold.rs`, `taint_every_form.rs` or
  `objects_and_shapes.rs` that passes a `secret` to a `Core` `mixed` parameter, widens a shape with a secret field, or
  converts an `object` or an `iterable` to a plain `string`. None of them ran.
- A Rust test that reads the slots of a dumped generator, or the text of E0791's card.

### Backlog

- The mark of two parameters is `neutral` and a `tainted` value does not compile there: `tlsMinimumVersion` of
  `Core\Db::open` and of `Core\Ldap::open`. It is stricter than the row says.
- `text()`, `inReplyTo()` and `unsubscribe()` of `Core\Test\SentMail` return a plain `string` for tainted input, inside a test
  only. Reported by a case's author, not checked again.
- The compiler panics with `undeclared local $part` (`crates/nvs-ir/src/lower/expr.rs:277`) on a `do { tainted bytes $part =
  $served->read(64, 5s); $parts[] = $part; } while (Core\Bytes::length($part) > 0);`. Reported by a case's author, not
  reproduced.
- The SMTP bytes of a mail body with a lone dot line, and hostile file content over FTP and SFTP, have no test on the wire.
- `Core\Xml\Writer::endDocument` and `Core\Cli\Text::text` return text made safe for XML or for a terminal as a plain
  `string`, so it may then go into SQL. `rule:security/launderers-are-sink-named` states that limit for paths and does not
  name these two.
- A queue worker under `nvs run` has the `[[app]]` blocks of the main script, and one under `nvs serve` those of the job's
  script (`crates/nvs-cli/src/main.rs:3396`, `crates/nvs-cli/src/worker.rs:895`). Read in the code, not run.
- Session records and mail limits have the application's path in their shared key, so a release in a new folder ends each
  session and starts each limit again (`crates/nvs-stdlib/src/session.rs:1019`). Read in the code, not run.
- Not searched for shared keys: the pools of HTTP, FTP, database and LDAP connections, the compile cache, the upload
  spool and the extensions' stores. Not searched for raw line feeds: the `.nvst` runner, the coverage and profile
  reports, LSP, DAP, and the output of `package`, `ext`, `service` and `config`.
- The help of a refused `Core\Regex::replaceWith` subject suggests `Core\Regex::quote`, which is wrong for a subject.
- The JUnit report writes U+FFFE and U+FFFF raw (`crates/nvs-cli/src/runner.rs:6133`), which XML forbids. Read in the code, not
  run.
- `Core\Queue`'s `queue` and `tag` columns have no collation (`crates/nvs-stdlib/src/queue.rs`, `schema`), so MySQL
  and SQL Server may take `A` and `a` as one queue or one tag. Read in the code, not run.
- `Core\Storage` keys differ only by case on a file system that ignores it (`crates/nvs-stdlib/src/storage.rs:426`).
- **For the full gate:** the goal `outside-bytes-are-fuzzed` closed with its own tests only too. The conformance corpus,
  the attacks and the 1,205 saved inputs of the fuzz target `spreadsheet` were not run on its last code. Its CI fixes
  db6e557a43 (Miri shards) and dc97f8bab8 (the watched edit on Linux) have run on no push.
- **For the full gate:** stage 1 changed `tools/nv` and added a `verify` step. Only the tests of the two registers
  and the step order ran, and the rest of `bun nv selftest` did not.
- **For the full gate:** the goal `requests-stay-apart` closed with its own tests only. Not run since their code
  changed: the other tests of `nvs-runtime`, `nvs-host`, `nvs-server`, `nvs-db` and `nvs-stdlib`. These may be red:
  - A test that counts the log records of a failed request, because there is one more.
  - A test that calls a second member on a cancelled context, because that member now stops at once.
  - A test that counts pool threads (`pool_size`) while a child, a lookup or a statement runs, because such a job is
    outside the bound.
- Seed 2382 of `crates/nvs-cli/tests/requests_apart.rs` got no reply within 60 seconds once on Windows. The cause is not
  known. It was green in 20 more runs.
- A connection that ends with an uncaught error under `nvs serve` writes no record. The floor in
  `crates/nvs-host/src/isolate.rs:1524` is for requests alone. `nvs run` prints the error itself
  (`crates/nvs-cli/src/peer.rs:184`), so a fix must not report it twice there.
- `Stream::write` in a task of `Core\Task::all` returns normally and the client gets no bytes
  (`crates/nvs-stdlib/src/response.rs:2528`). Its documentation says that it throws. Found by a test's author, and not
  checked again.
- Two contexts on one stack must be dropped in reverse order. The other order re-arms a word of a freed tree
  (`crates/nvs-runtime/src/ctx/mod.rs:1878`). Shipped code hands each context to a spawn or keeps it as a local, so
  nothing reaches it. That was a search and no proof.
- Two registrations on one thread must be dropped in reverse order too. The other order puts the dropped one back into
  `METER` and `SEAT` (`crates/nvs-host/src/watchdog.rs:1405`). Read in the code, not run.
- Weaker suspects of the register's readers, none reproduced:
  - `SHARES` (`crates/nvs-runtime/src/budget/gauge.rs:220`): a large request can give back the share of another.
  - `drain` (`crates/nvs-stdlib/src/mail/shared.rs:420`) sends the core's closed mail leases to the store of the
    next send. During a reload that can be the other configuration's store. The lease then ends by its own expiry.
  - `Core\Test::double` (`crates/nvs-stdlib/src/test.rs:6089`) has no check that it runs outside a server.
  - `settings_key` (`crates/nvs-stdlib/src/db/open.rs:675`) is a 64-bit hash with fixed keys, and it is the pool's
    key. Only a collision shares a connection.
  - `is_poolable` (`crates/nvs-db/src/conn.rs:487`) does not check for an open transaction. After a `BEGIN` in a
    program's SQL, the idle connection has its locks until its next use resets it.
  - `REFUSED` (`crates/nvs-host/src/scheduler.rs:1137`) stays set when the dropped body panics.
- `crates/nvs-types/src/expr/calls.rs:1881`: a `string` passed by name to a method-reference parameter skips the
  refusal a positional one gets. It is a missing diagnostic and no memory error. Read in the code, not run.
- `$this->rows = Core\Arr::append($this->rows, $row)` copies `rows` when `$row` is an array or an object, because
  the release of the argument list may run a `finally`. `$this->rows[] = $row` does not copy.
- From `outside-bytes-are-fuzzed`:
  - The image component reads a font's width ranges through `hayro-interpret` 0.9, which has no limit on them either. The
    patch of `vendor/hayro-interpret` is for 0.7. Not run. The sandbox's limits end it.
  - The image component draws a PDF page through `hayro` 0.9, which is not patched. Its page tree walk follows each reference
    once, so it does not double. Whether its forms double like those of `pdf_read` was not run. The sandbox's limits end it.
  - `precedents` (`extensions/spreadsheet/src/eval/mod.rs`) collects each formula cell once per reference before it removes the
    copies, so 4,096 references to a large column take a list of their product. Read in the code, not run.
  - No seed of `spreadsheet` is an xls file with macros. The VBA reader behind it is the one the xlsm seed reaches
    (`extensions/spreadsheet/src/read/mod.rs:860`).
  - `attempt_errors` (`crates/nvs-stdlib/src/queue.rs:1352`) reads and writes a job's whole list of errors at each failure, so
    the work grows with the square of the attempts. Reported by a survey, not run.
  - An ods cell with a repeat count is copied once per column (`extensions/spreadsheet/src/read/ods.rs:718`), so a small
    file can fill the request's memory limit. Read in the code, not run.
  - `drain_result` (`crates/nvs-db/src/mysql.rs`) and `read_message` (`crates/nvs-db/src/tds/wire.rs`) end an endless
    result or endless empty packets only at the statement's deadline. Read in the code, not run.
  - `next_message` (`crates/nvs-ldap/src/conn.rs`) keeps the inbox's capacity after a large message, perhaps also while
    the connection is pooled. `Rdn::same` (`crates/nvs-ldap/src/dn.rs`) is quadratic in the pairs of one level. Read in
    the code, not run.
  - No test holds the cost of the LDAP schema reader or of the merge of ranged attributes, which both were quadratic.
  - A server that ends its connection without a close frame, also inside a frame, gives `null` from `receive()`, like a
    normal end (`heard`, `crates/nvs-stdlib/src/http/socket.rs`). Read in the code, not run.
  - A reply with a `Content-Length` whose connection closes early ends as a normal body in `Framed`
    (`crates/nvs-stdlib/src/http/transport.rs`). Whether a caller above it checks the length was not read.
  - The event stream does not remove a byte order mark at its front, which the WHATWG format asks for, and
    `BLOCK_CEILING` counts comments from the last read (`EventScan::settle`, `crates/nvs-stdlib/src/http/stream.rs`). Read
    in the code, not run.
  - `reply` (`crates/nvs-stdlib/src/mail/smtp.rs`) accepts lines of one reply with different codes, and `250X` as a last
    line. `parse_reply` (`crates/nvs-stdlib/src/mail/oauth.rs`) takes the last of two different `Content-Length` lines.
  - `directory` (`crates/nvs-stdlib/src/zip.rs:1031`) accepts `notes/one.txt` beside `notes\one.txt`, which `extract` writes
    to one path. The extraction then throws. A name such as `a.txt:b`, a stream of a file on Windows, is not judged.
  - `zip_read` reads only an archive in `bytes`. The windows of a file or an upload are not searched.
  - `.5` read with the pattern `SSS` gives 5 ms (`crates/nvs-stdlib/src/cldr.rs:1532`), and `B` writes 23:00 as `at night`
    but reads it as morning (`crates/nvs-stdlib/src/cldr.rs:588`). Read in the code, not run.
  - `crates/nvs-stdlib/src/mail/receive/outlook/rtf.rs:1` has no seed in `mail_parse`.
  - `{"$serde_json::private::RawValue":"<JSON text>"}` reads as the JSON inside that text, because the workspace turns on
    serde_json's `raw_value`. `header_of` (`crates/nvs-stdlib/src/jwe.rs:642`) therefore takes such a header where the
    inner members are allowed. It still needs a right tag. Every reader that parses to `serde_json::Value` has the same
    behaviour. Read in the code, not run.
  - `read_subscription` (`crates/nvs-stdlib/src/webpush.rs:437`) seems to accept an endpoint with no host, such as
    `https:///x`. `send` then throws, because the HTTP client needs a host. Read in the code, not run.
  - `jwe_password_opens` (`crates/nvs-stdlib/src/fuzz/jwe.rs:121`) skips a token with an iteration count in the accepted
    range, also where a short `p2s` is refused first. No door seals a token for an `epk` the input chose.
  - `websocket_opening` (`crates/nvs-server/src/serve.rs:3756`) accepts any `Sec-WebSocket-Key`, also an empty one.
    RFC 6455 § 4.2.1 wants base64 of 16 bytes. No security effect is known. A stricter reader changes `opening` in
    `crates/nvs-fuzz-checks/src/socket_handshake.rs` too.
  - `socket_handshake` runs `Framed` outside a scheduler, so its parked wait on a core is not searched.
  - No safe method makes an object, takes a second reference to one or clones one. `NvsObj::new`
    (`crates/nvs-runtime/src/object.rs:5133`), `OwnedValue::retained`, `OwnedValue::from_raw` and `nvs_object_clone`
    are unsafe or raw. The fuzz target `runtime_objects` makes objects with `InputValues::object`, keeps each in a
    one-entry array, and copies with `copy_graph_to`. It never calls `NvsObj`'s own methods.
  - The memberships of a revocable object in a collection (`crates/nvs-runtime/src/revoke.rs:200`) are not in
    `runtime_objects`. They need a class with collection hooks.
  - The joins that read a `StrPart` have no safe method. `nvs_str_concat_parts` and `nvs_str_append_parts`
    (`crates/nvs-runtime/src/string.rs:2674`) are raw entries, and so are `nvs_str_concat` and `nvs_str_concat_n`.
    The fuzz target `runtime_strings` checks only the packing of a part and `IntPlaceholder::write`.
  - `StrWriter::push` (`crates/nvs-runtime/src/string.rs:1923`) says a refused writer writes no more. A later piece that
    fits is still written, so the string is no prefix. The request is already over then. Read in the code, not run.
  - A spread has no safe method. `nvs_array_spread` and `nvs_array_spread_owned`
    (`crates/nvs-runtime/src/array.rs:4220`) are raw entries, so the fuzz target `runtime_arrays` makes the writes a
    spread is defined as and never calls them.
  - `in_place` never passed 3 bytes in its old searches. It has the same fix as `programs`, and no search has run
    since. `bun nv fuzz in_place` runs one.
