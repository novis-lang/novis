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

**The functions of a test double are written in the call.** Each field answers its method with no check at run time, and
only the type of a literal has exactly the fields of the value. It costs a program the way to build the answers in a variable
or a helper. No published program did that. A check of each result at run time would need the method's type in the descriptor.

**A write by name to a field of an anonymous object refuses every function and every generator.** One in an `extend` block has
one class for every type variable, so an equal class proves nothing. It also refuses some correct writes, which a typed
variable can do. It costs one `bool` per class.

**A handler's parameter for outside text is written `tainted string`, and plain `string` is E0752.** Three ways were open.
Treating the written `string` as `tainted` would make a declared type false. A warning would leave the hole. The refusal
breaks many correct programs, and each fix is one word, so security wins over it. It costs nothing at run time.

**A menu takes `secret` choices only with `labels`.** The labels are what it prints then, so choosing between keys stays
possible. The bag is read as it is written in the call.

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

Stage 1 is done. Stage 2 is open, and no confirmed hole is open. Six rows by folder are `unexamined`.

- Fixed: a class that delegates with `by` lost `secret` and `tainted`. `check_delegate_field`
  (`crates/nvs-types/src/conformance.rs`) compares the type arguments of the clause with the property's (E0720).
  `Delegation::returns_secret` puts a forwarded method on the class's `secret_returns`. A class of `secret` values that also
  implements an interface which extends `Iterator` with no type is E1035 (`secret_behind_no_type`). The cases are
  `tests/conformance/core/a-delegated-method-that-returns-a-secret-throws-through-mixed.nvst` and
  `tests/conformance/reject/a-delegate-and-an-untyped-interface-keep-the-type-arguments-of-an-iteration.nvst`.
  - An `Iterable<int>` over an `Iterable<string>` printed an address as a number. The reverse, a number read as a `string`,
    was not run. The vector, 9.1, scores only what was run. With a proven crash or read it is 9.2 (`VA:H`).

- Fixed: `is null` was `false` for every `?class<T>` that is `null`. The test was wrong and the value right
  (`TestShape::Tag(Ty::Null)`, `crates/nvs-ir/src/lower/expr.rs`). It has no `changes.json` entry yet.

- The earlier fix 4db6fc5259 makes `$object as Iterable<mixed>` accept a `Core` collection, as `is` already did. It has no
  `changes.json` entry yet: the check needs an example that shows it.
- Settled: a generator of `Iterator<secret string>` does not become an `object`, a `mixed` or an `iterable` (E0401).
- Checked: the build, clippy, and the programs of the new and changed cases on the debug binary. `bun nv try` runs the release
  binary of December 24, which printed the secrets. No Rust test ran.

The three red jobs of the nightly run 51765271013 ran on 7d05d59a4c. Their fixes, dc97f8bab8 and db6e557a43, are on
`main` and not pushed, so the sweep names these jobs until a push.

### Next

- [ ] `crates/nvs-types/src/program.rs:515`, `Filters::keeps`: it asks for the interface and not for type arguments. Run
  `Program::classes<Iterator<int>>` and the filter that names an interface, with a class that is an `Iterator<string>`. The other
  callers of `implements_interface` were listed, and only `class_is_a` (`crates/nvs-types/src/expr/operators.rs`) was read. It
  compares the arguments.
- [ ] `website/src/data/changes.json:1`: the entry for `is null` on a `?class<T>`, once the feature that owns `class<T>` is found.
- [ ] `crates/nvs-runtime/src/callable.rs:201`, `call_callable`: **the search for other paths that drop type arguments.** A reader
  found call-site type arguments, attributes, derived decoders, `foreach`, destructuring, constants and
  `Serialize::decode` safe by reading. Not read: `yield`, `inout` write-back, the binding of a route, a command and a queue
  worker. Not run: `Program::classes<Iterator<int>>`. Correct programs that throw now, and that a later slice may allow:
  - A double whose method takes an `Iterator<int>`: `answered` (`crates/nvs-stdlib/src/test.rs:6906`) calls with
    `TypeArguments::Unknown`. The compiler now compares each answer, but a call through `mixed` reaches the same row, and
    the rows of a double have no `param_checks`. Read in the code, not run.
  - `Core\Arr::sort($sets, {by: fn(Core\ObjectSet<Tag> $s): int => ...})`, also `comparator` and the `by` of the other
    members. `check_callable_option` (`crates/nvs-types/src/expr/args.rs:1432`) does not compare the function with `T`. Once it
    does, the calls with `Unknown` in `crates/nvs-stdlib/src/arr.rs` can say `Proven`.
  - `$typed(...$maps)` and `$typed->call($this, $map)`, which take the checked path also for a written signature
    (`crates/nvs-ir/src/lower/call.rs:1048` and `:1305`). Read in the code, not run.
- [ ] `data/security-claims.json:1`: the rows by folder that are still `unexamined`. Open each test before its row names it.
  A reader named these tests, and the session did not open the ones without a mark `(read)`:
  - the compiler's rewrites: `crates/nvs-codegen/tests/qualifiers_at_run_time.rs` (read) and the plain-binds tests at
    `crates/nvs-ir/src/lower/tests.rs:5439`. No test: the bits after a round trip through the unit cache
    (`crates/nvs-ir/src/stored.rs:305`; `crates/nvs-codegen/tests/load_view.rs:61` compares the classes but has no
    `secret` in its program) and a shape a decoder builds (`crates/nvs-ir/src/lower/mod.rs:6912`).
  - `serialize.rs`: `tests/conformance/reject/a-secret-value-cannot-cross-the-graph-copy.nvst` (read),
    `tests/conformance/core/serialize-encode-is-tainted-bytes-when-its-value-carries-outside-text.nvst` and
    `tests/conformance/reject/serialize-decode-refuses-a-tainted-operand.nvst`.
  - `out.rs`: `tests/conformance/reject/every-sink-a-marked-value-can-reach-refuses-it.nvst` (read) and
    `tests/conformance/reject/echo-refuses-a-secret.nvst`. No test for each member: `sendText`, `sendHtml`, `sendBytes`,
    `Socket::send`, `Cli::write`, `Sse::send`. The sweep at `crates/nvs-types/tests/sinks.rs:218` could take the `Neutral` and
    `mixed` parameters too.
  - `reflect.rs`: `tests/conformance/core/reflect-a-secret-constants-value-is-refused-at-every-site.nvst` (read) and
    `tests/conformance/core/reflect-a-constant-with-a-secret-in-its-type-is-refused.nvst` (read) for constants. For a value and
    a called member: `a_reflective_read_or_call_never_returns_a_secret_as_plain_text`
    (`crates/nvs-codegen/tests/qualifiers_at_run_time.rs:83`, read). **This row can close.** Write the three guards.
  - The two tests of `serialize.rs` above and `echo-refuses-a-secret.nvst` were read since, and they fit.
- [ ] `data/security-claims.json:35`: the rows of `json.rs` and `quals.rs`. Guards of `quals.rs`:
  `tests/conformance/reject/a-key-out-of-mixed-cannot-enter-an-array-whose-keys-read-back-plain.nvst`,
  `tests/conformance/reject/a-method-reference-to-an-encoder-gives-tainted-text.nvst` and
  `tests/conformance/reject/an-extend-block-keeps-the-marks-of-its-type-arguments.nvst`. The two holes that held this row
  back are fixed. `a_tainted_operand_gives_a_tainted_result_in_every_form`
  (`crates/nvs-types/tests/taint_every_form.rs:519`) covers `match`, `yield` and `catch` for `tainted`, and
  `a_throwable_message_is_tainted_and_a_new_error_takes_one` covers a message. For `json.rs`, these were read and fit:
  `tests/conformance/reject/json-encode-refuses-a-secret.nvst`,
  `tests/conformance/core/a-json-derive-decodes-a-secret-property-and-refuses-to-encode-it-at-run-time.nvst` and
  `tests/conformance/core/json-encode-each-throws-for-a-secret-value.nvst`. For its decoded input a reader named
  `tests/conformance/reject/mixed-text-into-a-plain-type-is-refused.nvst` and
  `tests/conformance/reject/json-decode-as-a-tainted-document-needs-tainted-properties.nvst`. Both were read since, and they
  fit. No test: `decodeEach<mixed>`. A probe with its element `as string` in a plain `string` got E0401. The row of
  `quals.rs` also takes the new case of `### State`, and waits for the open hole.
- [ ] `crates/nvs-types/src/expr/quals.rs:2318`, `reject_secret_at_added_member`: its arm for a block on a generic interface, such as
  `extend Iterator as Walks` with a class that implements `Iterable<secret string>`, has no case. The snippets for it did not compile.
- [ ] `docs/examples/lang/types/qualifiers-tainted-and-secret/about.md:1`: the page now names `array<tainted string, int>`, and
  no example shows it yet.

These may be red in the full gate:

- A Rust test that reads the text of E0720 for a generic interface, the cards of E0720 or E1035, or the stored form of
  `Delegation`, which has one more field. The website stamps of `lang:classes/interfaces`, whose pages do not name the
  new limit.
- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/objects.rs` that counts the instructions of a test for
  `Iterable<mixed>`, or one that reads `to \`Iterable\`` in the message of a failed `as`, which has `Iterable<mixed>` now.
- `bun nv site --check changes`: the entry about `Core\Arr::values` names two features whose behaviour did not move.
- The website stamps of `lang:iteration/the-two-interfaces` and `lang:iteration/core-collections-are-iterable`, whose `about.md`
  pages do not name the new behaviour.

- A test, an example or an attack with a route or a command whose program is inside a string, in a form the search of the text did not
  match. The unit tests of `crates/nvs-stdlib/src/command.rs` were changed and did not run. The examples and attacks of
  `Core\Test::run`, `Core\Test\PushedJob::tag` and `Core\Router\Match::parameter`, and the benches that changed, compile and did
  not run in their own mode.
- The proofs and website stamps of `Core\Command`, `Core\Router`, `Core\Router\Match`, `Core\Test::run`,
  `lang:classes/parses` and the two attribute pages of routes and commands. `website/src/data/core.json` and
  `website/public/llms-full.txt` were not written again.
- A Rust test that compares the type of a `Core` parameter `array<T>`, which has the any-key mark now, or one with an `extend`
  block that writes a `tainted` key into an `array<V>`. The website stamps of `Core\Arr::values` and `lang:classes/extend-blocks`,
  whose `about.md` does not name the new limit.
- A test that reads the recorded `Referer`, `Location` or a header with a credential's name, a program that gives `secret`
  choices to a menu, and a test of the stored form of `ExprTypeTable`, which has one more set.

- `secret_form_spans_names_each_value_a_secret_property_takes` (`crates/nvs-stdlib/src/json.rs`), the tests of
  `crates/nvs-server/src/spooled.rs` and `a_spool_request_line_` in `serve.rs`, and a test that counts the size of `Head`.
- The proofs and website stamps of `Core\Request::queryParametersAs`, the page of `[debug] store` and the page of the debug viewer.
- A case, an example or a Rust test that writes a function, a generator or a `Core` collection to a field of an anonymous
  object through `object` or `mixed`, such as the unit tests of `write_erased_property` in `crates/nvs-runtime/src/object.rs`.
  No search for them was made.
- `crates/nvs-types/tests/testing.rs`, whose doubles all take a literal, and a test that reads the card of E0828.
- The proofs of `Core\Test::double`, `Core\Test::partial` and `lang:types/callable-classes-object-shapes`, and the website
  stamps of the two changed `about.md` pages.
- A Rust test that writes a `mixed` key, calls `Core\Arr::groupCounts` with `by` over tainted elements, or reads the text of
  E0434's card. `crates/nvs-types/tests/qualifiers_hold.rs:559` and `:774` use `groupCounts`. The proofs of
  `lang:types/mixed`, `lang:types/array-t`, `Core\Arr::groupCounts` and `Core\Html::attributes` were not stamped again.
- A case, an example, an attack or a Rust test that gives an object to a property or a parameter with type arguments by
  name, by `Core\Reflect`, through a bare `callable` or in a decode. `bun nv site --check stale` and the hash of
  `Core\Reflect\ClassInfo::call` in the proofs were not run.
- A case, an example or a Rust test that uses `is` or `as` with `Iterator<T>`, `Iterable<T>`, their keyed pair or a `Core`
  collection in a form the search by line did not match, such as a type on its own line. The changed test in
  `crates/nvs-codegen/tests/objects.rs` compiled and did not run.
- A page or stamp that reads the cards of E1034 and E1035, `docs/examples/lang/iteration/generators/details.md` or its copy in
  `docs/reference/lang/60-iteration.md`, which was not written again.
- A case or a Rust test that puts a function with a `secret` result into a `callable`, that gives `Core\Arr::groupCounts` a
  bare `callable`, that uses `as` with a written signature, or that tests a `secret mixed` for `object`, `iterable` or
  `callable`. `crates/nvs-types/tests/classes.rs:1462` and `:1499` read `E0711`. The text of the cards of E0711 and E0894
  changed too.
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

- `nvs check` panicked at `crates/nvs-ir/src/copies.rs:246` for some programs when a script wrote many programs, one after
  another, to the same path. One of them ran alone with no panic. The cause is not known. A stored fact of the older text
  is a guess, and stage 3 reads the compile records.
- The debug record has the inbound frames of a socket in development. Reported by a reader, not run.

- The compiler panics at `crates/nvs-ir/src/lower/convert.rs:401` and `:416` on `$o as K|null` and on
  `$f as (callable(): string)|null`, the written unions. `as ?K` is a diagnostic. No program with it runs.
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
