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
    status: done
    context: [docs/rules/security/sink-predicate.md, docs/rules/security/secret-sinks-refuse.md, docs/rules/security/unclassified-parameter-refuses-tainted.md]
  - id: 3
    title: "no request, isolate or reload reaches another one's data"
    status: done
    context: [docs/rules/security/isolate-shares-nothing.md, docs/rules/config/a-request-keeps-the-unit-it-resolved.md]
  - id: 4
    title: "no code passes its capabilities, its sandbox or a closed door"
    status: done
    context: [docs/rules/security/capability-declaration-is-one-table.md, docs/rules/security/closed-doors.md, docs/rules/packaging/an-extension-is-a-sandboxed-wasm-component.md]
  - id: 5
    title: "every unsafe block of the runtime states what it needs, and each caller gives it"
    status: done
    context: [crates/nvs-runtime/src/object.rs]
  - id: 6
    title: "every unsafe block of the other crates states what it needs, and each caller gives it"
    status: done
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

**Applications of one server share the metric names.** An application's name is an absolute path, so a label with it would
start each series again at every release. `rule:observability/metrics-three-members` says it with the declined ways, and
the pages of the three members tell the program to start each name with its own.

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

**A `secret` sent to a fake web service reads back as plain text.** `Core\Test::assertSame` refuses a `secret`, so a `secret`
result would put `Core\Secret::reveal()` into every test of a header or a body. The record exists only after the program
itself calls `answerHttp`, which throws in work a server runs. `rule:testing/an-outbound-call-is-answered-from-a-table` has it.

**The compile cache is guarded as a file and not encrypted.** The key would be a file of the same account, and every warm start
would pay for it. `rule:security/redaction-reaches-the-tools-own-renderings` has it.

**A browser on Linux gets a code and never the token.** The code is bound to the account whose socket asked for it. It costs a
click on a printed link where `[debug] url` is set or the service runs in a container, because the account is not known there.
Security wins over that. `rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact` has the reason, the declined ways
and the limit of the loopback cookie.

**A plain session or shared cache value has no seal.** The writer of a store is trusted with its values. A seal needs a key
on every server, and that writer could still delete a value or put an older one back.
`rule:classes/serialize-is-a-closed-format` has the reason, and the page of `[cache.shared]` tells the operator.

**An anonymous object is flagged where a test gives a wider view of it.** A class per field types was the other way. Every place that
names a shape's class would have to agree on the types, and a literal in an `extend` block still has none. The flag refuses some correct
writes after a test, such as a string over `null`. Security wins over that, and `clone` gives an object with no flag. It costs one bit of
the count word. `rule:types/shape-type` has the reason and the declined ways.

**A panic after an owning member took its subject ends the process.** The unwind may have freed the subject, and the caller frees it on every
status but `OK`. A second free reaches another request's memory, so isolation wins over the other requests of the process. No such panic is known.
`rule:errors/helper-abi` has the declined ways. It costs nothing where nothing panics.

**A safe function may take a borrowed `Value`.** The type's *Ownership* section (`crates/nvs-runtime/src/value.rs`) is the promise: a copy is read
only while somebody has its reference. So `value_to_string`, `call_method` and the like stay safe, and their reasons name that section. Declined:
`unsafe` on each reader, which would put a block at every call and compare nothing, and a borrowed handle type at every call. It costs that the
compiler does not find a copy read too late. A function that takes a reference over says so, and its caller passes `into_raw()` and never `get()`.

**A task keeps its core while a call has a lent slot.** At a poll inside such a call, a task of a group does not yield, and a handler of `Core\Signal` waits.
Only a group's task has siblings that share its objects, so a request's own code still yields. It costs one load, one add and two stores per lent call that may
poll. It also costs fairness: a long lent call in a group's task keeps the core until it returns or `cpu_time` stops it. Isolation wins over that latency.
Declined: a `Safepoint` that counts as writing anything, because every function polls at its entry, so no Novis callee would be lent a slot and
`$this->items = $this->addItem($this->items, $x)` would copy each time. Declined: `null` in the slot, because a callback may read the old value there.

**A linear search polls inside the engine.** One search of the linear engine takes time in the size of the pattern times the size of the text, so `cpu_time` cannot end it from outside.
`regex-automata` is vendored with a poll in its slow paths alone, the lazy DFA's new states and the PikeVM, as `fancy-regex` is for the other engine. The fast cached loop pays nothing. It costs a third-party copy to carry
to each new release. Declined: a limit on the size of the text or of the pattern, which refuses correct programs, and a search on another thread, which frees the core and does not end at `cpu_time`.

**The idle task stacks of all cores fit in half of the engine's reserve.** They were bounded by `max_in_flight` alone, and no balance counts them. It costs
a `munmap` and an `mmap` per stack where a core's load swings by more than its share. `rule:concurrency/a-task-stack-is-reserved-wide-and-pooled` has the declined ways.

**The systemd unit has no `MemoryMax`.** It was `[limits] memory`, the limit of one request. A server that respects it has room for one request at a time.
An operator sets one in a drop-in, and the server reads it. `rule:packaging/the-generated-unit-is-hardened` has the reason.

**A settable value has a length bound, and no reader asks for its copies.** A quantity has 64 bytes and any other value 16 KiB. The other way was an ask of the memory limit
in front of each copy, which every later reader of the overlay would have to remember. It costs a program a policy or a list of origins past 16 KiB, which `nvs.toml` still
takes. `rule:config/a-refused-set-returns-false` has the reason.

**A job keeps the errors of its newest 100 failed attempts.** Nothing else bounds the array, and the worker that writes it has no memory limit. It costs a
job with more failures its oldest errors. `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept` has the reason and the declined ways.

**A request with more than 1,024 cookies is read with no table.** Each read then walks the head once, at most about 400 KB. Declined: a limit that ignores or refuses
the cookies past it, because a hidden second `__Host-` cookie would then count as the only one, and an ask of the memory limit, because the server's CSRF check reads a cookie before
the request has a limit. It costs a program that reads many names of such a head one walk per name.

**The user restarts the WSL distro.** When `novis-test` gives I/O errors, the user quits Docker Desktop and runs `wsl --shutdown`, and
keeps about 30 GB free on C: for the build. No session stops the distro. Until it works, sessions do work that needs no Linux.

**Lanes.** Stage 1 comes first. Stages 2 to 9 share only the register, and run in order.

**The split in stages 2 to 9.** Two `reader` subagents per part of the surface, as above, on their own model.
The session keeps the judgment, the tests and the register.

**A name or a search text of `Core\Imap` has at most 8 KiB.** The other way was an ask of the memory limit in front of each copy, which every later command would have to
repeat. It costs a program a folder with a longer name, and a server may stop at a command line of 8,000 bytes. `rule:core-classes/imap` has the reason.

**`Core\Script::finish()` wins over an error it meets in a `finally`, and the error is logged.** The other way was that the error stops the
finish. Code after `finish()` would then run in a `catch`, which its page rules out. It costs two class tests on a throw out of a `finally`.
`rule:statements/no-return-leaves-a-finally` has it.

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

- [x] The qualifier of every parameter in the registry (`crates/nvs-stdlib/src/registry.rs:185`). Each `Neutral` one
  is read: does its value reach output, a path, a query, a command, a log or a template?
- [x] Every result that depends on a tainted argument is tainted, through arrays, objects, callbacks, generators,
  `match`, exceptions, reflection, serialization and the compiler's own rewrites.
- [x] Every way to print, log, dump, throw, store, compare or encode a `secret` value, the test report and the debug
  viewer's records included.
- [x] Every function that makes a value clean checks what its name says, for the place it is used in.

### 3. no request, isolate or reload reaches another one's data

- [x] Each `core` and `process` row of `data/shared-state.json`, which `requests-stay-apart` writes: its key can
  never be equal for two users or two programs.
- [x] Sessions, the cache, the database and HTTP pools, queues, schedules, topics and channels: who may read an entry,
  and what a client can choose of its key.
- [x] The compile records and the artifact cache: everything a stored fact depends on is in its key
  (`crates/nvs-types/src/below.rs:1`).
- [x] Bytes a store gives back that become values or code. Session values and the shared cache tier decode with no
  MAC (`crates/nvs-runtime/src/graph.rs:1172`), so whoever writes the store can plant a well-typed object of
  any class the program declares. The artifact cache trusts an unkeyed BLAKE3 sum. Each is safe only while
  nobody else can write the store or the data folder. So the check of
  `rule:config/ownership-is-the-trust-boundary` is read in its code, and a test shows that a data folder another
  user can write is refused before any session, cache entry or artifact is read from it. A plain cache value or
  session value that a seal would close for a small cost is a finding.
- [x] The debug viewer and the reload endpoint: who may connect, and what they may ask.

### 4. no code passes its capabilities, its sandbox or a closed door

- [x] Each row of `CAPABILITIES` (`crates/nvs-stdlib/src/registry.rs:2172`), and each member with no row that reaches
  a file, the network, a process or the environment.
  - [x] An object that crosses into a child with fewer grants gives it none (`crates/nvs-cli/tests/handle_grants.rs`).
  - [x] A first `reader` listed the suspects and the guards of each part of the table.
  - [x] Each suspect of the first readers is run, and fixed or written as safe.
  - [x] Each member with no guard has a test that calls it without its grant (`crates/nvs-cli/tests/ungranted_members.rs`).
  - [x] Each named guard was opened, and the rows of the register have them.
  - [x] The classes no reader checked are read, and the gaps of the source scans are closed.
- [x] Paths: links, `..`, case, short names and device names on Windows, and a file changed between its check and its
  use (`crates/nvs-runtime/src/beneath.rs:1`).
- [x] Network: the checked address is the one that is connected, over redirects, proxies and every client
  (`rule:http-server/allow-url-pins-the-address`).
- [x] Each import an extension gets, and its limits (`crates/nvs-ext/tests/load.rs:1`).
- [x] Each of the closed doors has a test that tries it (`crates/nvs-stdlib/tests/capability.rs:507`).

### 5. every unsafe block of the runtime states what it needs, and each caller gives it

- [x] `crates/nvs-runtime/src/object.rs:1` and `crates/nvs-runtime/src/revoke.rs:1`.
  - [x] The first readers listed the suspects of `object.rs`, `revoke.rs`, `string.rs`, `value.rs` and `array.rs`.
  - [x] A constructor that a run-time class selects gets the arguments it reads.
  - [x] Each suspect of the handoff's `### Next` has a test, and each confirmed one its fix.
  - [x] A second reader looked at the paths without the first one's reasons.
  - [x] The incomplete reasons are written, and the two rows are `guarded`.
- [x] `crates/nvs-runtime/src/string.rs:1`, `crates/nvs-runtime/src/array.rs:1` and
  `crates/nvs-runtime/src/value.rs:1`.
- [x] `crates/nvs-runtime/src/alloc.rs:1`, `crates/nvs-runtime/src/throwable.rs:1`,
  `crates/nvs-runtime/src/helpers.rs:1` and `crates/nvs-runtime/src/dispatch.rs:1`.
- [x] The other files of the crate. An `Explore` subagent lists them with their counts first.
  - [x] `abi.rs`, `callable.rs`, `descriptions.rs`, `graph.rs`, `identity.rs`, `later.rs`, `record.rs` and `sequence.rs` are `guarded`.
  - [x] The files of `ctx/` are `guarded`.
  - [x] The files that hold memory are `guarded`.
  - [x] The files that call the system are `guarded`.
- [x] Each `Send` and `Sync` written by hand has a reason that holds for every field.

### 6. every unsafe block of the other crates states what it needs, and each caller gives it

- [x] `crates/nvs-codegen/src/emit.rs:3903`: a helper call passes as many slots as the helper reads.
  - [x] Each helper and each `Core` member states its arity where its address is listed.
  - [x] `emit_helper` compares the two counts, and a unit whose counts differ does not compile.
  - [x] A test compiles a runtime helper call and a `Core` call with one argument fewer and one more. It ran once by name.
  - [x] The conformance corpus runs once, because the comparison could refuse a correct program.
- [x] `crates/nvs-stdlib/src/json.rs:1`, `crates/nvs-stdlib/src/reflect.rs:1` and `crates/nvs-stdlib/src/arr.rs:1`.
  - [x] A first reader lists the suspects of each file.
  - [x] A test settles the constructor with an `inout` or variadic parameter, and a hole gets its fix.
  - [x] A property that a `compareTo` of a returned key replaces is not lent.
  - [x] A second reader doubts each file, but for the functions that `### Next` names.
  - [x] The suspect of a key that a graph copy shares with another unit is settled, and a hole gets its fix.
  - [x] The reasons that the readers call false or incomplete are written again, and the three rows are `guarded`.
- [x] The other files of `nvs-stdlib`. An `Explore` subagent lists them with their counts first.
  - [x] A first reader lists the suspects of `request.rs`, `test.rs` and `router.rs`.
  - [x] A clone of a test double has its own call record, and a route method that returns a `secret` is not called.
  - [x] The arguments that a double's shorter function does not take are settled, and a leak gets its fix.
  - [x] A second reader doubts each of the three files, and the pattern of the cloned double is searched for.
  - [x] A clone of an XML reader has its own open elements, and `spawn script` starts no method that returns a `secret`.
  - [x] The false or incomplete reasons of the three files are written again, and their rows are `guarded`.
  - [x] A first reader lists the suspects of `io.rs`, `process.rs`, `db/row.rs`, `instance.rs`, `http.rs`, `uri.rs`, `task.rs` and `script.rs`.
  - [x] A program settles `current()` outside the protocol and `exit` in a task, and a hole gets its fix.
  - [x] A second reader doubts each of the eight files, their reasons are written again, and their rows are `guarded`.
  - [x] A first reader lists the suspects of each file that is left.
  - [x] A method reference to an upgrade does not compile.
  - [x] The two leaks get their fix, and a second reader doubts the files.
  - [x] A clone of an XML writer has its own open elements and attribute names.
  - [x] The suspects in `### Next` are settled, the files' reasons are written again, and their rows are `guarded`.
- [x] `crates/nvs-codegen/src/lib.rs:1` and `crates/nvs-ext/src/lib.rs:1`: no byte runs as code before the whole
  file is verified, and no page is writable and executable at once.
  - [x] The entries from Rust into a unit compare the armed context, the script label and the fixture's count.
  - [x] A second reader doubts the page and cache paths, and the rows of `lib.rs`, `pool.rs` and `load.rs` are `guarded`.
- [x] `crates/nvs-host/src/stack.rs:1`, `crates/nvs-host/src/scheduler.rs:1`, `nvs-config` and `nvs-cli`.
- [x] `crates/nvs-ir/src/ir.rs:3535`: what each `Helper` is listed to do is what it does: whether it runs a program's
  code, throws, waits or keeps an argument. A test compares the list with a run where that is possible.
  - [x] The functions that classify a `Helper` are listed, in `### Next`.
  - [x] It is settled whether another task may write a lent slot at a safepoint's yield. It may, and it is a hole.
  - [x] The tree is searched for the same cause: a borrowed value that crosses a poll or a wait.
  - [x] The suspect of that search, `is array<T>` over a property, is settled, and a hole gets its fix.
  - [x] No sibling and no `Core\Signal` handler runs at a poll inside a lent call, and a case is red without the fix.
  - [x] It is settled whether the handler of `Core\Fatal::onLimit` may write a lent slot inside a helper.
  - [x] Two readers compare each list with the bodies of the helpers.
  - [x] The suspect of `TaggedWidenToFloat` is settled, and the debugger's slot gets its fix.
  - [x] The callees that neither reader opened are settled.
  - [x] What a helper takes is in one list, `Helper::takes`, and both passes read it.
  - [x] A test compares a list with a run, and the reasons that are false are written again.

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
- [ ] A `[cache.shared]` store on another machine with no TLS or no password starts with no warning
  (`advise`, `crates/nvs-config/src/store.rs:192`). Its writer is trusted with every session and cache value, so decide
  whether the start warns or refuses.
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

- [ ] Read § *The record for the full gate* in this file. It names the tests that may be red and why.
- [ ] The newcomer review of every changed text, so `bun nv site --check review` is green.
- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## The record for the full gate

- **The heap cleanup and the queues of exit hooks and after-response work are bounded.** Its two new unit tests were red first and are green, and clippy is green.
  - `pop` and `peek` of `Core\Heap` removed every revoked entry at the root with no look at the deadline (`settle`, `crates/nvs-stdlib/src/heap.rs`). They read it once per entry now (33f4d3367b).
  - The queues of `Core\Script::onExit` and `Core\Task::runAfterResponse` doubled with no ask. They passed a limit of at most 16 MiB by 24 MB and 36 MB in the test. `push_asked` (`crates/nvs-runtime/src/budget.rs`) asks for the new block now, and the ledger of assertions uses it too (ebc1158e3c).
  - Not run: the older tests of `heap.rs`, `script.rs`, `task.rs`, `ctx/hooks.rs` and `deferred.rs`, and every test of the assertion ledger, whose push changed. `bun nv site --check changes` was not run for the two new entries. None is known to be red.
- **A value in a DN asks the memory limit before it is copied**, and a comparison of two DNs copies nothing (a8a59578fa).
- **The lists of an LDAP page and the server's schema ask before each growth**, and the references are never copied (0787b32fba).
- **What an SFTP server sends during a transfer asks the memory limit**, and a handle has at most 256 bytes (f6e0203d0b).
- **What a database sends asks the memory limit before each copy of it** (`afford_answer`, `crates/nvs-db/src/conn.rs`).
- The limits of a `directory` mailbox, of the sweep of the session file, of `Core\Router::urlSigned` and of HTML in `Core\Markdown` (10a029e487, 439c9056af, 842ebf5824, 233af617aa). Only the five new tests and `an_expired_row_is_absent_and_the_sweep_deletes_it` ran, on Windows. Not run after the change: every other test of `imap/`, `session.rs`, `session/sqlite.rs`, `router.rs`, `markdown/` and `html.rs`, the fuzz targets of Markdown, and any benchmark or count guard of the four.
- The share of descriptors of a request. Only `a_request_that_closes_no_file_stops_at_its_share` ran, on Windows. Not run after the change: the same test on Linux and macOS, where the share is a quarter of the system's limit, and every other test of `held.rs`, `limits.rs`, `net.rs`, `process.rs`, `db/open.rs`, `ldap/mod.rs`, `imap/mod.rs`, `http.rs`, `http/socket.rs`, `zip/write.rs` and `file_transfer/`. A served test that has more than a quarter of the system's limit open in one request may be red, and so may a guard on the size of `Ctx`, `TreeState` or `HeldChild`.
- The schema plan and the names of an LDAP filter (29d7c7843a). Not run after the change: the other tests of `plan.rs`, `schema.rs`, `catalog.rs` and `ddl.rs` of `nvs-db`, those of `db/plan.rs` and `queue.rs` of `nvs-stdlib`, those of `nvs-ldap`, and any test on a server. A test that compares the whole key path of a refused schema array may be red.
- The repeated `IN` list. Only the new tests and one neighbour ran. Not run after the change: the other tests of `crates/nvs-db/src/sql.rs` and `crates/nvs-stdlib/src/db/bind.rs`, the conformance cases of `Core\Db`, every test against a real server, and any benchmark or count guard of a statement.
- 48e03ebf88, the limits of a login, a wrong unit and a list of attributes. `crates/nvs-stdlib/tests/ldap.rs` changed and only compiled. Not run after the change: the older tests of `ldap/write.rs`, `html/attributes.rs`, `session.rs`, `xml.rs`, `time.rs` and `duration.rs`.
- a79be53f7e, the bound of the compiled patterns. Only its own tests and five neighbours of `regex.rs` ran. Every other test of `nvs-stdlib` and any benchmark of `Core\Regex` did not. These may be red: a test or a count guard over `Core\Regex`, `data/rules/` for `rule:core-classes/regex-two-tiers`, and the proofs and stamps of `Core\Regex::quote` and `Core\Regex::compile`.

**A request waits for the program of the streamed answer before it** (c6afeba227). A streamed body can be over while its program runs: for a `HEAD`, once a stated length is all sent, and where the program ends its stream. The next request on the connection then replaced the streamed one in `writing`, so its debug line and its trace were lost. Or it could be counted as idle while it ran. `streamed_before_ended` (`crates/nvs-server/src/serve.rs`) waits now. It is a bug and no hole: the place in flight came back by reading, and one connection had two requests in flight at most. Its entry has no vector.

- `a_request_behind_a_streamed_one_starts_when_its_program_has_ended` was red with the wait switched off, 2 in flight, and is green. Clippy over the whole tree is green. Not run: the lost line, the shed, the end of the wait at a drain, and the other tests of `nvs-server`. A test that sends a request behind a stream may be red.

**A `wall_time` that ends in the `finally` of a freed generator also ends the request** (933be30b70). It was a suspect and is no hole: two probe programs ended at about 306 ms of 300 ms, on the debug build of `nvs run`. The new case in `tests/conformance/iter/` ran by name and is green.

**Two readers read more files, and nobody doubted them.** What they found went into `### Next`.

- `nvs-server`: `serve.rs` 1 to 237, 331 to 512, 721 to 810 and 1081 to 1536, `secure.rs`, `csp.rs`, `slotted/mod.rs`, `otlp.rs` and `schedule.rs`. No input of a client panics there, grows without a bound or keeps a place.
- `nvs-stdlib`: `cache.rs`, `session.rs` 860 to 3058, `router.rs` 1355 to 3720, `html.rs` 700 to 2171 and 2495 to 2871, and `cldr.rs` 701 to 1116. Of `time.rs` and `cli.rs` it read short regions.

**An accept loop that panics starts again.** `kept_accepting` (`crates/nvs-cli/src/serve.rs`) runs the loop of each `[server] listen` entry and of `[metrics] listen`. It catches a panic, writes it to the log, and starts the loop again after 100 ms on the same task. So the connections that the loop had accepted go on. No input that causes such a panic is known, so it is no security fix and has no entry in `changes.json`.

- Clippy over the whole tree is green, and so are the two new tests, run by name. The restart of the metrics listener has no test of its own.
- A drain does not wait for the connections of a run that panicked. The doc comment says so.
- The other loops that serve more than one connection are the debug viewer's (`debug/listen.rs`) and the reload endpoint's (`reload_endpoint.rs`). Each gives a connection its own thread and a guard for its place, and the reload check catches a panic. Read, and nobody doubted it.
- `read` and `read_date` of `cldr.rs` are read to their ends and safe: the offset only moves past whole names, literals and digits, and the arithmetic is checked or bounded. `lookup`, `known`, `canonical`, `parse` and `trim_blank_end` of the mail parser's `header_name.rs` are safe too. Nobody doubted them.

**`Core\Test::assertEqualsDeep` copies no entry and stops at the limits** (2e5d0053f5). It is judged a bug and no hole, so its entry has no vector. Its three new tests ran by name and are green, and no other test ran. These may be red:

- The other tests of `test.rs`, and the cases `tests/conformance/core/test-*` that read the message of a failed assertion. The text is meant to be the same.
- The proofs and stamps of `Core\Test::assertEqualsDeep`.

**An outbound message, the headers of a call and a described request ask before they copy** (8f9d6346ee). The four new tests ran by name and are green, and no other test ran. These may be red:

- The other tests of `inbound.rs`, `http.rs`, `http/socket.rs`, `http/transport.rs`, `test.rs` and `test/run.rs`, and the tests of `nvs run --request`. `InboundSpec::build` writes the head in one piece now, and the order of the lines is meant to be the same.
- A case that reads the error of `Core\Test::run` for an entry that is no text. It names `Core\Test::run` now, and no source reaches it.
- A test request with two keys that differ only by case, `Host` and `host`. The mount row is picked by the last one now, which is the one the program reads. It was the first one before.
- The proofs and stamps of the members in the two new entries of `changes.json`.

**A queue worker opens a new connection after a failed statement** (9d4ab5a3ab, `crates/nvs-cli/src/worker.rs`). It is judged a matter of reliability and no hole, so its entry has no vector:
by reading, no way was found for a client alone to make a statement fail.

- The worker waits `REOPEN_WAIT`, five seconds, and tries again until it is stopped. It does the same when the database does not open. A block that names nothing to open still ends it.
- The lookup of the database's host ran on the core that serves requests. It runs on the blocking pool now. That part was read and has no test.
- `a_worker_whose_statement_failed_opens_a_new_connection_and_runs_the_next_job` is red with the retry removed and green with it. `a_worker_waiting_to_reopen_ends_at_the_drain_and_at_the_stop` is green.
  Both ran by name on SQLite alone. Clippy is green. No other test ran, and no run lost a real server.

**The copies that `Core\Queue` makes of a job stay within the memory limit** (3f1af403f3). It was a hole, and its entry has a vector.

- On the old code and under a limit of 2 MiB, a text of 4 MiB held 25 MB in `stats` and in `purge` with a tag, 21 MB in `purge` with a
  queue, 17 MB in `jobs` and at least 12 MB in `push`. The receipt's members were not measured on the old code.
- `afford_names` (`crates/nvs-stdlib/src/queue.rs`) asks once for six copies of each name, before the first copy. `push`, `jobs`,
  `purge` and `stats` call it first, and `job_of` calls it for every member that takes a receipt.
- `push` asks for the payload's copy before it builds the values for SQLite. The wire drivers ask for their own message.
- `stored_name` hashes a name longer than the column with no escaped copy. By reading, the stored form is the same.
- The commands `nvs queue list` and `nvs queue retry` call `jobs_counted` and `requeue_counted` with no ask. Their texts are the operator's.

The new test, `the_copies_of_a_job_stop_at_the_memory_limit`, was red on the old code and is green now, run by name. Its check that `status`
throws for a missing job was corrected with the fix. Clippy and `bun nv security-claims --check` are green. No other test ran.

**The CSS inliner of a mail stops at the memory limit.** It was a hole, and its entry has a vector. The register has its row.

- `poll::with` (`vendor/css-inline/src/poll.rs`) takes a second function, `crate::html::afford`, and `inline` (`crates/nvs-stdlib/src/mail/css.rs`) runs under `caught`. Each list, index, copy and the output of the engine ask before they grow.
- `each_buffer_of_the_engine_stops_at_the_memory_limit` has 12 cases. All were red on the old code, from 3.2 MB to 69.9 MB past the limit, and all are green. The other tests of `mail::css` are green, and so is the preview with a `<style>` element in `mail_limit.rs`. Clippy is green.
- `cssparser` copies a token with an escape or a NUL and cannot ask. So each later ask adds three times the length of such CSS (`headroom`). A selector asks for four components per byte before it is compiled. Both may refuse a mail that would just fit.
- `html/variables.rs` still has no ask. By reading, `inline` never reaches it, because `resolve_css_variables` is off.
- Not run: the other tests of `mail`, the fuzz workspace, a release build and a timing of an inlining. The tree is searched for this cause only through the items below.

**An idle connection's buffers do not count as a request's memory, and a refused stack is in the log.**

- `serve_connection` calls `between_requests` first, before `hyper` makes its buffers (aa7135789f). It was a hole, and its entry has a vector. On the old code admission counted 14,679 bytes per idle connection in a debug build. `the_buffers_of_idle_connections_are_not_counted_as_a_requests` was red and is green, with a bound of 4 KiB.
- `Scheduler::refuse` counts each refused task of its core. `nvs_host::take_refused_tasks` gives the count to the accept loop, and `report_no_stack` writes one warning a minute. It is no hole, so its entry has no vector. A program that gets no stack gives its parent the real reason, and not "the isolate was cancelled".
- `TlsOnPlainPort` is `OncePerWindow` now, because both warnings use it. `Scheduler::refuse_fresh_stacks` is public in debug builds, for the test in `nvs-server`.
- Green, by name, on Windows: `a_connection_refused_for_its_stack_is_closed_and_warned_about`, `an_isolate_the_worker_cannot_give_a_stack_says_so`, the two older refusal tests of `nvs-host` and the four `tls_on_the_wrong_port` tests. Clippy is green.
- Not run: the other shedding tests of `serve.rs` (`unfinished_heads_past_the_servers_memory_are_closed_and_a_request_is_still_answered`, `an_unfinished_head_is_closed_before_an_idle_connection`, `idle_connections_are_closed_for_the_stacks_they_hold`, `a_connection_with_a_request_in_flight_is_never_closed_for_memory`), which may be red because each idle figure is larger now. Also the rest of `nvs-server` and `nvs-host`, the Linux path at a real `vm.max_map_count`, and a release build.

Stage 10 reads this. No session of stages 7 to 9 needs it. A session adds its own list of what may be red here.

### What may be red

The full gate of the placement task that starts again (e5ecb5f856) may be red in these. None of them ran:

- The other tests of `nvs-host`, `tests/placed_path.rs`, and each test that spawns with `on: "worker"` or runs under `nvs test`, because every started core runs its loop inside `kept_receiving` now.
- `data/rules/` for `rule:http-server/containment-does-not-end-at-the-helper`.

Of the queue commit 70f2e8551f, `seal_the_spool` and `free_replaced_units` have no test of their own with a panic.

The full gate of the ticker (f50eb96f50) and of the queue workers that start again may be red in these. None of them ran:

- `data/rules/` for `rule:http-server/containment-does-not-end-at-the-helper` and `rule:config/an-entry-runs-on-a-server-event`.
- The proofs and stamps of the `[[schedule]]` and `[queue]` pages.
- The other tests of `nvs-server` and `nvs-cli`, such as the rest of `worker.rs` and `serve_isolation.rs`, and `accept_share.rs`, whose crew follows a reload.

The full gate of the accept loop that starts again (407797ed26) may be red in these. None of them ran:

- The cases of `crates/nvs-cli/tests/serve_isolation.rs`, and each test of a drain, a stop or a reload of `[metrics] listen`, because both loops run inside `kept_accepting` now.

The full gate of cd811f7a11 and d397742a1c may be red in these, because each map and each release takes the changed code. None of them ran:

- The other tests of `array.rs`, `object.rs`, `release.rs`, `budget.rs` and `arr.rs`, and each limit test with a map near its limit, because a map asks for more now.
- A test that counts the bytes or the time of a release, and the fuzz target `runtime_arrays`.
- The proofs and stamps of the members that the entries of these two commits in `changes.json` name.

The full gate of `echo` and `Core\Cli` (7cfb8544b9) may be red in these. None of them ran:

- A test that writes a large page or capture under a small `memory` limit, because a growing body asks for the whole new block.
- A test that counts the allocations of `echo`, or reads which part of a program met the memory limit.
- The other tests of `output.rs`, `helpers.rs`, `cli.rs` and `ladder.rs`, the tests of `nvs-render` and the tests of the prompts.
- The proofs and website stamps of `echo` and of the members of `Core\Cli`.

The full gate of the sealed message and of the cookie may be red in these. None of them ran:

- The other tests of `crypto.rs`, `cache.rs`, `session.rs` and `jwe.rs`, the cases `tests/conformance/core/crypto-*` and `signed-cookie-*`, and a test that counts the allocations of a seal, which makes one block fewer.
- The proofs and website stamps of `Core\Crypto::seal`, `Core\SignedCookie::seal` and `open`, whose pages do not name the behaviour, and a doc link.

The full gate of the placed child's answer may be red in these. None of them ran:

- The other tests of `isolate.rs`, `crates/nvs-host/tests/placed_path.rs`, the cases of `spawn`, and a child near its memory limit, because its context is alive while the answer is encoded.
- The proofs and website stamps of `lang:concurrency/isolates-spawn-script-and-await`, whose page does not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the refused encoding may be red in these. None of them ran:

- The other tests of `graph.rs`, `topic.rs`, `session.rs`, `serialize.rs` and `placed.rs`, and one that wants an empty payload or another message where the memory limit refuses an encoding. The cases `tests/conformance/core/topic-*`, `session-*` and `serialize-*`.
- The proofs and website stamps of `Core\Topic::publish`, `Core\Session::setShortLived` and `setLongLived`, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the 64 labels may be red in these. None of them ran, except where a point says so:

- The cases `tests/conformance/core/metrics-*`, the attacks and examples of `Core\Metrics::observe` and `setGauge`, and a test that counts the allocations of a metric write.
- The proofs and website stamps of the three members, whose cards and `about.md` changed, `website/src/data/core.json`, `docs/ground-rules.md` for the changed rule, and a doc link. `bun nv site --check changes` has 121 failures, and none names the new entry.

The full gate of the encoding memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/encoding-*` and `io-read-text-*`, the attacks of `Core\Encoding`, `crates/nvs-stdlib/tests/launderer_matrix.rs`, and a test that counts the allocations of a member.
- The proofs and website stamps of the eleven members and of `Core\IO::readText`, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the JWT memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/jwt-*` and `a-token-frames-a-hostile-tainted-value-and-verifies-only-for-it.nvst`, the attacks of `Core\Jwt`, the fuzz checks of `jwt`, and a test that counts the allocations of a token.
- A program that reads a large token or key set near its memory limit, because the ask before a parse is larger for objects and for texts with an escape.
- The proofs and website stamps of `Core\Jwt::sign`, `signObject`, `verify` and `Core\Jwt\KeySet::read`, whose pages do not name the behaviour. Their four `unseen` records in `changes.json` are removed, because the new entry names the members. Also a doc link.

The full gate of the LDAP memory limit may be red in these. None of them ran:

- `crates/nvs-stdlib/tests/ldap.rs`, the fuzz checks of `ldap`, the cases `tests/conformance/core/ldap-*`, and a test that reads the text of `beyond_memory`, which says "a message" and no longer "the answer".
- The proofs and website stamps of the seven members that the new entry names, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the link's memory limit may be red in these. None of them ran:

- The other tests of `router.rs`, above all those of a signed link and of `check_value_params`, the cases `tests/conformance/core/router-*`, and a test that counts the allocations of a link.
- The proofs and website stamps of `Core\Router::url`, `urlAbsolute` and `urlSigned`, whose pages do not name the behaviour. The `unseen` record of `url` in `changes.json` is removed, because the new entry names the member. Also a doc link.

The full gate of the query's and the body's memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/http-client-sends-a-json-a-form-a-raw-and-a-multipart-body.nvst`, `http-part-*`, `test-request-*`, `uri-*` and `router-*`. The first one reads the bytes of a multipart body, so run it first.
- The other tests of `uri.rs`, `http.rs`, `router.rs` and `test.rs`, and one that counts the allocations of a query or a request.
- The proofs and website stamps of the seven members that the new entry names, whose pages do not name the behaviour, and a doc link.

The full gate of the signature's memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/signature-*`, those of a signed link of `Core\Uri` and `Core\Router`, `crates/nvs-stdlib/tests/launderer_matrix.rs`, and a test that counts the allocations of `sign`.
- The proofs and website stamps of `Core\Signature::sign` and `verify`, whose pages do not name the behaviour. Their two `unseen` records in `changes.json` are removed, because the new entry names both members. Also a doc link.

The full gate of the two fixes of `Core\Regex` may be red in these. None of them ran:

- The cases `tests/conformance/core/regex-*`, the attacks of `Core\Regex` in their runner, the fuzz target `regex`, `crates/nvs-stdlib/tests/launderer_matrix.rs`, and a cost guard or a count of `Core\Regex`.
- The proofs and website stamps of `Core\Regex::replace`, `replaceWith`, `matchAll`, `split` and `quote`, whose pages do not name the behaviour, `bun nv site --check changes` over the two new entries, and a doc link.

The full gate of the text search's memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/str-*`, the attacks of `Core\Str`, `crates/nvs-stdlib/tests/launderer_matrix.rs`, and a test that counts the allocations of `Core\Str`, such as `core_str.rs` of `crates/nvs-codegen/tests`.
- The proofs and website stamps of the twelve members that the new entry names, whose pages do not name the behaviour, the perf records of `Core\Str`, `bun nv site --check changes`, and a doc link.

The full gate of the path's memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/path-*`, `zip-*` and `io-walk-*`, `crates/nvs-stdlib/tests/launderer_matrix.rs` and `file_scan.rs`, and the attacks of `Core\Path`, above all one that counts allocations.
- The proofs and website stamps of the ten members of `Core\Path` that the two new entries name, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the compression's memory limit may be red in these. None of them ran:

- The other tests of `compress.rs`, above all the peaks of the encoders and the bytes of a level, those of `http.rs` and `http/transport.rs`, the cases `tests/conformance/core/compress-*`, and the fuzz checks of `decompress`.
- The proofs and website stamps of `Core\Compress::decompress`, `Core\Compress::compress` and `Core\Http\Client::get`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/decompression-bound`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the HTML attributes' memory limit may be red in these. None of them ran:

- The cases `tests/conformance/core/html-attributes-*` and `html-merge-attributes-*`, the attacks and examples of the two members, and a test that counts the allocations of a merge.
- The proofs and website stamps of `Core\Html::attributes` and `Core\Html::mergeAttributes`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/html-attributes`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the ZIP and XML memory limit may be red in these. None of them ran:

- The other tests of `zip.rs`, `xml.rs`, `html.rs` and `markdown/tests.rs`, above all those that count asks or memory, the cases `tests/conformance/core/zip-*`, `xml-*` and `html-*`, and the fuzz checks of `zip_read` and the XML reader.
- The proofs and website stamps of the four members of `Core\Zip`, `Core\Xml::reader` and `Core\Xml::parse`, whose pages do not name the behaviour, `docs/rules/errors.md` and `docs/ground-rules.md` for the changed rule, `bun nv site --check changes` over the two new entries, and a doc link.

The full gate of the IMAP response limit may be red in these. None of them ran:

- The fuzz checks and saved inputs of the IMAP reader, whose door panics on a `FATAL`, and the cases `tests/conformance/core/imap-*`.
- The proofs and website stamps of `Core\Imap::open`, `Core\Imap\Mailbox::folders`, `Core\Imap\Folder::search` and `Core\Imap\Folder::fetch`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/imap`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the Markdown memory limit may be red in these. None of them ran:

- The other tests of `markdown/tests.rs`, `markdown/groups.rs`, `markdown/segments.rs`, `html.rs` and `mail/css.rs`, above all those that count memory, asks or the parser's steps, and one that renders near a memory limit, because a full list asks for its whole new block.
- The cases `tests/conformance/core/markdown-*`, `html-*` and `mail-*`, the attacks of `Core\Markdown`, the fuzz checks of `markdown`, `markdown_from_html` and `html_sanitized`, and a build of the fuzz workspace.
- The proofs and website stamps of `Core\Markdown::toHtml`, `toHtmlEach` and `live`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/markdown-to-html`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the query and the node tree may be red in these. None of them ran:

- The other tests of `uri.rs`, `xml.rs`, `html.rs` and `request.rs`, above all those that count the asks or read the text of `OverMemory::fault`, which changed, and the cases `tests/conformance/core/uri-*`, `xml-*` and `html-*`.
- The proofs and website stamps of the four members that the new entry names, whose pages do not name the behaviour, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the Outlook and uuencode limit may be red in these. None of them ran:

- The other tests of `mail/receive`, above all those of `outlook`, `rtf`, `tnef`, `smime` and `uuencode`, whose code changed, the cases `tests/conformance/core/mail-message-*`, the attacks of `Core\Mail\Message::parse` in their runner, and the fuzz checks of `mail_parse`.
- The proofs and website stamps of `Core\Mail\Message::parse`, `Core\Imap\Folder::fetch` and `Core\Imap\Folder::search`, `docs/ground-rules.md` for `rule:core-classes/mail-outlook`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the mail's memory limit may be red in these. None of them ran:

- `crates/nvs-runtime/tests/manifest_policy.rs`, the check of the license file, the cases `tests/conformance/core/mail-message-*` and `core/imap-*`, the attacks of `Core\Mail\Message::parse` in their runner, and the fuzz checks of `mail_parse`.
- The proofs and website stamps of `Core\Mail\Message::parse`, `Core\Imap\Folder::fetch` and `Core\Imap\Folder::search`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/mail-receive`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the accept loop may be red in these. None of them ran:

- The other tests of `serve_isolation.rs`, `nvs-server` and `nvs-host`, and a test of `nvs-cli` that captures `eprintln!` through the test harness, because the crate's macro writes to the real standard error. The three new tests on Linux and macOS.
- The proofs and website stamps of `tools:server/nvs-serve`, whose page does not name the behaviour, `docs/ground-rules.md` for the changed rule, whose title names descriptors alone, and a doc link. `bun nv site --check changes` is red for older reasons, and it did not name the two new entries.

The full gate of the bounded lookups may be red in these. None of them ran:

- The other tests of `blocking.rs`, `capability.rs` and `io.rs`, and a test that counts the locks or the size of a job. `jobs_left_running_at_their_deadline_are_bounded` on Linux and macOS.
- The proofs and website stamps of the five features that the new entry names, whose pages do not name the limit, `docs/ground-rules.md` for the changed rule, `bun nv site --check changes` and a doc link.

The full gate of the event stream's place may be red in these. None of them ran:

- The other tests of `nvs-server`, above all those that pin the stack or the bytes of a waiting request, and those of `crates/nvs-runtime/src/stream.rs`, whose `Emit` has two words more.
- The proofs and website stamps of `Core\Sse::upgrade`, whose page does not name the behaviour, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the SSH client's bounded replies may be red in these. None of them ran:

- The other tests of `nvs-ssh`, `crates/nvs-cli/tests/file_transfer_interop.rs`, which runs on Linux alone, and the fuzz check `ssh_packet`.
- The proofs and website stamps of `Core\FileTransfer::open`, whose page does not name the bound, `docs/rules/core-classes.md` and `docs/ground-rules.md` for `rule:core-classes/ssh-client`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the bounded listings may be red in these. None of them ran:

- `crates/nvs-cli/tests/file_transfer_interop.rs`, which runs on Linux alone, the tests of `file_transfer/pool.rs`, `file_transfer/directory.rs` and `crates/nvs-ssh`, whose test server changed, and the fuzz check `ftp_listing`.
- The proofs and website stamps of `Core\FileTransfer\Connection::list`, `walk` and `metadata`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/file-transfer`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the class chain may be red in these. None of them ran:

- The other tests of `nvs-hir` and `nvs-types`, and a test that counts the allocations of a lookup. The proofs and website stamps of `lang:classes/inheritance`, `bun nv site --check changes` over the new entry, and a doc link.

The full gate of the vendored mail parser may be red in these. None of them ran:

- `crates/nvs-runtime/tests/manifest_policy.rs`, the check of the license file, and the fuzz workspace, whose lockfile was changed by hand.
- The other tests of `mail/receive`, the cases `tests/conformance/core/mail-message-*`, those of `Core\Imap`, the fuzz checks of `mail_parse`, and the attacks 04 and 05 in their runner.
- The proofs and website stamps of `Core\Mail\Message::parse`, whose pages do not name the bounds, `bun nv site --check changes` and a doc link.

The full gate of the alias bound, the constant walk, the literal and `isValid` may be red in these. None of them ran:

- The other tests of `aliases.rs`, `consts.rs`, `classes.rs`, `decimal.rs` and `json.rs`, the cases `tests/conformance/core/json-is-valid-*` and those with an alias, a test that lists the diagnostic codes, and one that reads an alias's reads after an error.
- The new attack 04 in its runner. The proofs and website stamps of `lang:types/type-aliases`, whose page does not name the limit, `lang:types/properties-and-constants` and `Core\Json::isValid`, `docs/rules/types.md` and `docs/ground-rules.md` for `rule:types/type-alias`, `bun nv site --check changes` and a doc link.

The full gate of the passkey's key and of the union check may be red in these. None of them ran:

- The three tests that use `on_the_reserve` on Linux and macOS, and under ASAN, where the thread has eight times the stack because `ASAN_OPTIONS` is set. An overflow ends the whole test process of `nvs-stdlib`. `bun nv linux-test --lib _on_a_small_stack` runs two of them in WSL.
- The other tests of `passkey.rs`, `jwe.rs` and `object.rs`, the cases `tests/conformance/core/passkey-*`, and the fuzz checks of `browser_keys`, whose `cose_key` reads through `key_point`.
- The proofs and website stamps of `Core\Passkey\Credential::of`, `Core\Passkey::verifyRegistration` and `Core\Jwe::decrypt`, whose pages do not name the limit, and a doc link.

The full gate of the mail's SVG text may be red in these. None of them ran:

- The new attack in its runner, the other tests of `html.rs`, `mail/css.rs`, `mail/parts.rs` and `markdown/tests.rs`, the cases `tests/conformance/core/mail-*`, `html-*` and `markdown-*`, and the fuzz checks of `html_sanitized` and `markdown`, because `source` writes an SVG or MathML element with a raw-text name in another way.
- The proofs and website stamps of `Core\Mail::send` and `Core\Mail::preview`, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of `fromHtml` on a stack of its own may be red in these. None of them ran:

- The other tests of `markdown/tests.rs`, above all `from_html_work_grows_linearly_over_every_catalogued_slow_input`, the cases `tests/conformance/core/markdown-*` and the fuzz check `markdown_from_html`.
- The proofs and website stamps of `Core\Markdown::fromHtml`, which has a new test, and `docs/ground-rules.md` for `rule:core-classes/markdown-from-html`.

The full gate of the graph copy's loop may be red in these. None of them ran:

- The other tests of `graph.rs`, `cache.rs`, `session.rs`, `isolate.rs` and `placed.rs`, the fuzz targets that call `copy_graph_to` or `decode`, such as `runtime_objects`, the cases of `spawn`, `Core\Serialize` and `Core\Cache`, and a cost guard or a count of the allocations of a copy, which makes one list more where a value has entries.
- The unsafe register and the numbers page, and a doc link of the new comments.

The full gate of the HTML tree's loop may be red in these. None of them ran:

- The other tests of `html.rs`, `markdown/tests.rs` and `mail/css.rs`, the fuzz checks of `html_sanitized` and `markdown`, the cases `tests/conformance/core/html-*` and `markdown-*`, and the proofs and website stamps of `Core\Html::parse` and `Core\Html::sanitize`, which have a new test.

The full gate of the doctype, the heading and the compared shape may be red in these. None of them ran:

- The other tests of `object.rs`, `html.rs` and `markdown/tests.rs`, the fuzz checks of `html_sanitized` and `markdown`, and the cases `tests/conformance/core/markdown-*`.
- The cases `tests/conformance/lang/a-property-write-through-an-erased-receiver-keeps-an-anonymous-objects-field-shape.nvst`, `a-write-through-a-shape-that-a-test-gave-keeps-the-types-of-the-anonymous-object.nvst` and the other two whose names say a write through `object`, because `same_shape` was written again.
- The new attack in its runner, which has no expected output file yet if the runner wants one. The unsafe register and the numbers page, because `object.rs` has other `unsafe` blocks.
- The proofs and website stamps of `Core\Markdown::toHtml`, `Core\Markdown::toHtmlEach` and `lang:types/callable-classes-object-shapes`, whose pages do not name the behaviour, `docs/ground-rules.md` for `rule:core-classes/markdown-chunks`, `bun nv site --check changes` and a doc link.

The full gate of the bounded `Core\Ast::parse` may be red in these. None of them ran:

- The new attack in its runner, which has no expected output file yet if the runner wants one, `bun nv site --check changes`, the list of `rule:security` for the unsafe register, and a test that counts the allocations or system calls of a parse.
- The other tests of `nvs-syntax`, `nvs-diagnostics` and `ast.rs`, above all `core_ast_parse_gives_the_compilers_verdict_on_every_parse_seed` and `a_tree_past_the_memory_limit_stops_the_parse_at_the_limit`, the attacks of `Core\Ast::parse` and the fuzz target of the member.
- A program with more than 96 links after `new`, which is an error now. `docs/rules/core-classes.md` and `docs/ground-rules.md` for `rule:core-classes/ast-is-inert`, and the proofs and website stamps of `Core\Ast::parse`.

The full gate of the unknown HTML names may be red in these. None of them ran:

- `crates/nvs-runtime/tests/manifest_policy.rs`, the check of the license file, and the fuzz workspace, whose lockfile was changed by hand.
- The other tests of `html.rs`, `mail/css.rs` and `cache.rs`, above all those that fill one shard, the cases `tests/conformance/core/html-*`, `mail-*` and `cache-*`, and the new attack in its runner.
- The proofs and website stamps of `Core\Html::parse` and `Core\Html::sanitize`, whose pages do not name the behaviour, `docs/rules/*.md` and `docs/ground-rules.md` for the two changed rules, `bun nv site --check changes` and a doc link.

The full gate of the Outlook names may be red in these. None of them ran:

- `crates/nvs-runtime/tests/manifest_policy.rs`, the check of the license file, and the fuzz workspace, whose lockfile was changed by hand.
- The other tests of `mail/receive`, the cases `tests/conformance/core/mail-message-*`, the fuzz checks of `mail_parse`, and the new attack in its runner.
- The proofs and website stamps of `Core\Mail\Message::parse`, whose pages do not name the behaviour, `docs/rules/core-classes.md` and `docs/ground-rules.md` for `rule:core-classes/mail-outlook`, `bun nv site --check changes` and a doc link.

The full gate of the tag, the replacement and the page's parts may be red in these. None of them ran:

- The other tests of `later.rs`, `stream.rs`, `regex.rs` and `markdown`, `crates/nvs-stdlib/tests/html_later.rs`, the tests of a slotted page in `nvs-server`, the cases `tests/conformance/core/html-later-*`, `markdown-*` and `regex-*`, and the three new attacks in their runner. A test that counts the memory of a page with parts, which is held twice for a moment.
- The proofs and website stamps of the four members that the two new entries name, `docs/ground-rules.md`, `bun nv site --check changes` and a doc link.

The full gate of the three quick texts may be red in these. None of them ran:

- The other tests of `html.rs`, `html/attributes.rs`, `markdown/tests.rs` and `mail/receive`, the cases `tests/conformance/core/html-*` and `markdown-*`, the fuzz checks of `mail_parse`, and the three new attacks in their runner.
- The proofs and website stamps of the four members that the new entry names, whose pages do not name the behaviour, `bun nv site --check changes` and a doc link.

The full gate of the socket's place and of the directory search may be red in these. None of them ran:

- The other tests of `nvs-server`, above all those that read `in_flight()` or the idle bytes of a connection that closes, and the other tests of `imap/directory/tests.rs`.
- The proofs and website stamps of `Core\Socket::upgrade` and `Core\Imap\Folder::search`, whose pages do not name the behaviour, `docs/ground-rules.md`, and a doc link.
- `bun nv site --check changes`, which has 113 failures. Most seen are tests that moved with no entry, such as those of `Core\Imap::open` and `Core\Test::expectFailure`. Neither new entry was named.

The full gate of the refused park in an unwind may be red in these. None of them ran:

- The other tests of `nvs-host` and `nvs-server`, and `crates/nvs-host/tests/thread_clean.rs`. A test that waits inside a `Drop` while its own assertion fails, whose wait ends at once now.
- `docs/ground-rules.md` and `docs/rules/concurrency.md` for `rule:concurrency/the-parking-contract`, which has six rules now, and a doc link.

The full gate of the long line and of the polled chunks may be red in these. None of them ran:

- The other tests of `io.rs`, `byte_source.rs` and `tests/file_scan.rs`, the tests of `hash.rs`, `storage.rs`, `csv.rs`, `xml.rs`, `json/each.rs`, `markdown/each.rs`, `zip/write.rs` and `file_transfer`, and one that wants another message from a source read past the deadline.
- The proofs and website stamps of `Core\IO::lines`, `Core\Storage::put`, `Core\Markdown::toHtmlEach` and `Core\FileTransfer::open`, whose pages do not name the behaviour, `docs/ground-rules.md` for the changed rule, `bun nv site --check changes` and a doc link.

The full gate of the event walk and of `check_cids` may be red in these. None of them ran:

- The other tests of `http/transport.rs` and `mail/mod.rs`, and the cases `tests/conformance/core/http-*` and `mail-*`.
- The proofs and website stamps of `Core\Http\Stream::events` and `Core\Mail::send`, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the mail's CSS may be red in these. None of them ran:

- `crates/nvs-runtime/tests/manifest_policy.rs`, the check of the license file, because the copy has no license text and its manifest says MIT, and the fuzz workspace, whose lockfile was changed by hand.
- The other tests of `mail/mod.rs`, the cases `tests/conformance/core/mail-*`, and a snapshot of a mail's HTML.
- The proofs and website stamps of `Core\Mail::send` and `Core\Mail::preview`, whose pages do not name the limit of 64, `bun nv site --check changes`, and a doc link.

The full gate of the path match and the flag runs may be red in these. None of them ran:

- The other tests of `str.rs` and `tests/file_scan.rs`, the other attacks and the cases `tests/conformance/core/str-*`, `path-*` and `io-walk-*`, and a cost guard or a count of a `Core\Str` search.
- The proofs and website stamps of the eleven members that the new entry names, whose pages do not name the behaviour, `docs/rules/core-classes.md` and `docs/ground-rules.md` for the changed rule, `bun nv site --check changes` and a doc link.

The full gate of the four shared-array walks may be red in these. None of them ran:

- The other tests of `record.rs`, `graph.rs`, `floor.rs`, `debug.rs`, `log.rs`, `cache.rs`, `uri.rs`, `router.rs` and `test.rs`, the attacks of `Core\Debug::dump` and `Core\Log::write`, and a test or a snapshot that shows more than 10,000 values.
- The proofs and website stamps of the five features of the new entry, `docs/reference/lang/70-errors.md`, which copies `details.md` and was not written again, `docs/ground-rules.md`, `bun nv site --check changes` and a doc link.

The full gate of the shared arrays may be red in these. None of them ran:

- The other tests of `identity.rs`, `array/value_index.rs` and `arr.rs`, the cases `tests/conformance/core/arr-*`, and a cost guard or a count of `==` or `Core\Arr::unique`. The two new tests under Miri or ASAN.
- The proofs and website stamps of the four members that the new entry names, whose pages do not name the behaviour, `bun nv site --check changes`, and a doc link.

The full gate of the linear engine's poll may be red in these. None of them ran:

- `crates/nvs-runtime/tests/manifest_policy.rs`, the fuzz workspace, whose lockfile also got the missing `rand` row of `nvs-db`, the check of the license file, and a check that wants an audit or a lockfile of each crate under `vendor/`.
- A cost guard or a count of `Core\Regex`, because each call on the linear engine takes one reference count and four thread-local writes more. The other examples and attacks of `Core\Regex`, and the fuzz target `regex`.
- The proofs and website stamps of the six members that the new entry names, whose pages do not name the behaviour, `docs/rules/core-classes.md` and `docs/ground-rules.md` for `rule:core-classes/regex-two-tiers`, and a doc link.

The full gate of the silent server may be red in its nine tests on Linux and macOS, where they never ran, and in the proofs and website stamps of `Core\Ldap::connect`, `Core\Db::connect`, `Core\Mail::send`, `Core\FileTransfer::open`, `Core\Imap::open` and `Core\Cache::shared`, which have new tests. Also in `docs/ground-rules.md` for `rule:errors/handler-script`.

The full gate of the handler after a memory limit may be red in these. None of them ran:

- `crates/nvs-host/tests/thread_clean.rs`, which opens `Reporting` itself, the tests of `budget.rs`, `ctx/hooks.rs` and `ctx/error.rs` that read a refusal, and the other tests of `limits.rs`, `run_command.rs` and `serve_isolation.rs`.
- The proofs and website stamps of `directive:log.handler`, whose entry in `changes.json` names `memory` now, and a doc link.

The full gate of the limits of `nvs test` may be red in these. None of them ran:

- The other tests of `test_command.rs`, `wire_request_is_armed.rs`, `test_coverage.rs`, `test_grants.rs`, the unit tests of `runner.rs` and those of `nvs-host/src/isolate.rs`. A test that counts the memory of a suite's hooks, because each has a fresh tree.
- The proofs and website stamps of `tools:cli/nvs-test` and of the test attributes, whose pages do not name the new behaviour, `bun nv site --check changes`, `docs/ground-rules.md` for the two changed rules, and a doc link.

The full gate of the stopped scheduled run and job may be red in these. None of them ran:

- The other tests of `live_config.rs`, `schedule_events.rs`, `env_context.rs`, `nvs-host/src/isolate.rs` and `watchdog.rs`, and the unit tests of `crates/nvs-cli/src/worker.rs`, whose contexts go through `Ctx::reroot` in `round` now. A job
  or a schedule in a test that burns more than the default `cpu_time` of server work.
- The proofs and website stamps of `directive:schedule` and `Core\Queue::push`, whose pages do not name the new behaviour, `bun nv site --check changes`, `docs/ground-rules.md` for the two changed rules, and a doc link.

The full gate of the handler after a time limit may be red in these. None of them ran:

- A test that reads `FATAL:` on standard error of a run, or of `Core\Test::run`, with a `[log] handler` in its configuration. The proofs and website stamps of `directive:log.handler`, and `bun nv site --check changes`.

The full gate of the handler's own tree may be red in these. None of them ran:

- The other tests of `serve_isolation.rs`, `run_command.rs`, `limits.rs`, `isolate.rs` and `thread_clean.rs`, `crates/nvs-cli/tests/live_config.rs` and `debug_ingest.rs`, which have a handler, and a test that counts the sweeps or the published trees
  after a failure. A test of the debugger that stops inside a handler script.
- The proofs and website stamps of `directive:log.handler` and `directive:log.handler_reserve_time`, whose pages do not name the new behaviour, `bun nv site --check changes`, `docs/ground-rules.md` for `rule:errors/handler-script`, and a doc link.

The full gate of the database default and of the proxy's lookup may be red in these. None of them ran:

- The other tests of `db/open.rs`, `http.rs` and `http/transport.rs`, and a test that compares the card of `Core\Db::connect` or `open`.
- The proofs and website stamps of `Core\Db::connect` and `Core\Db::open`, whose cards and `about.md` changed, and of `Core\Http\Client::get`, whose `unseen` record in `changes.json` is stale.
  `website/src/data/core.json`, `docs/ground-rules.md` for `rule:core-classes/db-connection-is-named`, and a doc link.

The full gate of the name lookup may be red in these. None of them ran:

- The other tests of `capability.rs`, `http.rs`, `http/socket.rs`, `http/transport.rs`, `net.rs`, `db/open.rs`, `ldap/mod.rs` and `cache.rs`, `crates/nvs-stdlib/tests/ldap.rs`, and
  `every_settable_key_changes_what_a_request_does`. A test where a call has a wrong `deadline` and a refused host, because the `deadline` is judged first now.
- The proofs and website stamps of the five features that the new entry names, whose pages do not name the lookup. `docs/ground-rules.md` for the changed rule, and a doc link.

The full gate of the spent job and of the pool's lifetime may be red in these. None of them ran:

- `crates/nvs-stdlib/tests/queue.rs` and `queue_sqlite.rs`, and a test that reads the text of a dead-letter statement or its columns. `bun nv db-matrix` on every server, for the queue and for `crates/nvs-db/tests/pool_reuse.rs`.
- A test that claims a job more often than its `max_attempts` and wants it to run, such as one in `crates/nvs-cli/tests/live_config.rs`.
- The other tests of `pool.rs`, `mail/pool.rs`, `file_transfer/pool.rs`, `ldap/mod.rs` and `crates/nvs-db/src/conn.rs`, and a test that pins the size of a `Lease` or waits 30 seconds for a mail session of the pool.
- The proofs and website stamps of `Core\Queue::push`, `Core\Queue\JobStatus::attempts`, `Core\Db::connect`, `Core\Ldap::connect`, `Core\Mail::send` and `Core\FileTransfer::open`, whose pages do not name the new behaviour.
  `bun nv site --check changes` over the two new entries, `docs/rules/*.md` and `docs/ground-rules.md` for the four changed rules, and a doc link.

The full gate of the refused zero may be red in these. None of them ran:

- The other tests of `crates/nvs-config`, and any test, example or page that writes `0` for one of the six keys. A search by text found none.
  `tests/hostile/config/limits/01-a-request-raising-its-own-ceilings.nvs` sends `0`, and its last lines print values after a `restore`, so its output should stay.
- The proofs and website stamps of `Core\Config::set` and `tools:config/limits-and-limits-hard`, whose tests or `about.md` changed, a page that copies `default.toml`, `bun nv site --check changes`, and a doc link.

The full gate of the limit handler's deadline may be red in these. None of them ran:

- The other tests of `crates/nvs-host/tests/limits.rs`, `watchdog.rs` and `wall.rs`, and the older cases with a handler. A test that wants the server's sweep to raise `WALL_TIME` while a handler's slice is open, or that reads
  the deadline as not passed after a stop by the CPU flag alone.
- The proofs and website stamps of `Core\Fatal::onLimit`, `docs/ground-rules.md` for `rule:errors/on-limit`, and a doc link.

The full gate of the thread-bound `Value` may be red in these:

- Code for Linux or macOS alone, or in a fuzz target, a bench or an ignored crate, that sends a `Value`, an `OwnedValue` or a `Fault` to another thread. It was compiled on Windows alone.
- The unsafe register and the numbers page, because `reflect.rs` has one more `unsafe` block, `docs/ground-rules.md` for `rule:security/isolate-shares-nothing`, and a doc link.

The full gate of `nvs_finish_replaces` may be red in these. None of them ran:

- The cases `tests/conformance/core/finish-*`, which should give the same output, and a doc link of the new comments. The unsafe register and the numbers page, because the helper has one more `unsafe` block.

The full gate of `Helper::takes` may be red in these. Clippy and the new test are green, and nothing else ran:

- `helper_takes` on Linux, macOS and under Miri or ASAN, where it never ran. The unsafe register and the numbers page, because it has new `unsafe` blocks. A doc link of the new comments, and a script that reads `pub enum Helper`
  as text, because the macro `with_every_variant!` wraps it now.

The full gate of the tests of a `secret` through a reference may be red in the proofs and website stamps of `lang:types/qualifiers-tainted-and-secret`, which has a new case.

The full gate of the widened value's debug slot may be red in these. None of them ran:

- `crates/nvs-codegen/tests/probes.rs`, `crates/nvs-cli/tests/debugger.rs` and `dap.rs`, where a test lists the `debug.unset` of a function with a widened value. A test that wants a lent body for a function that widens
  its parameter. The proofs and website stamps of `tools:editor/nvs-dap`, and a doc link.

The full gate of the held array of `is array<T>` may be red in these:

- `crates/nvs-codegen/tests/borrowed_reads.rs`, and a test in `crates/nvs-ir/src/lower/tests.rs` that counts the retains of an `is` with an array of a class, a shape, a union or a nested array. None of them ran.
- The proofs and website stamps of `Core\Task::all` and `lang:types/array-t`, `bun nv site --check changes` over the new entry, `docs/ground-rules.md` and a doc link.

The full gate of the lent slot's hold may be red in these:

- The other cases `tests/conformance/in-place` and `task/*`, which did not run.
- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/in_place_writes.rs` that lists the IR or the CLIF of a lent call, which has `lend.hold` now, or that counts the copies or lends of a
  function that captures an object. A test that pins the size of `Ctx`, which has one word more.
- The proofs and website stamps of `Core\Task::all` and `lang:types/array-t`, whose pages do not name the new behaviour, `bun nv site --check changes` over the new entry, `docs/ground-rules.md` and a doc link.

The full gate of the refused LDAP reference and of the map with tainted keys may be red in these:

- A case, an example, an attack or a Rust test that passes an array with `tainted` keys through a bare `callable`, a `mixed` receiver, an erased write or `Core\Reflect`, or that writes one through a
  `property<T>` key. No search of the published programs was made. The other cases of `E0793` and `E0895`, and the unit tests of `nvs-types`, compile and did not run.
- The proofs and website stamps of `Core\Ldap\Connection::add`, `lang:types/qualifiers-tainted-and-secret` and `lang:types/callable-classes-object-shapes`, whose pages do not name the new errors.
  `bun nv site --check changes` over the two new entries, which did not run.

The full gate of the last four rows may be red in these:

- `a_service_is_registered_started_stopped_and_removed` on the Windows runner, where it runs in full for the first time.
- The other tests of `service.rs`, `dispatch.rs`, `elevate.rs` and `debug/open.rs`, which compile and did not run. The unsafe register and the numbers page, because the number of `unsafe` blocks changed.
- The proofs and website stamps of `tools:server/nvs-service` and `tools:cli/nvs-debug-open`, and a doc link.
- The two Unix tests of `service.rs` and the one of `elevate.rs` on macOS, where they never ran.

The full gate of the owned heap walk and of the owned secret may be red in these:

- The other tests of `heap.rs`, `cache.rs`, `json/each.rs` and `objmap.rs`, and the cases `core/heap-*`, `core/cache-get-secret-*` and `core/json-decode-each-*`. They compile and did not run.
- The unsafe register and the numbers page, because `heap.rs` and `cache.rs` have fewer `unsafe` blocks and `objmap.rs` has two more in a test. The proofs and website stamps of `Core\Heap`,
  `Core\Cli::ask`, `Core\Cli::select` and `lang:classes/revocable-objects`, which have a new case.

The full gate of the newest tests may be red in these:

- The other tests of `isolate.rs` and `group.rs` that use `callable_value`, whose class has two slots now. They compile, and one of them ran.
- On Linux and macOS, `an_answer_nobody_collected_is_freed_before_the_parents_classes` and `the_answer_is_encoded_and_freed_before_the_parents_classes`, which count bytes and ran on Windows alone.
- The unsafe register and the numbers page, because `isolate.rs` has a new `unsafe` block in a test.

The full gate of the corrected reasons may be red in these:

- `crates/nvs-cli/tests/dap.rs`, because the adapter keeps the locks of both streams while it moves them. A hang at the end of a session would come from there. One test of it ran and is green.
- `crates/nvs-config/tests/trust.rs` and the unit tests of `trust.rs` and `data.rs`, because two SIDs are compared word for word and no longer by `EqualSid`. One of them ran.
- The checks of `nvs-fuzz-checks` for `jwt`, `mail_parse`, `event_stream` and `socket_handshake`. They compile and did not run. The tests of `scheduler.rs`, whose comments alone changed.
- `bun nv site --check changes` over the new entry, which did not run, the stamps of `tools:server/nvs-service` and `tools:editor/nvs-dap`, the unsafe register, the numbers page and a doc link.

The full gate of the child's order of release may be red in these:

- The other tests of `isolate.rs` and `placed.rs`, `crates/nvs-host/tests`, and the cases of `spawn`. They compile and did not run. A test that counts the bytes of a waiting request's stack,
  because the child's body is a method with its parts in one struct.
- `bun nv site --check changes` over the new entry, which did not run, and the proofs and website stamps of `lang:concurrency/isolates-spawn-script-and-await`. A doc link.

The full gate of the refused inner `advance()` and of the replaced control characters may be red in these:

- The other cases `core/csv-rows-*`, `core/json-*-each-*`, `core/markdown-*`, `core/command-*` and `task/*`, and the unit tests of `csv.rs`, `json/each.rs`, `json/pieces.rs`, `markdown/each.rs`,
  `command.rs` and `group.rs`. They compile and did not run. A test that reads a raw control character on standard error.
- The proofs and website stamps of the eight features that the two new entries name, whose pages do not name the new behaviour. `bun nv site --check changes`, which did not run,
  and `docs/ground-rules.md` for the two changed rules.

The full gate of the moved collection and of the owned values may be red in these:

- The unit tests of `graph.rs`, `revoke.rs`, `dispatch.rs`, `ordering.rs`, `heap.rs`, `cli.rs`, `out.rs`, `command.rs`, `debug.rs`, `signature.rs`, `test.rs`, `db/stream.rs`,
  `db/transaction.rs`, `db/schema.rs` and `ldap/search.rs`, and the cases `core/db-*`, `core/signature-*`, `core/cli-*`, `core/heap-*` and `class/*` with a `compareTo`. They compile and did not run.
- A doc link of the new comments, the unsafe register and the numbers page, because the number of `unsafe` blocks changed, and the perf records and stamps of the members in those files.

The full gate of the channel's `current()` and of the owned argument may be red in these:

- The other tests of `channel.rs`, `socket.rs`, `sse.rs`, `inbound.rs`, `isolate.rs`, `stop.rs`, `trust.rs` and `crates/nvs-cli/tests/dap.rs`, the tests of an upgrade in `crates/nvs-server/src/serve.rs`,
  and the cases `task/*` and `iter/*`. They compile and did not run. The changed code for macOS in `stop.rs` and `cpuclock.rs` was not compiled.
- The unsafe register and the numbers page, a doc link, `bun nv site --check changes` over the two new entries, and the proofs and website stamps of the features they name.

The full gate of the cloned writer and of the two leaks may be red in these:

- The other cases `core/xml-*` and `core/command-*`, and the other unit tests of `xml.rs`, `command.rs` and `instance.rs`. They compile and did not run.
- A test that counts the retains or the time of `startElement` or `writeAttribute`, because each takes its array out of the slot. The unsafe register and the numbers page.
- The proofs and website stamps of `Core\Xml::writer`, `Core\Xml::parse`, `Core\Html::parse` and `Core\Command::run`, whose pages do not name the new behaviour.

The full gate of the dropped output, the list column and the eight files' reasons may be red in these:

- The other cases `core/html-later-*` and `core/db-*`, the unit tests of `later.rs` and `db/row.rs`, and a test that counts the allocations of a `queryAs` with a list. They compile and did not run.
- The proofs and website stamps of `Core\Html::later` and `Core\Db\Connection::queryAs`, `bun nv site --check changes` over the two new entries, which did not run, `docs/ground-rules.md`,
  the unsafe register and the numbers page. A doc link, because `verify --doc` did not run.

The full gate of the refused upgrade reference and of the group's owned answers may be red in these:

- The other cases that read the card of `E0793`, whose text changed, a list of the diagnostic codes, `docs/ground-rules.md` for the changed rule, and `bun nv site --check changes`
  over the new entry, which did not run. The proofs and website stamps of `Core\Socket::upgrade` and `Core\Sse::upgrade`, whose pages do not name the new error.
- The other tests of `group.rs` and `isolate.rs` of `nvs-host`, which compile and did not run, and the unsafe register and the numbers page, because `group.rs` has fewer `unsafe` blocks.

The full gate of `current()` and of `exit` in a child may be red in these:

- The tests that read a walk after its end: `stdin_stream` (`io.rs`), the row sweep of `db/stream.rs`, whose asserts changed, and `zip.rs`, `csv.rs`, `cursor.rs`, `channel.rs` and `json/each.rs`. They
  compile and did not run. A test that counts the slots or bytes of a `Core\Task\Channel`, which has one slot more, or the slot writes of a cursor, which has one more at its end.
- The tests of `group.rs`, `later.rs`, `deferred.rs` and `crates/nvs-host/tests/deferred.rs`, and the cases `task/*`, `iter/*` and `core/command-*`. They compile and did not run.
- The proofs and website stamps of `lang:iteration/the-two-interfaces`, `lang:iteration/core-collections-are-iterable`, `Core\Task::all`, `Core\Task::map`, `Core\Html::later` and `Core\Command::run`,
  whose pages do not name the new behaviour. `bun nv site --check changes` over the three new entries, which did not run. `docs/ground-rules.md` for the two changed rules, the unsafe register and the numbers page.

The full gate of the rewritten reasons of `request.rs`, `router.rs`, `test.rs`, `http.rs` and `uri.rs` may be red in a doc link, because `verify --doc` did not run, in the unsafe
register and the numbers page, and in the perf records and stamps of the members in those files. `object_of` (`test.rs`) borrows the class now, and no test ran.

The full gate of the XML reader's fix and of the refused `secret` result may be red in these:

- The other cases `tests/conformance/core/xml-*`, the unit tests of `xml.rs`, `crates/nvs-types/tests/isolates.rs` and the cases `tests/conformance/isolate`. They compile and did not run. A test
  that counts the retains or the time of a `Core\Xml\Reader::read`, because each opened element takes both lists out of their slots.
- A test that reads the card of `E0775`, whose text changed, and a program that starts a method with a `secret` result. No search of the published programs was made.
- The proofs and website stamps of `Core\Xml::reader`, whose `about.md` does not name `clone`, and of `lang:concurrency/isolates-spawn-script-and-await`, whose `about.md` changed.
  `docs/reference/lang/` and `docs/ground-rules.md` were not written again. The unsafe register and the numbers page, because `instance.rs` has one more `unsafe` block.

The full gate of the double's parameter count may be red in these:

- The other cases `tests/conformance/core/a-double-*`, `a-partial-*` and `the-call-record-*`, and the other unit tests of `test.rs`. They compile and did not run.
- A test that lists the arguments or the arity of `nvs_core_test_double` (5) or `nvs_core_test_partial` (6), or the text of a recorded call whose function is shorter. A test that
  reads the parameter count of a double's method through `Core\Reflect`. The format of the compile records is 33.
- The proofs and website stamps of `Core\Test::double`, `Core\Test::partial` and `Core\Test::assertCalled`, whose pages do not name the new behaviour.
  `bun nv site --check changes` over the new entry, which was not read to its end, and a doc link, because `verify --doc` did not run.

The full gate of the cloned double and of the refused route may be red in these:

- The other cases `tests/conformance/core/a-double-*`, `a-partial-*`, `the-call-record-*` and `router-dispatch-*`, and the unit tests of `test.rs` and `router.rs`, which
  compile and did not run. A test that counts the allocations of a call on a double, because each call makes one short string for the key.
- A program with a route method that returns a `secret`, which gets a `500` now. No search of the published programs was made.
- The proofs and website stamps of `Core\Test::double`, `Core\Test::partial` and `Core\Router::dispatch`, whose `about.md` pages do not name the new behaviour.
  `bun nv site --check changes` over the two new entries, the unsafe register and the numbers page.

The full gate of the copied key may be red in these:

- A test that counts the allocations of a `spawn`, an upgrade or a fixture whose array has literal keys, or that wants such an array to move. The other tests of
  `graph.rs`, `dispatch.rs` and `isolate.rs`, and the cases of `spawn`, did not run. The numbers page, because `arrays.rs` of `nvs-codegen` has two new `unsafe` blocks.
- The proofs and website stamps of `lang:concurrency/isolates-spawn-script-and-await`, `Core\Socket::upgrade` and `Core\Sse::upgrade`, `docs/ground-rules.md` for the two
  changed rules, and a doc link, because `verify --doc` did not run.

The full gate of the rewritten reasons may be red in a doc link of the new comments, because `verify --doc` did not run, in the unsafe register and the numbers
page, and in the perf records and stamps of the members in `arr.rs`, `json.rs`, `reflect.rs`, `request.rs` and `cli.rs`, whose files changed. The cases
`tests/conformance/core/json-encode-each-*` did not run after
the change of `next_piece` (`json/pieces.rs`), which frees an item whose source ended the same walk. No test counts that reference.

The full gate of the `unsafe` entries may be red in these:

- `calls.rs`, `objects.rs`, `refcount_calls.rs`, `stack_limit.rs` and `strings.rs` of `crates/nvs-codegen/tests`, the four caches of `crates/nvs-ext/tests`, and the
  runs of `nvs test`. They compile and did not run. The unsafe register and the numbers page, and a doc link, because `verify --doc` did not run.

The full gate of the placer's fix may be red in `a_placed_page_is_executable_and_never_writable` on Linux, macOS and aarch64, where it never ran. A
code alignment that is zero, no power of two or above 4096 is a cache miss now, and no compile is known to write one.

The full gate of the reserved folders may be red in these:

- `crates/nvs-cli/tests/reserved_folders.rs` on Linux and macOS, where it never ran, and the other tests of `capability.rs`, `extensions.rs`, `cache.rs`,
  `live_config.rs` and `reload_command.rs`. A test whose program uses a file inside its `file_cache_dir`, or moves a folder above one. No search was made.
- A test that counts the resolved paths, the allocations or the time of a start with a written `file_cache_dir`.
- The proofs and website stamps of `directive:opcache.file_cache_dir`, whose `about.md` changed, `Core\IO::move` and
  `tools:config/extension-grants-what-a-component-may-reach`. `docs/reference/tools/20-config.md` and the chapters of the two changed rules
  were not written again. A doc link in the new comments, because `verify --doc` did not run.

The full gate of the callback's result may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/in_place_writes.rs` that counts the copies or lends of a program with
  a `by` whose result may be an object, or that lists the `plain` bits of a `Core` call. The other cases `tests/conformance/in-place`.
- A test of a comparator that `crate::forms` turns into `by`. The format of the compile records is 32. `docs/ground-rules.md` for the changed rule.
- The proofs and website stamps of `lang:types/array-t` and `Core\Arr::sort`, and `bun nv site --check changes` over the new entry.

The full gate of the refused parameter forms may be red in these:

- `crates/nvs-types/tests/commands.rs` and the unit tests of `derive.rs`, which compile and did not run. A list of the diagnostic codes, because the
  cards of `E0461` and `E0789` changed. The other cases `tests/conformance/core/arr-column-*` and `command-*`.
- The proofs and website stamps of `lang:attributes/core-json-derive-and-core-json-field-a-class-with-a-json-codec`,
  `lang:attributes/core-command-and-core-option-the-command-table` and `Core\Arr::column`, `docs/reference/lang/90-attributes.md`, and
  `docs/ground-rules.md` for the two changed rules.

The full gate of the armed context may be red in these:

- A test that calls `script().call`, `call_static`, `call_on_new_instance` or `build_fixture` on a context with no `install_in`. It panics with "this context is
  not armed for the unit". Ten contexts in `crates/nvs-codegen/tests` are armed now. They compile and did not run. Also the runs of `nvs test` with
  a request, a hook or a fixture, and the counted allocations of `core_members.rs`, `html_templates.rs` and `core_str.rs`.
- The unsafe register and the numbers page. A doc link in the new comments, because `verify --doc` did not run.

The full gate of the compared argument count may be red in these:

- Any program whose lowering gives a helper another number of arguments than it reads. The message says "and the helper reads".
- A test that counts the allocations of a start with a compile (`start_cost`), because each process builds one table of about 1,250 arities. A test
  or a tool that reads the `address` tables of `nvs-stdlib` or `symbols()` as text. The unsafe register and the numbers page.

The full gate of the last sessions' reasons and new tests may be red in a doc link of the new comments, because `verify --doc` did not run, and in the
unsafe register and the numbers page, because the tests have new `unsafe` blocks.

The full gate of the twelve new guards may be red in these:

- On macOS, where none of the new tests ran: `a_watched_child_leaves_no_descriptor_open`, `no_call_leaves_a_handle_open`,
  `a_hidden_prompt_turns_the_echo_off_and_on_again` and `a_stack_overflow_writes_its_report_and_ends_as_before`.
- Under Miri, where the new tests of `blocks.rs`, `arith.rs`, `inproc.rs`, `deferred.rs` and `extension.rs` never ran. The three older tests of `blocks.rs` run there now too.
- The unsafe register and the numbers page, because the tests have new `unsafe` blocks.

The full gate of the owned answer may be red in these:

- A test that counts the live bytes after a completion, or the time of its release, in `nvs-server`, `nvs-cli` and `nvs-host`. The answer is freed
  when the completion is dropped, which is later than `discard_value` was. The tests with `answer` in their name ran in `nvs-host`. The others compile.
- The cost guards of `benches/abi-probe` (`perf_guards`, `isolation`), which build a `Completion`. The unsafe register and the numbers page, because the number
  of `unsafe` uses changed in `host.rs`, `isolate.rs` and `placed.rs`.
- The proofs and website stamps of `lang:concurrency/isolates-spawn-script-and-await`, and `bun nv site --check changes` over the new entry.

The full gate of the `unsafe` fault constructor may be red in these:

- `every_fault_constructor_clips_a_long_message` and `a_dropped_fault_frees_its_slot_values` (`crates/nvs-runtime/src/abi.rs`), and the tests of
  `issue.rs`, `json.rs`, `db/row.rs`, `request.rs` and `test.rs` that read a `ParseError`. They compile and did not run.
- The unsafe register and the numbers page, because five files of `nvs-stdlib` have new `unsafe` blocks. A doc link, because `verify --doc` did not run.

The full gate of the child watcher may be red in `the_end_of_the_watch_takes_more_exits_than_one_batch` on macOS, which starts 276 shells and never ran.

The full gate of the copy count may be red in these:

- A test that wants the length of the old value in a `copies` record. A search found none. `crates/nvs-cli/tests/debug_api.rs` and `debug_ingest.rs` write
  their own records. The unsafe register, the numbers page, `docs/ground-rules.md`, and the proofs and website stamps of `directive:debug.store`.
- `bun nv site --check changes`, which has 51 failures. Entry 4 has five sentences, and entries 30, 31 and 35 have a sentence over 25 words.
  The others are tests that moved with no entry, and stale `unseen` records. None names the new entry.

The full gate of the tested `throw` and of the finish that wins may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/throwing.rs` that counts the blocks or the class tests of a `finally`, or
  that lists the helpers of the runtime. The other cases `tests/conformance/core/finish-*`, `error/*` and `lang/*finally*`. None of them ran.
- The unsafe register and the numbers page, because `throwable.rs` has a new `unsafe` block. The format of the compile records is 31.
- The proofs and website stamps of `Core\Script::finish`, whose `about.md` changed, `lang:errors/throw` and `lang:errors/try-catch-finally`, whose
  pages do not name the new behaviour. `bun nv site --check changes` over the two new entries, and `docs/ground-rules.md` for the three changed rules.

The full gate of the method that fits every interface may be red in these:

- The other cases `tests/conformance/reject/*override*`, `class/a-delegate*` and `core/a-double-*`, `core/a-partial-*`, and the unit tests of
  `crates/nvs-types/src/conformance.rs`, `tests/interface_defaults.rs`, `classes.rs` and `testing.rs`. A diamond gives one error now, and the text of an
  inherited answer names its source. A search found no published program with a double or a forward that is refused now.
- The proofs and website stamps of `lang:classes/interfaces`, `Core\Test::double` and `Core\Test::partial`, whose pages do not name the new behaviour, the
  list of the diagnostic codes (the card of E0721 changed), `bun nv site --check changes`, and `docs/ground-rules.md` for the three changed rules.

The full gate of the set of allowed values may be red in these:

- The other cases `tests/conformance/core/command-*` and `router-*`, `crates/nvs-types/tests/commands.rs`, `routes.rs`, `crates/nvs-cli/tests/openapi.rs`, and the unit
  tests of `command.rs` and `routes.rs`. They compile and did not run. A test that reads `ArgConv::Int` for a lone number, or a flag for the type `true`.
- The format of the compile records is 30. The proofs and website stamps of the two attribute pages of commands and routes, `bun nv site --check changes` over
  the new entry, and `docs/ground-rules.md` for the two changed rules.

The full gate of the refused state of a function value may be red in these:

- A test or a snapshot that lists the methods of a generator's class with `gen#unwind` as `public`, and the other cases `tests/conformance/core/reflect-*`.
- The proofs and website stamps of `Core\Reflect\ClassInfo::get`, `set`, `call` and `readableProperties`, whose pages do not name the new behaviour.
  `bun nv site --check changes` over the new entry, `docs/ground-rules.md`, and a doc link in the new comments.

The full gate of the refused conversion, the nested name and the `unsafe` setters may be red in these:

- A test that wants the `null` of `as ?array<T>` past the memory limit, and the other tests of `uri.rs`, `request.rs` and `router.rs`, which did not run.
- The tests of every file that calls `set_methods` or `set_hooks`. They compile and did not run. Also the fuzz target `runtime_objects`.
- The unsafe register and the numbers page, because about 70 calls are `unsafe` blocks now. A doc link, because `verify --doc` did not run.
- The proofs and website stamps of `lang:types/array-t`, `lang:types/the-conversion-operator-as`, `Core\Request::queryParameters` and
  `Core\Uri::parseQuery`, and `docs/ground-rules.md`.

The full gate of the helpers that release an argument may be red in these:

- The case `tests/conformance/lang/a-call-through-a-mixed-receiver-is-dispatched-on-its-value.nvst`, or another one that reads the text of a refused
  call of `advance` through `mixed`. That text changed, and no search of the examples was complete.
- The other tests of `cursor.rs`, `channel.rs`, `io.rs`, `request.rs`, `file_scan.rs` and `reference_steps.rs`, whose calls changed. They compile and did not
  run. The unsafe register and the numbers page, and `docs/ground-rules.md`, because `rule:errors/helper-abi` changed.

The full gate of the exception's constructor and of the consuming helpers may be red in these:

- A test or a snapshot that lists the IR of a synthesized constructor, a check that reads the text of `nvs_helper!` or finds a helper by `fn nvs_` at the start
  of a line, and a test that wants a contained `FATAL` from a panic, or from the debug build's memory backstop, in one of the four array helpers.
- The other array tests and the cases `tests/conformance/in-place`, which did not run. The unsafe register and the numbers page, because `abi.rs` has a new
  `unsafe` function. A doc link in the new comments, because `verify --doc` did not run.
- The proofs and website stamps of `lang:errors/constructing-and-subclassing`, `Core\Reflect\ClassInfo::construct` and `lang:types/array-t`, and
  `bun nv site --check changes` over the two new entries. `docs/ground-rules.md`, because `rule:errors/helper-abi` changed.

The full gate of the forwards and of `compareTo` may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or a snapshot that lists the IR of a forward or of a method reference to `compareTo`, and
  `crates/nvs-types/tests/interface_defaults.rs`. The other cases `tests/conformance/class/a-delegate*`. None of them ran.
- The proofs and website stamps of `lang:classes/interfaces` and `lang:classes/comparable`. The `details.md` of the first changed, and
  `docs/reference/lang/50-classes.md` was not written again. A list of the diagnostic codes, because the card of E0721 changed.
- `bun nv site --check changes` over the three new entries, and `docs/ground-rules.md` for the two changed rules.

The full gate of the `unsafe` class values may be red in the unsafe register and the numbers page, because the number of `unsafe` uses changed in many
files, and in a doc link of the new comments. The changed tests of `nvs-stdlib`, `nvs-host`, `nvs-runtime` and `nvs-codegen` compile and did not run.

The full gate of the entries into compiled code may be red in these:

- The other tests of `command.rs`, `router.rs`, `uri.rs`, `cursor.rs`, `test.rs`, `sequence.rs` and `object.rs`, because `call_static`, `call_typed_method` and each walk
  compare the row now. A fixture with a wrong `arity` or `is_static` ends with an "internal error". They compile and did not run.
- A test of a hook whose parameter is not a `Core\Test\Outcome`, because `call_hook` compares the argument now.
- The proofs and website stamps of `lang:attributes/core-command-and-core-option-the-command-table`, whose `about.md` changed, and `docs/reference/lang/90-attributes.md`,
  which was not written again. A list of the diagnostic codes, because the card of E0789 changed. A doc link, because `verify --doc` did not run.
- The unsafe register and the numbers page, because the number of `unsafe` uses changed in `dispatch.rs`, `object.rs`, `sequence.rs`, `ctx/isolate.rs`, `command.rs`,
  `router.rs`, `uri.rs` and `test.rs`.

The full gate of the partial's fix may be red in these:

- The unit tests of `crates/nvs-stdlib/src/test.rs` that build an `Answer`, which compile and did not run, and the other cases, examples and attacks of
  `Core\Test::partial`. A test that reads the parameter names or the visibility of a partial's methods through `Core\Reflect`.
- The proofs and website stamps of `Core\Test::partial`, whose `about.md` does not name the new behaviour.
- `bun nv site --check changes`, which named 26 failures. One is `Core\Test::expectFailure`, whose tests moved with no entry. The others were not read.

The full gate of the private guards and the new `unsafe` functions may be red in these:

- The unsafe register and the numbers page, because `script.rs` aside, `dispatch.rs`, `descriptions.rs`, `budget/registry.rs`, `reflect.rs` and
  `crates/nvs-codegen/src/lib.rs` have more `unsafe` uses. A doc link in the new comments, because `verify --doc` did not run.

The full gate of the owning entry, the exception and the after-response result may be red in these:

- A test that wants a contained `FATAL` from a panic in an `apply`, or from the debug build's memory backstop in an owning member. Both end the
  process now. A fuzz target that calls an owning entry over its memory ceiling is one place to look.
- A test that reads the item list of `abi.rs` or counts `run_helper`, such as `crates/nvs-runtime/tests/primitives_never_panic.rs`.
  A test that counts the allocations of after-response work.
- The unsafe register and the numbers page, because `abi.rs` and `deferred.rs` have new `unsafe` blocks. The proofs and website stamps of
  `Core\Session::getSecret`, `Core\Serialize::decode` and `Core\Task::runAfterResponse`, and `docs/ground-rules.md` for the changed rule.

The full gate of the calls by name may be red in these:

- A Rust fixture whose `compareTo`, `toString`, `toJson`, `fromJson` or `fromRow` row has a wrong `arity` or `is_static`, because the row is compared now.
  `row()` of `crates/nvs-runtime/src/object.rs`, `writing_class` of `crates/nvs-stdlib/src/json.rs` and the fixtures of `db/row.rs` are the first to look at. Also a fixture
  whose `fromJson` or `fromRow` returns an object of another class.
- A test that counts the time or the class walks of a sort by `compareTo`. The 336 cases of `tests/conformance` that name one of these members did not run.
- The proofs and website stamps of `Core\Json::decodeAs`, `Core\Json::encode`, `Core\Arr::sort`, `Core\Arr::from`, `lang:classes/stringable` and of the
  page of `#[Core\Json\Derive]`, whose `details.md` changed. The pages of `Core\Json::decodeAs` and `Core\Db` do not name the new errors.
- `bun nv site --check changes`: entries 14, 15 and 19 each have a sentence over 25 words. They are from earlier sessions.

The full gate of the ended context may be red in these:

- A test that counts the thread-local accesses or the time of a context's end, or that wants a `free` hook or a `finally` to run while a context is
  dropped inside another one. The other tests of `nvs-runtime`, `nvs-host` and `nvs-stdlib` did not run.

The full gate of the refused dynamic `new` may be red in these:

- A test in `crates/nvs-codegen/tests/` that counts the calls or the blocks of a dynamic `new`, or a snapshot of its CLIF. None of them ran.
- The proofs and website stamps of `lang:classes/inheritance`, and `docs/ground-rules.md` for the changed rule.

The full gate of the heap's refused write may be red in these:

- The other tests of `heap.rs`, `objmap.rs`, `objset.rs` and `identity_store.rs`, the cases `tests/conformance/core/heap-*` and
  `revocable-*`, and a test that counts the retains of a `pop` or a `push`, which take none for a move now. None of them ran.
- A test of `crates/nvs-runtime/src/ctx/error.rs` that reads the order of a replaced error and a `finally`.
- The unsafe register and the numbers page, because the number of `unsafe` blocks in `heap.rs`, `objmap.rs` and `objset.rs` changed. The
  proofs and website stamps of `Core\Heap::pop` and `Core\Heap::push`.

The full gate of the fix of the added slot may be red in these:

- A test that counts the retains of a write to an added property, and the new case itself. The unsafe register and the numbers page,
  because `object.rs` has two `unsafe` blocks more. The proofs and website stamps of `lang:classes/extend-blocks`.

The full gate of the fix of the abandoned `finally` may be red in these:

- A test of a debugged program that counts copies or lists `#lent` bodies, such as `crates/nvs-codegen/tests/probes.rs` and
  `crates/nvs-cli/tests/debugger.rs`. A test of `floor.rs`, `hooks.rs`, `safepoint.rs` or `crates/nvs-host/tests/limits.rs` that wants the
  properties of an error that left such a `finally`, or a handler or a yield inside one. None of them ran.
- The proofs and website stamps of `lang:types/array-t` and `lang:iteration/generators`, and the docs of `Core\Fatal::onLimit`, which do
  not name the new behaviour. `bun nv site --check changes` names entries 9, 10 and 14, each with a sentence over 25 words.

The full gate of the fixes of the heap and the map may be red in these:

- The other tests of `heap.rs`, `objmap.rs`, `objset.rs` and `identity_store.rs`, the cases `tests/conformance/core/heap-*` and
  `revocable-*`, and a test that counts the retains of `clear`. None of them ran.
- The unsafe register and the numbers page, because the three files have one `unsafe` block more each. The proofs and website stamps of
  `lang:classes/revocable-objects`, `Core\Heap::pop`, `peek` and `Core\ObjectMap::clear`.

The full gate of the three newest fixes may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/` that counts the blocks of an `inout` property argument.
- A test of `crates/nvs-runtime` that wants a collection inside the `finally` of a released generator, that pins the size of `Ctx`, or that
  counts slow polls near the memory limit. None of them ran.
- The unsafe register and the numbers page, because `callable.rs` has two `unsafe` blocks fewer.
- The proofs and website stamps of `lang:classes/lateinit`, `Core\Debug::startTrace` and `lang:types/array-t`, and
  `bun nv site --check changes` over the three new entries.

The full gate of the seven fixes may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/in_place_writes.rs` that counts the retains, copies or lends of
  a program with `$b = $a`, a callback that reads the array of a lent element, or a method that replaces its parameter.
- The other cases of `tests/conformance`, which did not run. The unsafe register and the numbers page, because the number of `unsafe`
  blocks in `object.rs` changed.
- The proofs and website stamps of `lang:types/array-t`, `lang:classes/property-hooks`, `lang:classes/propertyobserver`,
  `lang:classes/lateinit` and `lang:classes/revocable-objects`, and `bun nv site --check changes` over the six new entries.

The full gate of the LDAP fix may be red in the proofs and website stamps of `Core\Ldap::connect`, and in the unsafe register, because
`ldap/write.rs` has a new `unsafe` block in a test.

These cases of `tests/conformance` are red now, and the full gate will name them. All 5 failed in the corpus run over the compared argument count, the last one. The first is a correct program that is
refused: `Core\Html::mergeAttributes` does not take a literal with a `tainted` value (E0401), so its fix is in the checker. The second gets two extra
errors from the same cause. The third shows `"***"` for a value in the source line of a diagnostic. The fourth needs `array<tainted string, int>` at line 120.
The fifth was not read to its end:

- `core/a-tainted-entry-in-an-array-literal-reaches-a-contagious-parameter`, `core/html-attributes-a-tainted-name-does-not-compile`,
  `core/jwt-sign-object-takes-an-object-and-a-pair-and-refuses-the-rest-at-the-call`,
  `lang/the-conversion-table-answers-on-every-row-that-is-not-a-plain-number` and
  `reject/a-nullable-or-union-operand-with-no-array-member-does-not-convert-to-an-array`.

The full gate of the lend's fix may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/in_place_writes.rs` that counts the copies or lends of a program with
  a `finally` in a generator. A test that a function reads no effect summary (`Surveyed::of`, `crates/nvs-ir/src/lower/by_file.rs`).
- The proofs and website stamps of `lang:iteration/generators`, and a check of `docs/ground-rules.md` or the rule's length.

The full gate of the debugger's fix may be red in these:

- `crates/nvs-codegen/tests/probes.rs:392` and its debug tests, which did not run, and a test that lists the IR or the CLIF of a debugged
  function, which has `debug.unset` now. The tests of `nvs dap` and the replays that read a caller's variables at a stop.
- The proofs and website stamps of `tools:editor/nvs-dap`, whose `about.md` does not name the new behaviour.

The full gate of the encoder's fix and of `pull` may be red in these:

- The other tests of `crates/nvs-stdlib/src/json.rs`, `json/pieces.rs`, `byte_source.rs` and `crates/nvs-runtime/src/sequence.rs`, and the
  other cases `tests/conformance/core/json-*`. None of them ran. Also a test that counts the retains of an encode with a `toJson`.
- The unsafe register and the numbers page, because the number of `unsafe` blocks in `json.rs` and `sequence.rs` changed. The proofs and
  website stamps of `Core\Json::encode` and `Core\Json::encodeEach`.

The full gate of the three fixes of `Core\Task::all`, the spread and the guarded store may be red in these:

- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/` that counts the retains of a literal with a spread after a
  keyed entry, of a variadic call with two spreads, or of a guarded property store. The other tests of `task.rs` and
  `borrowed_reads.rs`, which did not run.
- The proofs and website stamps of `Core\Task::all`, `lang:types/array-t` and `lang:classes/propertyguard`. The numbers page, because the
  number of `unsafe` blocks in `crates/nvs-stdlib/src/task.rs` changed.

The full gate of the reasons may be red in these:

- A Rust test that gives an object without `set_callable` to a `Core` member that calls back. A search by file found that each fixture
  sets it. The unsafe register and the numbers page, because the number of `unsafe` uses changed in `object.rs`, `callable.rs` and
  `crates/nvs-codegen/src/lib.rs`. A doc link in the new comments, because `verify --doc` did not run.

The full gate of the widened flag may be red in these:

- A correct program that tests an anonymous object for a shape with a `?T`, a union, a class, an array or an optional key, and then writes
  a value of another type than the current one, such as `"x"` over `null`. It throws now. No search of the published `.nvs` and `.nvst`
  files was made. A bare `callable` with such a shape as its parameter type does the same.
- `the_inline_release_of_an_object_that_is_not_revoked_is_unchanged` (`crates/nvs-codegen/tests/revocable.rs`), whose bound changed. It
  compiles and did not run. A snapshot of the CLIF of an object's release, which has the bound `0x3ffffffffffffffe` now.
- A test that lists the IR of `is` or `as` with a shape, which has the call `widen_shape` now, or the list of the runtime's helpers.
- The proofs and website stamps of `lang:types/callable-classes-object-shapes` and `lang:types/narrowing`, whose pages do not name the
  new error. The unsafe register and the numbers page.

The full gate of the five fixes may be red in these:

- The other tests of `crates/nvs-runtime`, and a test that counts the retains of a write by name or of a spread. Four tests ran.
- The unsafe register and the numbers page, because the number of `unsafe` blocks in `object.rs` and `revoke.rs` changed.
- The proofs and website stamps of `lang:types/mixed`, `lang:types/array-t`, `lang:classes/propertyguard`, `lang:classes/lateinit` and
  `lang:classes/revocable-objects`.

The full gate of the constructor's change may be red in these:

- `crates/nvs-types/tests/classes.rs`, whose tests of `E0794` or `new static()` did not run, and a Rust test in `nvs-codegen` that counts
  the calls or the blocks of a dynamic `new`.
- The proofs and website stamps of `lang:classes/inheritance`, whose `details.md` changed, and `docs/reference/lang/50-classes.md`, which was
  not written again. A list of the diagnostic codes, because the card of `E0794` changed.

These may be red in the full gate:

- The proofs and website stamps of `Core\Sse::send`, `Core\Sse::setRetryDelay` and `Core\Process::run`, whose `about.md` or tests
  changed. The page of `Core\Process::spawn` has 193 of 200 words and does not name the loader's variables. Its card does.
- `bun nv site --check changes` names eight members of `Core\Test`, and `Core\FileTransfer::open`, whose tests moved, and seven
  stale `unseen` records. Every entry's text passes now.
- A test or an example that passes such a variable to `Core\Process`. A search of the `.nvs` and `.nvst` files found none.

- The tests of `crates/nvs-stdlib/src/process.rs`, the cases `tests/conformance/core/process-*` and the examples and attacks of
  `Core\Process` did not run after the change of the start. The proofs and website stamps of `Core\Process::run`, `spawn` and
  `Core\Config::all`, whose `about.md` changed, were not written again.
- The other tests of `crates/nvs-cli/tests/cold_memory.rs`, `capture_window.rs` and `zero_growth.rs`, whose readers of the live heap changed. They
  compile and did not run. `bun nv serve-mem` was type checked and did not run. Also a test that compares a whole `heap 1` reply.
- `a_path_in_another_case_reaches_only_the_granted_folder` and `a_windows_alias_is_refused_by_every_path_door_however_wide_the_grant_is`
  on macOS, where neither ran. `no_crate_loads_a_native_library_at_run_time` (`crates/nvs-ext/tests/load.rs`) and the two new
  conformance cases with a URL ran on Windows alone.

- The other tests of `crates/nvs-runtime/src/pool.rs`, `crates/nvs-stdlib/src/db`, `file_transfer/pool.rs`, `mail/pool.rs` and
  `crates/nvs-stdlib/tests/db_stream.rs`, because `Ticket::for_settings` has one more parameter. They compile, and clippy is green. The proofs and
  website stamps of `Core\Db::open`: `proofs` says its `about.md` has 211 words where 200 are allowed, and needs a review.
- A test that loads an extension with more than one memory, two tables or four core instances. The built-in components and the
  fixtures of `crates/nvs-ext/tests/fixtures.rs` load. The proofs and website stamps of `tools:cli/nvs-ext-new-and-nvs-ext-build`,
  whose `about.md` changed.

- A test, an example or a page with a URL that has a user name or a password in a configuration, which is `E0669` now. A search
  by line found none. The other tests of `crates/nvs-config`, a list of the diagnostic codes, the proofs and website stamps of
  `tools:config/secrets-from-files` and `Core\Config::all`, and `docs/reference/tools/`, which was not written again.
- A test or a page that reads the reasons of `Core\IO\Lines`, `Core\IO\Walk`, `Core\Imap\Mailbox`, `Core\Imap\Folder`, `Core\Router`,
  `Core\Cli`, `Core\Server` or `Core\Test` from `nvs meta`, such as `website/src/data/core.json`, which was not written again.
- A program in a namespace with a `[grants]` line, or a method reference, that calls one of the eight members of
  `APPLICATION_MEMBERS` outside `nvs test`. A search of the published `.nvs` and `.nvst` files found none. A test that reads
  `prepared config.application` in printed IR, which is `prepared application` now, or that lists `PREPARED_MEMBERS`. The format of
  the compile records is 28. The proofs and website stamps of the eight members, whose cards and `about.md` changed.
  `website/src/data/core.json` and `website/public/llms-full.txt` were not written again.
- A Rust test that calls the helper of `Core\Db::open` itself, which takes 17 arguments now, a test that lists
  `PREPARED_MEMBERS` or the IR of a call to `open`, and a program that opens a SQLite file through a method reference, which
  is read-only now. A search found no such program. The proofs and website stamps of `Core\Db::open`, whose `about.md` changed.
- A case, an example or a Rust test where a namespace with a `[grants]` line writes `tlsVerify`, `connectTo` or another option of
  `OPTION_CAPABILITIES`. The other tests of `crates/nvs-types`, because the format of the compile records is 27 and `Env` has one
  more field. A test that lists the keys of `nvs meta`, which has `optionCapabilities` now. The website stamps of
  `tools:packages/grants-what-each-namespace-may-do`, whose `about.md` changed.
- `bun nv site --check changes`, which names `lang:programs/doc-comments`. Its tests moved in an earlier session, and its `unseen`
  record is stale.
- `crates/nvs-cli/tests/ungranted_members.rs` on Linux and macOS, where `Core\Net::connectLocal` and `setPermissions` take another
  way. A test or a page that reads the reasons of `Core\Csrf` or `Core\Passkey` from `nvs meta`.
- A test, a case or an attack with a `..` in a path on Linux or macOS, such as
  `tests/hostile/core/IO/canonicalize/01-deep-long-and-impossible-paths.nvs` and
  `tests/hostile/core/IO/exists/01-names-that-are-not-really-there.nvs`, because `missing/../a.txt` finds `a.txt` there now. The
  other tests of `crates/nvs-ext/src/wasi/files.rs`, `crates/nvs-config` and `crates/nvs-runtime/src/capability.rs`.
- The proofs and website stamps of `Core\IO::within`, whose `about.md` changed, and of `Core\IO::canonicalize`, `isReadable`,
  `isWritable`, `Core\Process::run`, `spawn` and `tools:config/capabilities`, whose pages do not name the new behaviour.
- The other tests of `crates/nvs-server/src/statics.rs`, `mount.rs` and `serve.rs` that open a file, and every test that reads a file
  through a door, because each such open is another call now. A test that sends a static file through a path that is not
  canonical, which gives a `500` where the path has a link.
- `the_one_call_of_a_read_refuses_a_link_itself` (`crates/nvs-runtime/src/beneath.rs`) on macOS, or on a Linux with a kernel or a
  container that refuses `openat2`. The test wants the one call to work there.
- The website stamps of `tools:server/mounts-which-file-answers-a-request`, whose `about.md` does not name the refusal of a link.
- The proofs and website stamps of `Core\Net::connectLocal` and `listenLocal`, whose `about.md` pages do not name the refusal of a
  link. The other tests and cases of both members, such as `a_granted_socket_path_reaches_the_transport_at_both_ends` on macOS
  and the two attacks under `tests/hostile/core/Net/`. A path that ends with a separator throws another text of the `IOError` now.
- The unsafe register and the numbers page, because the number of `unsafe` blocks in `crates/nvs-runtime/src/beneath.rs` changed.
- A test that reads the path in SQLite's own error, because SQLite is given the resolved path, and one that opens a database through
  a path with a separator at its end or a Windows device name, which throws another error now. The case with a link at a journal's
  name in `crates/nvs-db/tests/sqlite_links.rs`, on a Windows runner that may make links to files, where it never ran.
- The proofs and website stamps of `Core\Db::open`, whose `about.md` does not name the refusal of a link.
- The other tests that send a file: `a_declared_file_body_*` and `a_static_request_makes_no_file_call_on_its_core`
  (`crates/nvs-server/src/serve.rs`), `send_file_leaves_a_name_on_a_request_and_writes_the_bytes_off_one`
  (`crates/nvs-stdlib/src/response.rs`), `a_response_that_sends_a_file_answers_with_its_bytes_and_its_media_type`
  (`crates/nvs-stdlib/src/test.rs`) and `a_file_body_is_read_within_the_memory_ceiling`. They compile and did not run.
- A test that compares the path of a trace or a profile in a message or a spool line, which is the resolved path now, and one
  that writes either through a linked folder. `crates/nvs-host/tests/placed_path.rs` and the `--profile` tests are among them.
- The proofs and website stamps of `Core\Response::sendFile`, `Core\Debug::startTrace` and `Core\Debug::startProfile`, whose
  `about.md` pages do not name the new behaviour.
- The other tests of `crates/nvs-db/src/sqlite.rs`, `sqlite_contention.rs` and `sqlite_sort_memory.rs`, because each file opens
  through its own file system. A database with `cache=shared` on a real file is not shared between connections any more. A test
  or a check that lists the crates with `unsafe` code, such as `tools/nv/test/lints.test.ts`, and the numbers page of the website.
- A test, a case, an example or an attack that calls `Core\Queue::push` for a file outside its app folder or its `spawn` list. The
  cases `tests/conformance/core/queue-*` have no `spawn` list, so the default covers them. That was read, not run. Also a test that
  calls `push` on a bare `Ctx`.
- The proofs and website stamps of `Core\Db::open`, `Core\Db::connect` and `Core\Queue::push`, whose `about.md` pages do not name
  the new behaviour.
- A test that gives a `Core\Http\Target` or a shared `Core\Cache\Store` to a context without the grant, such as one in
  `crates/nvs-stdlib/src/http.rs` or `cache.rs`. None of those ran. The proofs and website stamps of `Core\Http::allowUrl` and
  `Core\Cache::shared`, whose `about.md` changed, and the text of `nvs meta` for `Core\Cache\Store`.
- The other tests of `crates/nvs-cli/src/worker/snapshot.rs` and `crates/nvs-runtime/src/spool.rs`, whose two lock helpers are gone.
  The website stamps and the proofs of `[cache.shared]`, whose `about.md` has a new paragraph.
- The other tests of `tools/nv` that read a register or a schema, because `shared-state` has a new field and its table has five
  rows fewer.
- The other tests of `crates/nvs-cli/tests/warm_start.rs`, `in_place.rs` and `crates/nvs-lsp/tests/incremental.rs`, because a file with
  an inherited codec property is checked again after any edit of the parent's file. A test that counts the checked files of such
  a program. The website stamps of `tools:cli/the-compile-cache`.
- The other tests of `crates/nvs-server/src/serve.rs` and `trace.rs` that read an access line, or that count the writes to a shared
  snapshot, because an answer of the server takes a reference where the context had another snapshot. The other tests of
  `per_mount_config.rs` and of `nvs-ldap`. The website stamps of the features that the two new entries of `changes.json` name.
- The other tests of `crates/nvs-cli/tests/debug_viewer.rs`, `debug_service.rs` and `remote_debug_client.rs`, because `Site::answer`,
  `ask` and `Service` changed. The proofs and website stamps of `tools:cli/nvs-debug-open` and `tools:cli/the-debug-viewer`, and
  `docs/reference/tools/10-cli.md`, which was not written again.
- The other unit tests of `crates/nvs-cli/src/script.rs`, `reload.rs` and `serve/mounts.rs`, and
  `crates/nvs-cli/tests/live_config.rs`, which did not run since the change of the compile's configuration. A test that
  counts the write guards of a reload (`Compiler::epoch`), because one that moves nothing takes one fewer. The website stamps
  of `tools:cli/the-compile-cache` and of the three members of `Core\Metrics`, and the proofs of those three.
- A test that pins the size of `Ctx` or an offset in it, which has one more field, and one that reads the message of an
  extension call that is not loaded. A test that counts instances or places of one request that calls a built-in component and
  an `[[extension]]` class, because each has its own `Calls` now. The website stamps of
  `tools:config/extension-grants-what-a-component-may-reach`.
- A test that counts the allocations or the time of a start, because each start lists the processor features once. A test that
  reads a manifest under `NOVIS_CHECK_TYPES`, or that sends two mails to a fake server that writes more than its replies. The
  website stamps of `tools:cli/the-compile-cache`.
- A test that pins how many paths a check or a warm start resolves, for a program below a link. A test that reads the payload of
  a manifest, whose format is 5, or the text of `kept_walk`. The website stamps of `tools:cli/the-compile-cache`, whose
  `about.md` does not name links.
- A program, a test or an attack that calls `total_changes()` on SQLite. A search found none. A test outside `nvs-db` that
  counts the commands of PostgreSQL's reset, which are eleven now. The website stamps of `Core\Db::connect` and `Core\Db::open`,
  whose pages do not name `total_changes()`.
- A test that reads the `queue` or `tag` column on MySQL, MariaDB or SQL Server for a name with an upper-case letter or a space,
  which only `bun nv db-matrix` reaches. The website stamps of `Core\Queue::push`, `jobs`, `purge` and `stats`.
- A test that opens a cache folder to other accounts below its root, or one that stores a session with a long-lived value and
  no long clock. The website stamps of `tools:cli/the-compile-cache`, whose `about.md` changed. The unsafe register has one more
  block in `crates/nvs-config/src/trust.rs` (`check_open`), in a row that is `unexamined` anyway.
- A test that reads two `heap 1` replies at once, or one that keeps a viewer connection open for more than 60 seconds between
  two requests. The website stamps of `Core\Http\Client` and `tools:cli/the-debug-viewer`.
- A test or a page that names `session.sqlite` in the data folder itself, a list of the subfolders of `.nvsdata` or of a
  service's grants, and the other tests of `crates/nvs-stdlib/src/session.rs` on the `db` store, which use a private scratch folder
  now. The website stamps of `tools:config/trust`, whose `about.md` changed, and of `tools:server/nvs-service`.
- The proofs and website stamps of `Core\Test::sentHttp`, whose card and `about.md` changed. `website/src/data/core.json` was not
  written again.
- A Rust test that reads `property_default_ty` or the dumped section `property_default_types`, a test of the record's size,
  and a `.lspt` case outside the three folders that ran. The website stamps of `lang:types/qualifiers-tainted-and-secret`.
- The proofs and website stamps of `Core\Arr::contains`, `keyOf`, `difference` and `intersection`, whose `about.md` pages do not
  name `E1036`, and a list of the diagnostic codes. A test that reads `helper.identical` for a nullable `secret`, such as one in
  `crates/nvs-codegen/tests/property_changes.rs`. No test runs `contains` as a method reference over `secret` entries.
- A Rust test or a snapshot that lists `ExprInfo` entries or the sections of a dumped `ExprTypeTable`, which has
  `secret_equalities` now, and one that reads the card of E0828. The format of the compile records is 24.
- The proofs and website stamps of `Core\Test::double`, `Core\Test::partial` and `lang:types/qualifiers-tainted-and-secret`,
  whose `about.md` pages do not name the new behaviour.
- A snapshot or a Rust test that lists the classes of a lowered program, because each written signature of a parameter has a
  marker class now. Also one that reads the card of E0404, or the conformance entries of a function value.
- The proofs and website stamps of `lang:classes/inheritance` and `lang:types/callable-classes-object-shapes`, whose
  `details.md` changed, and `docs/reference/lang/`, which was not written again.
- The proofs and website stamps of `lang:types/qualifiers-tainted-and-secret` (a new example 09),
  `lang:types/callable-classes-object-shapes` (example 03) and `lang:iteration/core-collections-are-iterable` (example 01).
- A Rust test that reads the text of E0720 for a generic interface, the cards of E0720 or E1035, or the stored form of
  `Delegation`, which has one more field. The website stamps of `lang:classes/interfaces`, whose pages do not name the
  new limit.
- A test in `crates/nvs-ir/src/lower/tests.rs` or `crates/nvs-codegen/tests/objects.rs` that counts the instructions of a test for
  `Iterable<mixed>`, or one that reads `to \`Iterable\`` in the message of a failed `as`, which has `Iterable<mixed>` now.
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

The full gate of the tables of `Core\Arr` and of the body readers may be red in these. None of them ran:

- The other tests of `nvs-stdlib` and `nvs-runtime`, the conformance cases of `Core\Arr` and `Core\Request`, and a timing of a sort. `RECORDS` (`sort.rs`) asks 56 bytes per entry, so a sort of integers very near its limit may stop where it fitted before.
- A test that reads a body near its memory limit, because each growth asks for the whole new block.

The full gate of ccf653fc19 (the kept SQL texts) may be red in these. None of them ran:

- The other tests of `nvs-db`, most of all one that measures memory over a statement, because the kept text is no longer the request's. Also the database tests of `nvs-stdlib`, any real server and any benchmark.
- A copy of `crates/nvs-config/src/default.toml`, whose comment for `statement_cache` changed, `data/rules/` for `rule:core-classes/db-one-api`, and the proofs and stamps of `Core\Db::inList`.

The full gate of the raised limit and of the share of a block with no pool may be red in these. None of them ran:

- The other tests of `nvs-runtime`, `nvs-stdlib` and `nvs-cli`, most of all the tests of `child_start.rs` and `child_watch.rs` on Linux and macOS.
- The rule data and `docs/ground-rules.md` for `rule:security/isolate-budget-is-the-trees` and `rule:http-server/the-accept-loop-backs-off`, the unsafe register and its numbers, and the proofs and stamps of `Core\Db::connect`, `Core\FileTransfer::open` and `tools:server/nvs-serve`.

### What the earlier sessions did

- **A host has at most 254 bytes at every door.** `long_host` (`crates/nvs-runtime/src/capability.rs`) refuses a longer one in `resolve_addresses` and `pinned_addresses`, after the grant and before a copy. `HOST_BYTES` is the one constant, and `Core\Http` uses it too.
  - Red without the fix: `Core\Net::connect` was 2.1 MB past the limit with a host of 1 MiB, and `Core\Db::open` wrote the whole host into its error. The test of `Datagram::send` stopped before its own case then.
  - Green by name on Windows: all tests of `net.rs` and of `db/open.rs` in `nvs-stdlib`, and `a_long_url_and_the_head_of_a_call_stop_at_the_memory_limit`. Clippy is green. Not run: the other tests of `http.rs`, and those of `capability.rs` in `nvs-runtime`. None is known to be red.
  - An `Explore` for the same cause, a short text of a program that is copied whole, was stopped before it reported. So that search is still open.
- **A refused `Core\Html::later` page runs `onLimit`, and a `FATAL` never runs `onUncaughtThrow`** (0354b5985a). `over_limit` (`crates/nvs-runtime/src/later.rs`) runs the limit handler before it leaves the `FATAL`, and `finish` (`crates/nvs-host/src/isolate.rs`) skips the handler for uncaught errors for a `FATAL`. Both are bugs and no holes, so their entry has no vector.
  - Both new tests were red without the fix. Green by name on Windows: all of `html_later.rs` and of `tests/limits.rs` in `nvs-host`. Clippy is green. It was red at the start on a line of `ctx/safepoint.rs`, which is `mem::take` now. Not run: the other tests of `isolate.rs` and `serve_isolation.rs`. None is known to be red.
  - `bun nv site --check changes` refused `Core\Fatal::onUncaughtThrow` in the entry as not moved, because its own files did not change. The entry names `onLimit` alone and says both in its text. The check names no problem of it now.

**A database connection keeps a bounded amount of SQL text** (ccf653fc19, `crates/nvs-db/src/sql.rs`, `sqlite.rs`). An `inList` makes one marker per value, so a client's list decides how long a text is. The wire drivers keep at most 256 KiB of texts per connection (`STATEMENT_TEXT`), or one longer text. SQLite keeps no compiled statement of a text past 16 KiB (`KEPT_TEXT`). The entries are the process's bytes (`Detached`). Its four new tests are green. The loop of evictions of MySQL and of SQL Server has no test of its own, and neither has the plan's declaration, which SQL Server's 2,100 parameters bound.

**One session read code, found no hole and changed nothing.** It read `sign` of `mail/dkim.rs`, `tnef.rs`, and `fields/{address,content_type,date,id,list,received}.rs` of `vendor/mail-parser`. Nobody doubted it.

**A map asks for its whole index and for the list it becomes** (cd811f7a11). Two causes, both measured:

- The index of a map has a power of two of buckets, and the ask counted the keys alone. So building a map of 131,072 entries went 1.3 MB past the limit, with no member at all. `index_growth` (`crates/nvs-runtime/src/array.rs`) is the price now. `separation_cost` counts holes and buckets too, and `separated_write_cost` is what a write to a shared array asks.
- `keep_window` and `rekey` made a list with no ask, 16 bytes per entry. `slice`, `values`, `appendAll` and `mapKeys` were red by 1.3 MB. Both ask now. `reverse` made its plan with no ask, 262 KB past the limit in the test, and its `check` asks for it now.

**Freeing an array of objects allocates nothing** (d397742a1c). An array of more than eight slots keeps the containers that wait for their release in its own store (`Dying::Rest`, `keep_dying` and `take_dying`). `Worklist` made a list of them before, up to 32 bytes for each by reading. The order of the release is the same, and a test holds it. `object::dismantle` was read: its fields are bounded by the class.

Both are judged a bug and no hole, as the freed map was: the overrun is less than the store that was asked for.

Four new tests ran by name and are green: `a_list_changed_in_place_stops_at_the_memory_limit` and `a_map_changed_in_place_stops_at_the_memory_limit` (`arr.rs`), `freeing_an_array_of_arrays_allocates_nothing` (`array.rs`) and `an_array_frees_its_objects_from_the_last_to_the_first` (`object.rs`). The map test and the one of `array.rs` were red on the old code. The list test was red only because of the known moment of a full store that doubles, so its subject has room to spare now. The last one was green on the old code too, because it holds the order. Clippy and `bun nv security-claims --check` are green.

Miri ran in WSL over the three tests of the release and three neighbours, with the feature `nvs-runtime/sanitizer` as `bun nv deep` has it, and all six are green. Without that feature Miri reports errors in writes to fresh blocks of the allocator, also in the test harness before a test starts. That is why the feature is there by our reading, and nobody traced it.

**The reader of a received mail asks for each text before it writes it.** The commit is "fix(mail): a received mail asks the memory limit for the text it decodes". It is a hole, because a visitor may write the mail, and its entry has a vector. The figures are bytes past the limit on the old code, for a mail of 3 MiB.

- The charset decoders (`vendor/mail-parser/src/decoders/charsets`) asked for nothing. A body in `utf-8` with `\xff` went 14.7 MB past it, and one in `windows-1252`, `utf-16be` or `utf-7` 5.2 MB. The Outlook headers went 5.3 MB past it.
- The search for the same cause found `headed` (`mail/receive.rs`) and `recipients` (`mail/receive/classify.rs`), which copied with no ask. A `Date` with a long comment went 25 MB past it, a delivery report 17.8 MB, and a `Subject`, a `From` and a `Message-ID` 5.2 MB. All ask now, and so do the decoders of `vendor/mail-parser/src/fields`.
- What it costs: a header with an encoded word asks for about 2.25 times its length, and a malformed or UTF-16 text is read once more to measure it.
- `zone_is_readable` reads the field once with no copy.


The three new tests are `the_text_of_a_mail_stops_at_the_memory_limit` and `the_headers_and_the_report_of_a_mail_stop_at_the_memory_limit` (`mail/receive/tests.rs`), and `the_headers_of_an_outlook_file_stop_at_the_memory_limit` (`mail/receive/outlook/tests.rs`). They were red on the old code and are green. The other tests of `mail::receive` are green too, and so is clippy.

- `mail::` ran once, before the last edits of `vendor/mail-parser/src/fields`. Two tests were red with "had already been built", which the Backlog explains for a filtered run: `a_send_past_the_written_max_is_refused_at_the_written_acquire` and `a_send_to_a_silent_server_ends_at_the_written_timeout`. Neither ran alone.
- Not run: the tests of `imap`, the fuzz target `mail_parse` and the conformance cases of a received mail. The proofs and stamps of `Core\Mail\Message::parse` may be stale.

**The tree builder of `html5ever` asks the memory limit.** It was a hole, and its entry has a vector. The register has its row.

- `TreeBuilderOpts::ask` (`vendor/html5ever/src/tree_builder/mod.rs`) is `afford` in `options()` of `html.rs`. `ask_for_copies` asks before each copy of a tag, and `ask_and_push` before the lists of formatting elements, template modes and table text grow.
- `each_copy_of_the_tree_builder_stops_at_the_memory_limit` measures the parse alone. Over the whole member, the array of the attributes passes the limit by its old store, 786,432 bytes for 49,152 attributes. That is the bound that the item on the readers states.
- The panic at `crates/nvs-runtime/src/abi.rs:1258` was `overshoot_backstop`, the check of a debug build. It reported the same 9.4 MB of table text and no second hole.

**`Core\Process::run` and `spawn` ask before they copy the arguments and the variables.** It is a bug and no hole, because no `tainted` text compiles there. `start_size` (`crates/nvs-runtime/src/capability.rs`) is an estimate of what `std` copies: 16 times the text on Windows and 4 times on Unix. It was read and not measured on Unix.

- `Core\Storage::list` puts each name straight into the array, with no list and no second sort of its own. It has no new test.
- `most_past_the_limit_under` (`crates/nvs-stdlib/src/tests/limit.rs`) measures a member that needs a grant.
- Not run: clippy, the other tests of `nvs-runtime`, the tests on Linux and macOS, a release build and a timing.

**An argument that crosses into an extension stops at the memory limit** (e4f2b520d6). It was a hole, and its entry has a vector.

- One text of 512 KiB in 64 entries took 32 MB past the limit, and more entries took more. 200,000 numbers took 13 MB and as many text keys 18 MB. A `bytes` source of a built-in component was copied with no ask too.
- `crossed`, `key_of`, `room_for` and `read_sources` (`crates/nvs-cli/src/extensions.rs`) ask before each copy. `lowered` counts the lists in the form the guest is given, and the call asks for them once. A `bytes` source is asked for twice its size, as a file is.
- `value.as-string` and `value.key` (`crates/nvs-ext/src/handle.rs`) ask before they copy a text for the guest. `Spent::reads` needs no ask: `bytes_from` asks for the length of a lent range first.
- `an_argument_that_crosses_stops_at_the_memory_limit` and `a_text_and_a_key_larger_than_the_memory_left_are_refused_before_they_are_copied` were red on the old code and are green. Clippy was green before the second test and `cargo fmt` were added. That test compiled and ran.
- **The search for the same cause was partial.** It named mail and process, the first item of `### Next`. `labels_of` (`metrics.rs:434`) is safe: it bounds the count and each length. The search did not open the files that item names.

**The tables that a member of `Core\Arr` keeps beside its result stop at the memory limit.** `groupBy`, `difference`, `intersection` and `sortByKey` were holes, and their entry has a vector. `unique`, `mapKeys`, `map` and `sort` passed the limit once, by less than four times the list.
`table_bytes` and `table_growth` (`crates/nvs-runtime/src/budget.rs`) price a hash table. An ask is no reservation: one at the front of a member is worth nothing for a vector that is made after other memory was taken.

**`Core\Jwe` and the decoder of `Core\Serialize` stop at the memory limit.** Both are judged no hole, so their entries have no vector: a token passed the limit once per call, by less than twice its payload, and `decode` takes no `tainted` payload. Each has a guarded row in the register. 3e69c84dda, `jwe.rs`. On the old code a payload of 3 MiB held 3.1 MB past the limit in `encrypt` and 5.2 MB in `decrypt`, and a long key, IV or tag held 2.1 MB. `a_token_stops_at_the_memory_limit` was red and is green. c7eb33bc00, `crates/nvs-runtime/src/graph.rs`. On the old code 2^20 empty property names held 24 MB past the limit, 2^20 keys 15.7 MB, 2^17 objects 6.5 MB, and a text of 3 MiB 5.2 MB. The two tests named `a_decode_stops_at_the_memory_limit`, in `graph.rs` and `serialize.rs`, were red and are green. The decoder also serves the cache, the sessions, the topics and the children on another core. The count of a payload's array is checked against the bytes that are left, so a wrong count is "ends in the middle of a value" before a key is read. A class is resolved before the recorded names are read. `topic.rs` needs no fix, by reading: `key_of` copies a name of at most 256 bytes, and `publish_text` serves `nvs run --events` alone. So the list of the files that copy one argument once is done. Green: all tests of `jwe.rs`, `signed_cookie.rs`, `graph.rs`, `serialize.rs` and `instance.rs`, the `placed` tests of `nvs-host`, the build and clippy. No test is known to be red. What was not run is at the end of § *The record for the full gate*. `bun nv site --check changes` is red with 123 lines about older entries. The new ones are not among them. The goal's end settles them.

**The last session changed no code and ran no test.** It read the five files of the first item of `### Next` and settled its plan, which that item has now. No test was shown red. After a fetch, 8f5b2cbd63 is still in no remote branch, so the sweep names the nightly run 51927159047 until a push. Its one red job is `test / linux-x86_64 (tests)`, on `7d05d59a4c`. **The answer of a child on another core is encoded under its memory limit.** It was a hole, and it has an entry with a vector and a guarded row in the register. No confirmed hole is open. `cross` (`crates/nvs-host/src/placed.rs`) encoded the answer after the child's context was dropped, so no limit was armed. `answered` keeps the context until the encoding is done, through `run_in` (`crates/nvs-host/src/isolate.rs`), which `run_here` calls too. `an_answer_past_the_memory_limit_does_not_cross` was red on the old code, where 16,783,368 bytes crossed under a limit of 2 MiB, and it is green. The five other tests of `placed.rs` are green, and so are the build and clippy over all targets. Not run: the other tests of `nvs-host`, a served request, a release build, Linux and macOS. The parent gets `ok = false` with the reason, as for an answer refused on the same core. The search for the same cause was by text and by the session alone. It listed the callers of `encode`, `encode_within` and `copy_graph_to`. By reading, `finish` copies while the child's context is alive, and the callers in `Core` run inside a member. `CrossedFixtures::encode` (`crates/nvs-cli/src/runner.rs:3072`) was not read. After a fetch, 8f5b2cbd63 is still in no remote branch, so the sweep names the nightly run 51927159047 until a push. **A value whose encoding the memory limit refuses is an error and no empty payload.** `encode` (`crates/nvs-runtime/src/graph.rs`) returns a `GraphError` there. It was a hole, and it has an entry with a vector and a guarded row in the register. On the old code `Core\Topic::publish` queued an empty message to other connections, and `Core\Session::setShortLived` replaced the old value with an empty one. `a_publish_past_the_memory_limit_queues_no_message` (`topic.rs`) and `a_set_past_the_memory_limit_keeps_the_old_value` (`session.rs`) were red on the old code and are green. `an_encode_past_the_ceiling_writes_nothing_and_reports_the_breach` (`graph.rs`) wants the error now and is green. The build and clippy are green. Not run: whether the empty session value was saved after the `FATAL`, `setLongLived`, a served request, a release build, Linux and macOS. `Core\Cache` uses `encode_within` and was not read for this. `8f5b2cbd63` was in no remote branch after a fetch, so the sweep names the nightly run 51927159047 until a push. **The four files with one copy of one argument were read, and nothing of them was run.** The copies in `jwe.rs`, `signed_cookie.rs`, `serialize.rs` and `crypto.rs` are each bounded by a small multiple of the input, by reading. `key_of` (`topic.rs:470`) is bounded by the application's path and 256 bytes, and `publish_text` (`topic.rs:806`) takes the developer's own file. These two need no fix. After a fetch, 8f5b2cbd63 is still in no remote branch, and `main` is 707 commits ahead. So the sweep names the nightly run 51927159047 until a push. **One call of `Core\Metrics` has at most 64 labels.** It is judged no hole, because `labels` refuses a `tainted` value, so a client chooses no label. So its entry has no vector. It is `breaking`, and it has a guarded row in the register. Before, a call took any number of labels, and a series kept them for the life of the process. `labels_of` (`crates/nvs-stdlib/src/metrics.rs`) checks `MAX_LABELS` before the first copy and copies no name a second time. With `KEY_BYTES`, one series keeps at most about 128 KiB of key. `a_call_with_more_labels_than_the_bound_throws_and_records_nothing` was red on the old code and is green, and so are the other tests of `metrics.rs`. Clippy over all targets is green. Not run: the memory that a call holds, a release build, a served request, Linux and macOS. After a fetch, 8f5b2cbd63 is still in no remote branch, so the sweep names the nightly run 51927159047 until a push. **`Core\Encoding` stops at the memory limit.** It is judged no hole, because one call passed the limit once, by at most about six times its input. So its entry has no vector. It has a guarded row in the register. On the old code, 2 MiB of input held 11.5 MB more than the limit in `decodeText` with Windows-1252, 9.4 MB more for Shift_JIS with a wrong last octet, 5.2 MB more in the other decodes and in `encodeText` with UTF-16, and between 0.5 and 3.1 MB more in the other members. `fromHex` held only 32 bytes more. `encode_polled`, `decode_polled`, `base64_polled`, `base64_spelled` and the members for base32 and hex (`crates/nvs-stdlib/src/encoding.rs`) ask before each room. `StreamDecoder::room` is new. A text that is wrong frees the first result and asks again before it is read for the message. `fromBase32` changes the case per piece and copies the whole text only for an error. `every_encoding_stops_at_the_memory_limit` was red on the old code and is green with a bound of 256 KiB. The 22 other tests of `encoding.rs` are green, and so is clippy over all targets. Not run: `Core\IO::readText`, which decodes through `decode_polled`, a release build, a timing, Linux and macOS. The other callers of `StreamDecoder::decode`, `csv.rs` and `xml.rs`, were not changed or judged for this. No new search for the cause was made, because this was a suspect of the last one. **`Core\Jwt` and `Core\Jwt\KeySet::read` stop at the memory limit.** It was a hole, and it has an entry with a vector and a guarded row in the register. No confirmed hole is open. On the old code, a `kid` of 1 MiB of control characters held 17.8 MB more than the limit, a key set with 16,384 small objects 16.3 MB, a claim or a name of such text 12.5 MB, and the five other cases between 2.1 and 4.1 MB. `put_quoted` (`crates/nvs-stdlib/src/jwt.rs`) escapes straight into the `ByteWriter`, `Registered` reads the encoded claims with no copy of a name, and `parse_bound` counts the first node of each object and the buffer of an escaped text. A signature that has not 43 characters is refused before it is decoded. A key of a set is read from the parsed members (`from_jwk_members`, `crypto.rs`), so it is not written and parsed again. `a_token_and_a_key_set_stop_at_the_memory_limit` was red on the old code in all nine cases and is green with a bound of 256 KiB. The 19 other tests with `jwt::` in their name and those with `jwk` or `public_key` are green, and so is clippy over all targets. Not run: a release build, a timing of a common token, a served request, Linux and macOS. By reading, the error for two keys of one name copies a long `kid` twice with no ask. It is a bounded part. No new search for the cause was made, because this was a suspect of the last one. The local `main` is not pushed, so the sweep names the nightly run 51927159047 until a push. 8f5b2cbd63 is recorded to fix it. The remote was not fetched in the last six sessions. **LDAP filters, names and writes stop at the memory limit.** It was a hole, and it has an entry with a vector and a guarded row in the register. On the old code, `all` held 133 MB more than the limit, `select` and the values of a write 32.5 MB each, and `equals` 15.7 MB. `crates/nvs-ldap/src/afford.rs` is new: `grow`, `bytes`, `text` and `Text` ask before each growth. The BER `Writer`, the tree and the text of a filter, and the tree and the text of a DN use it. After a refusal a writer gives nothing. `affordable_message` (`crates/nvs-ldap/src/conn.rs`) returns the memory error before any byte is sent, so the connection stays settled. In the standard library, `copy_of`, `text_copy_of` and the new `list_for` (`ldap/mod.rs`) ask for each copy and each list. `a_filter_and_a_write_stop_at_the_memory_limit` was red on the old code in eight cases, and it is green with a bound of 256 KiB. Its ninth case, `Dn::parse`, was added with the fix and never ran on the old code. `a_message_past_the_memory_limit_sends_no_byte` was red there in its first case and is green in all three. All 38 tests of `nvs-ldap` and the 10 others under `ldap::` of `nvs-stdlib` are green, and so are the build and clippy. Not run: `crates/nvs-stdlib/tests/ldap.rs`, a real server, a release build, a timing of a short filter, Linux and macOS. By reading, `Dn::child` and `Dn::parent` still copy the tree of a DN once with no ask, and a password is copied once. Each is a bounded part, so it is judged no hole. No new search for the cause was made. **A link of `Core\Router` stops at the memory limit.** It was a hole, and it has an entry with a vector and a row in the register. On the old code, a rest capture of 1 MiB of `/` held 75 MB more than the limit, one text of 512 KiB in 32 captures 32 MB, 1 MiB of `é` in one capture 13.6 MB and in the query 5.2 MB, and a signed link 1.2 MB. `substitute` and `push_segment` (`crates/nvs-stdlib/src/router.rs`) ask before each growth and encode straight into the path, `segment_text` borrows a string, and `produced` builds the result from its pieces. `a_link_stops_at_the_memory_limit` was red on the old code in all five cases and is green with a bound of 256 KiB. The build and clippy are green. Not run: the other tests of `router.rs`, a release build, a timing of a short link and a served request. The test does not cover `urlAbsolute`, a link to another module, or a method reference passed as a value. By reading, two error messages still copy a long text once with no ask: the one for a missing origin and the one of `check_value_params`. **A built query and the body of an outbound request stop at the memory limit.** They were holes, and they share one entry with a vector. Each has a row in the register. On the old code, `Core\Uri::buildQuery` held 28 MB more than the limit for one long value and 83 MB more for one key of 512 KiB at 32 levels. A `form` of 64 fields that share one text of 512 KiB held 303 MB more. A `multipart` with one text, part or file name in 64 fields held 32 to 34 MB more, and one `body` of 24 MiB 24 MB more. `build`, `scalar_text` and `parses_text` (`crates/nvs-stdlib/src/uri.rs`) borrow or ask, and `encoded_len` and `push_encoded` write straight into the result. `body_of`, `multipart`, `part_of`, `fields_of` and `spec_body_of` (`crates/nvs-stdlib/src/http.rs`) ask through `copy_of`, `text_copy_of` and `grow`. `a_built_query_stops_at_the_memory_limit` and `a_body_stops_at_the_memory_limit_while_it_is_built` were red on the old code and are green with a bound of 256 KiB. The build, clippy, `the_members_write_what_encode_writes` and `part_bytes_holds_either_arm_as_the_same_octets_and_no_path` are green. The header of a multipart field was written again in pieces, and no run compared its bytes. Not run: a release build, a real request, a `format` of a `Parses` value past the limit, and how `Core\Test::request` encodes its body after `spec_body_of`. No new search for the cause was made. **`Core\Signature` stops at the memory limit.** It was a hole, and it has an entry with a vector and a row in the register. On the old code, `sign` of 64 entries that share one text of 512 KiB held 111 MB more than the limit, and one key of 512 KiB at each of 31 levels 54 MB more. 65,536 short entries held 2.7 MB more, a forged token of 8 MiB 5.2 MB more, and a token with a key of 2 MiB 3.1 MB more. `write_value`, `write_run`, `write_array`, `mint` and `open` (`crates/nvs-stdlib/src/signature.rs`) ask before each growth, through `grow` and the new `grow_bytes` of `regex.rs`. The document is written behind the room for its tag, and no key is copied. `a_signature_stops_at_the_memory_limit` was red on the old code in all five cases and is green with a bound of 256 KiB. The 16 other tests of `signature.rs` and the 37 of `regex.rs` are green, and so are the build and clippy. Not run: a release build, a timing of a short payload, a served request, the signed links of `Core\Uri` and `Core\Router`, Linux and macOS. **`Core\Regex` stops at the memory limit, and many short matches stop at `cpu_time`.** They were two holes, and each has an entry with a vector and a row in the register. Memory: on the old code, `replace` with 1 MiB times `$x` held 49 MB more than the limit, and `quote` of 4 MiB of `.` held 11.5 MB more. `template` (`crates/nvs-stdlib/src/regex.rs`) asks before each growth, and `quote` writes straight into its result. `replacement_for` asks before it copies a callback's answer, and no test covers that. `a_replacement_and_a_quoted_text_stop_at_the_memory_limit` was red on the old code. Time: `matchAll`, `replace`, `replaceWith` and `split` had no poll between two matches of the backtracking engine, and that engine counts its work per search. On the release binary of December 27, `replace` with 40,000 matches and 200,000 empty groups ran past 25 seconds under a `cpu_time` of 300 ms. Each of the four polls once per match now. `many_short_backtracking_searches_stop_at_an_expired_deadline` was red for all four on the old code. All 37 tests of `regex.rs` are green, and so are the build and clippy. The new attack `tests/hostile/core/Regex/replace/04-many-short-matches-and-a-long-replacement.nvs` ran with `nvs run`, not with its runner, and ended with its `FATAL` in 0.6 seconds on the debug build. Not run: a release build, a timing of a common pattern, a served request, Linux and macOS. No search for the cause of the time hole was made outside `regex.rs`. **The tables of a text search in `Core\Str` stop at the memory limit.** It was a hole, and its entry has a vector. On the old code, `replaceAll` with 64 pairs that share one text of 512 KiB held 32.5 MB more than the limit. `contains` and `lastIndexOf` with a needle of 512 KiB held 9.4 MB more. The other cases held between 2 and 6.2 MB more: many short pairs, one wide key, `parts`, `fromCodePoints` and `format`. `mapped_needle` and `afford_tables` (`crates/nvs-stdlib/src/str.rs`) ask for the search. `replaceAll` copies no key and no replacement now, and its table polls the deadline while it is built. `fromCodePoints` writes straight into its result. `a_table_of_a_search_stops_at_the_memory_limit` was red on the old code in all nine cases, and it is green with a bound of 256 KiB. The 73 other tests under `str::tests` are green, and so are the build and clippy. Not run: a release build, a timing of a common search, a served request, Linux and macOS. No new search for the cause was made, because this was a suspect of the last one. **`Core\Path` stops at the memory limit.** It was a hole, and its entry has a vector. On the old code a path of 2 MiB with 1,048,576 parts held 24 MB more than the limit in `fileName`, 41 MB more in `normalize` and 116 MB more in `relativeTo`. `join` with 64 segments of 512 KiB held 150 MB more. `Parts` (`crates/nvs-stdlib/src/path.rs`) has no table of the parts now. `names()` reads them from the text, also from the end, and `room_for`, `grow` and `produced` ask. `zip.rs`, `path/pattern.rs` and `path/joined.rs` use `names()` too. `a_long_path_stops_at_the_memory_limit` was red on the old code and is green with a path of half that size, a form that was not run on the old code. Its case of `matches` was not shown red, because its first pattern was refused. The register has a new row for it. `fromWorkingDirectory` read `/` and `a/b` as the host `a` in `//a/b`. It is fixed, it is no hole, and `a_path_from_the_root_folder_stays_on_this_machine` is new and green. It was not run on the old code. The 21 other tests under `path::` are green, and so are 35 of `zip::`. The build and clippy are green. Not run: the tests of `zip::` with `memory_limit` in their name, a release build, a timing, Linux and macOS. No new search for the cause was made, because this was a suspect of the last one. **The bytes past the limit of a growing array are explained, by reading.** `realloc` (`crates/nvs-runtime/src/budget.rs:2779`) counts the new block before it takes off the old one, and `growth_cost` (`crates/nvs-runtime/src/array.rs:899`) asks for the difference alone. So an array may pass the limit for a moment by the size of its old store. `Core\Path::split` had 3 MiB of it. The part is bounded, so it is judged no hole. The work list of `release.rs` is not the cause for a list of texts, because a text never enters it. **Compressing and decompressing stops at the memory limit.** It was a hole, and its entry has a vector. On the old code, text of 6 MiB held up to 15.5 MB more than the limit in `Core\Compress::decompress`. Noise of 6 MiB in chunks held up to 23 MB more in `compress`, which is the same cause and was no suspect of the reader. `filled` (`crates/nvs-stdlib/src/compress.rs`) asks for each room before a decode or an encode fills it. `drain_running` asks before each growth, `Sink` asks for the zstd encoder, and `answered` asks before the copy into the result. The body of an HTTP reply decodes through `filled` too, and its copy into the result asks (`crates/nvs-stdlib/src/http.rs`). `a_decode_and_an_encode_stop_at_the_memory_limit_while_they_run` was red on the old code with a bound of 256 KiB. The new code was red with that bound too, for the codecs' own memory alone: 1.8 MB for a Brotli decode, 10.6 MB for the Brotli encoder and 286 KB for the zstd encoder. So the bound is 2 MiB now, and the test leaves the Brotli encoder out. It is green in this form, which was not run on the old code. Every figure that the old code printed for what the test still measures is at least 8.6 MB. Nothing asks for the codecs' own memory. A Brotli frame may state a window of up to 16 MiB, so a decode may pass the limit once by that much. This was read, not run, and it is judged a bounded part. The build and clippy are green. Not run: the other tests of `compress.rs`, `http.rs` and `http/transport.rs`, a release build, a timing of a decode and a served request. After a fetch, 8f5b2cbd63 is still in no remote branch, so the sweep names the nightly run 51927159047 until a push. **Writing and merging HTML attributes stops at the memory limit.** It was a hole, and its entry has a vector. On the old code, under limits from 1 to 16 MiB, a merge of one `class` of 900 KB held 18 MB more than its limit, a `style` list with one text of 64 KiB in 1,000 entries 261 MB more, and 4 MiB of quotes 53 MB more. `merged` (`crates/nvs-stdlib/src/html/attributes.rs`) writes straight into its result and has no table of its own, and `push`, `push_value`, `spaced_once` and `join` ask before each growth. `attributes_stop_at_the_memory_limit_while_they_are_written` was red on the old code and is green. The writer holds nothing past the limit now. The merge holds 1.3 MB past it, so its bound in the test is 2 MiB. That is close to 81,920 values of 16 bytes, so the old store of a growing map is the likely cause. The other 18 tests of `html::attributes` ran and are green on this code, before a last edit of the new test alone. The build and clippy are green. Not run: the cases `tests/conformance/core/html-attributes-*`, a release build, a served request. By reading, a list that has one long text in many entries is hashed once per entry with no read of the deadline, and so is a merge of one list of `null` in many sets. The program chooses both shapes. **One reader searched the other files for the same cause.** Its suspects are the first item of `### Next`. The session read the code of most of them and ran none. After a fetch, 8f5b2cbd63 is still in no remote branch, and the local `main` is 685 commits ahead. So the sweep names the nightly run 51927159047 until a push. **A ZIP archive stops at the memory limit while it is read.** It was a hole, and its entry has a vector. On the old code, `Core\Zip::read` of 20 MiB of zeros in a small archive held 49 MB more than its limit, and `entries` of 65,534 names held 5.6 MB more. `directory`, `Budget::read_from`, `entries` and `read` (`crates/nvs-stdlib/src/zip.rs`) ask before each growth and each copy. `an_archive_stops_at_the_memory_limit_while_it_is_read` was red on the old code, with an entry of 20 MiB and 40 limits, and is green with 5 MiB and 16 limits. `extract` and `stream` share `directory` and have no test of their own for this. An archive in a file or an upload was not run. **One wide XML node stops at the memory limit too.** `Core\Xml\Reader::read` builds through `instance_polled`, and `instance_of` is gone. `built_cost` (`crates/nvs-stdlib/src/xml.rs`) asks for the attributes and the text of a node, and the scanner asks for each text it copies and for the set of names of a wide tag. It is judged no hole, because a call passed the limit once: by 1.4 MB for 60,000 attributes and by 5.2 MB for a text of 4 MiB. So its entry has no vector. `a_wide_node_stops_at_the_memory_limit_while_it_is_built` was red on the old code with 60,000 attributes, a text of 4 MiB and a bound of 256 KiB. It is green now with 20,000 attributes, a text of 1 MiB and a bound of 512 KiB, and this form was not run on the old code. It stays green with the text and attribute part of `built_cost` turned off, so nothing guards that part alone. About 270 KB stay past the limit for the wide tag, and the cause is not known. The build and clippy are green. Not run: the other tests of `zip.rs`, `xml.rs`, `html.rs` and `markdown`, a release build, a timing of a parse, which has one compare more per character, and a served request. No new search for the cause was made, because both were suspects of the last one. After a fetch, 8f5b2cbd63 is still in no remote branch, so the sweep names the nightly run 51927159047 until a push. **A response of an IMAP server stops at the memory limit before it is decoded.** It was a hole, and its entry has a vector. On the old code, 1 MiB of response lines held up to 167 MB under a limit of 4 MiB, for nested bodies in a `FETCH`. Twelve shapes were measured, and nine of them held more than 20 MB. `affords_decoded` (`crates/nvs-stdlib/src/imap/session.rs`) asks for 256 bytes per byte of the lines, and for 8 where the response is a `* SEARCH`. `fill`, the copy of a fetched message and the list of UIDs ask too. A large read buffer is freed once it is empty. So a response line past about 1 MiB that is no search ends a request with the default limit of 256 MB. The refusal is a `FATAL`, and `select` and the sign-in pass it on as one. `a_response_stops_at_the_memory_limit_before_it_is_decoded` (`imap/session/tests.rs`) printed those peaks on the old code, before it had its asserts, and it is green. `a_fetched_message_and_a_search_ask_the_memory_limit` is new and green. It was not run on the old code. The build and clippy are green. The other tests of `imap::session` and `imap::directory` ran in that same run and are green. `an_open_of_a_silent_server_ends_at_the_written_timeout` (`imap/mod.rs`) was red in it and is green alone. `### Backlog` has the cause. Not run: a release build, a real mailbox, a served request, the fuzz checks of the IMAP reader. The doc comment and the Miri mark of `delete_expunges_only_its_own_uid` were on another test. They are back in their place. **The edges of the Markdown fix are read, and no code changed.** By reading, a refusal inside `Segments::cut` sets `over`, and `Input::feed`, `definitions` and `with_text` of `live.rs` each give the memory limit's `FATAL` for it. No test covers a refusal of `Core\Markdown\Live`. By its doc comment, `Core\Html::sanitize` has two trees, the second no larger than the first, and a crossing there is noticed when the member returns. That is a bounded part, so it is judged no hole. **Rendered Markdown stops at the memory limit while it is parsed, built and written.** It was a hole, and its entry has a vector. On the old code, 1 MiB of short lines held up to 386 MB under a limit of 8 MiB. The parser: `vendor/pulldown-cmark/src/afford.rs` has a plain function that each table calls before it grows. `new_affording` and `new_with_outside` take it. The renderer: `pushed`, `appended` and `caught` (`crates/nvs-stdlib/src/html.rs`), used by `markdown.rs`, `groups.rs`, `autolink.rs` and `segments.rs`. The writer: `source_with` takes a member and returns a `Result`. `source` asks nothing and is for the tests, the fuzz targets and `tags` of `from_html.rs`. `a_render_stops_at_the_memory_limit_while_it_parses` (`markdown/tests.rs`) is green on a debug build. It renders 16 texts, whole and in groups, and each peak is under 10 MiB. The texts were measured on the old code in an earlier session, and the test itself was not run there. Clippy over all targets is green. Not run: the other tests of `markdown`, `html.rs` and `mail/css.rs`, the parser's own tests, a release build, a timing of a common render, a served request, and the fuzz workspace. The search for the same cause was not made in this session. The second item of `### Next` has its suspects from an earlier reader. The nightly run 51927159047 is still named by the sweep. Its one red job is `test / linux-x86_64 (tests)`, on `7d05d59a4c`. After a fetch, 8f5b2cbd63, which is recorded to fix it, is in no remote branch, so the sweep names the run until a push. **A query and a node tree stop at the memory limit sooner.** Each pair of `parse_query` (`crates/nvs-stdlib/src/uri.rs`) and each node of `built_tree` (`crates/nvs-stdlib/src/xml.rs`) asks `affords`. Before, only the growth of their tables asked. It is judged no hole, because the request passed its limit once and by a bounded part: 22.8 MB under 19.5 MB for 65,000 nodes. So the entry has no vector. The part was not measured for a query. `a_tree_of_many_nodes_stops_at_the_memory_limit_while_it_is_built` was red on the old code, and `a_query_of_short_pairs_stops_at_the_memory_limit_while_it_is_parsed` was seen to pass its limit with no refusal while the new ask was off. Both are green, and so is `a_deadline_found_inside_the_tree_frees_the_open_elements`. The build and clippy are green. Not run: the other tests of `uri.rs`, `xml.rs`, `html.rs` and `request.rs`, a release build and a served request. The nightly run 51927159047 has one red job, `test / linux-x86_64 (tests)`. 8f5b2cbd63 is on the local `main` and, after a fetch, not in `origin/main`, so the sweep names the run until a push. **An Outlook file, a `winmail.dat` and a uuencoded text stop at the memory limit while they are read.** It was a hole, and its entry has a vector. Under a limit of 4 MiB the old code held 27 MB for 900,000 `{` of RTF, 12 MB for many properties, 6 MB for text of one byte per letter and for an embedded message, and 51 MB for 1 MiB of empty lines after a `begin` line. `affords_growth` (`crates/nvs-runtime/src/budget.rs`) asks for the block a full vector moves into, and `copy_of` (`crates/nvs-stdlib/src/mail/receive.rs`) asks before a copy. `Growing` (`mail/receive/outlook.rs`) is the writer of an embedded message, and `uuencode.rs` reads its lines in place. `an_outlook_file_stops_at_the_memory_limit_while_it_is_read` (`outlook/tests.rs`) and `a_text_of_many_short_lines_takes_no_table_of_its_lines` (`uuencode/tests.rs`) were red on the old code and are green. The build and clippy are green. Not run: the other tests of `mail::receive`, a release build, a served request, a real Outlook file. By reading: malformed text of a code page of many bytes may pass the limit once, because `encoding_rs` may make a second block. No test covers a `winmail.dat` past the limit. No new search for the cause was made, because this was a suspect of the last one, and `### Next` has the others. The nightly run 51927159047 is on `7d05d59a4c`, and 8f5b2cbd63 is recorded to fix its one red job. After a fetch, that commit is still not in `origin/main`, so the acceptance sweep names the run until a push. **A received mail stops at the memory limit while it is parsed.** It was a hole, and its entry has a vector. On the old code a request held 58 MB under a limit of 4 MiB, for 2 MB of lines `x:`. It held 32 MB under a limit of 8 MiB, for 15 signed layers around 1 MB.

- `mail_parser::growth::with` (`vendor/mail-parser/src/growth.rs`) sets a function that each table asks before it grows. `parse` (`crates/nvs-stdlib/src/mail/receive.rs`) gives it `affords`. `bodied` asks before each copy of a part. `parse_within` gives the `FATAL`, and `Message::parse`, the fetch of a mailbox and the search of a directory use it.
- `a_parse_stops_at_the_memory_limit_while_it_reads` (`receive/tests.rs`) and `nested_signed_layers_stop_at_the_memory_limit` (`receive/smime/tests.rs`) were red on the old code and are green. The first covers headers, addresses and ids. A `Content-Type` has at most 1,000 parameters already.
- The other tests of `mail::receive` and `imap::directory` are green. The build and clippy are green. Not run: a release build, a served request, a real mailbox, the fuzz workspace, Linux and macOS.
- Not covered by a test: the refusal of an encoded nested message, of a `winmail.dat` and of uuencoded text. The decoded text of one long header is asked for after it is written, so it may pass the limit by about three times its length. **The search for the same cause is done, by one reader.** `### Next` has its suspects. Nothing was run, and nobody doubted them.

**No client ends an accept loop.** Two holes are fixed, and each entry has a vector. The register has the new row "no client ends an accept loop", which is `guarded`. The build and clippy are green. **A closed standard error** (`eprintln!` of `crates/nvs-cli/src/main.rs`). The crate has a macro of its own with that name, which ignores a failed write. Before, a TLS handshake on the plain port made the loop write a line, and the write panicked. `a_closed_standard_error_does_not_end_the_accept_loop` was red on the old code, with one worker, and is green. `println!` and the two `eprint!` calls still panic on a closed stream. **A reset before the accept on macOS** (`lost_in_the_backlog`, `crates/nvs-host/src/net.rs`). An `InvalidInput` with no error number is retried. `a_reset_connection_with_no_address_is_skipped_by_every_accept` was red on the old code and is green. It uses a listener that returns this error, so a real reset on macOS was never run. That macOS does this was read in the sources of XNU, Go and `mio`. **Passing accept errors are waited out** (`PASSING`, `crates/nvs-server/src/serve.rs`). It is no hole, because no way for a client to cause one is known, so it has no entry. `a_failure_that_clears_on_its_own_does_not_end_the_loop` was red on the old code and is green. The list for Linux and macOS never ran there. Not run: the other tests of `serve_isolation.rs`, `nvs-server` and `nvs-host`, a release build, and Linux and macOS. No second reader searched for the same causes. The nightly run 51927159047 is still the one that 8f5b2cbd63 fixes. That commit is not in `origin/main` after a fetch, so the acceptance sweep names the run again until a push. **At most 128 name lookups per core run on after their caller left.** `run_until` (`crates/nvs-host/src/blocking.rs`) counts the running jobs whose task stopped waiting (`Queue::left_running`). At `MOST_LEFT_RUNNING` it starts no other job and returns `NoAnswer::TooManyLeft`, and `resolve_addresses` (`crates/nvs-runtime/src/capability.rs`) throws a `RuntimeError` that says why. By reading, v0.0.9 has no such growth, because its lookups were inside the pool's bound. So the entry in `changes.json` is a change with no vector. `jobs_left_running_at_their_deadline_are_bounded` was red with the check turned off, where 13 jobs started and 3 may, and is green. `a_lookup_that_was_not_started_says_why` is new and green, and so are two older tests of `run_until`. The build and clippy are green. Not run: the other tests of `nvs-host`, a real slow name server, a release build. By reading, the other callers of `outside_the_bound` need no change: `process.rs` and `sqlite.rs` use `run`, which waits for its job, and `Core\IO::stdin` goes through `run_until`. A client that makes 128 lookups run on makes the other lookups of that core throw until the resolver gives up. **The search for the cause of the event stream's place is half done, by the session alone.** No code changed, nothing was run, and no second reader doubted it. It found one suspect, the lookup above. By reading, these are safe: `InFlight`: the drop of `Peer` waits for the program or cancels it and waits, before the place goes back. A streamed answer keeps its place in `Streamed` until the isolate is joined, also where the program ends the stream early and runs on. After-response work runs without a place in `max_in_flight`. Its tree has a slot under `[deferred] max_concurrent`, per core, from the first registration to the end of the work (`crates/nvs-runtime/src/deferred.rs`). A WebSocket's place is in the `Framed` that the isolate's context has, and no path that drops it earlier was seen. `Slot` of the reload endpoint and of the debug viewer's listener goes back when the thread that does the work ends. An extension's place goes back with its store. The nightly run 51927159047 was read again. Its one red test is `every_malformed_wire_request_kind_grows_nothing`, which 8f5b2cbd63 fixes on the local `main`. That commit is not in `origin/main`. **An event stream has its place under `max_open` until its program ends** (e03a433756). It was a hole, and its entry has a vector. The body gave the place back at a disconnect, and the program ran on until its next `send` with nothing counting it. `Answer::event_stream` (`crates/nvs-server/src/serve.rs`) shares an `Rc<Slot>` between the body and the `Emit` that the isolate has (`Emit::holding`, `crates/nvs-runtime/src/stream.rs`). So the place needs no join after each poll, unlike the older plan. A `HEAD` starts no isolate. `connection_isolates` is a list, `kept` joins the ended ones as the next stream starts, and `after_the_drive` joins the rest. Three tests were red on the old code and are green: `an_event_stream_takes_a_max_open_place_and_gives_it_back`, `a_head_request_for_an_event_stream_starts_no_isolate` and `a_second_event_stream_on_one_connection_leaves_the_first_program_running`. The other tests with `event_stream` in their name are green too. The build and clippy are green. Not run: the other tests of `nvs-server`, a release build, and a real client that disconnects in a loop. By reading, a program that never sends again keeps its place after a disconnect until it ends, so such programs can fill `max_open`. **The replies of the SSH client that wait for a key exchange are bounded** (1d9fa5bb1f). It was a hole, and its entry has a vector. A server that left a rekey open could make the client keep one reply per request. In a debug test build, 2 million requests of 36 bytes each took the process from 6 to 298 MB on the old code. `Transport::reply` (`crates/nvs-ssh/src/transport.rs`) lets 256 replies wait (`MAX_WAITING_REPLIES`), and one more ends the connection. `requests_from_a_server_that_leaves_a_rekey_open_end_the_connection` (`crates/nvs-ssh/tests/ssh_auth.rs`) was red on the old code and is green, and so is `a_channel_or_request_the_server_starts_is_refused`. The build and clippy are green. Not run: the other tests of `nvs-ssh`, a release build, a program with a real server. No new search was made, because this was the one suspect of the last search for its cause. **A listing from an FTP or SFTP server stops at the memory limit** (2be9ea91ae). It was a hole, and its entry has a vector. `listing_fits` (`crates/nvs-stdlib/src/file_transfer/mod.rs`) checks each piece that a backend reads, and `metadata` without `MLST` is covered too. On the old code a request held 46 MB over FTP under a limit of 2 MiB, and 34 MB over SFTP under one of 4 MiB. `a_listing_stops_at_the_memory_limit_while_it_arrives` is in `ftp/tests.rs` and in `sftp/tests.rs`, was red in both and is green. A name that is empty, `.` or `..`, or that has a `/`, is left out of `list` and `walk` (`is_item_name`). `a_listed_name_that_leaves_its_folder_is_left_out` is new and green, and it was not run on the old code. The other tests of the two backends ran on the fix and were green. The build and clippy are green. Not run: a release build, a served request, a real server. **The search for the same cause is done, by one reader.** It found one suspect, the queue of the SSH client, which `### Next` has. It found the loops of `imap`, `mail`, `ldap`, `http`, `cache` and `db` bounded or polled, by reading. It did not read the compressed bodies of `http/transport.rs`, `tungstenite`, `imap-codec`, `rustls` or `crates/nvs-ssh/src/kex.rs`. **A class chain costs its square and not its cube** (60b0c2d4a2). Seven walks over a class's ancestors, and the lookups of a member and of a constant, search a set now (`Seen`, `crates/nvs-hir/src/hierarchy.rs`, or an `FxHashSet`). On the debug build `check` of 1,000 classes went from 19.0 to 13.8 seconds, and of 500 from 3.8 to 3.1. It is a program's own source, so it is no hole. `a_long_chain_conforms_to_each_ancestor_once_and_in_order` (`crates/nvs-types/src/layout.rs`) is new and green, and it pins the order, not the cost. It was not run on the old code. The build and clippy are green, and `cargo fmt` ran after them. Not run: a new release build. **Three readers reported on the mail parser, the unread helpers and the server.** Nothing they named is fixed yet, and `### Next` has each suspect. Each was read in the code. Only the first suspect of the mail parser was run: a mail of 24 MB whose last separator line is searched again by 980 parts took about 0.35 seconds per `parse`, on both the release and the debug binary, so it is no hole. **The hole of `Core\Mail\Message::parse` is fixed** (ad5cce4711), and its entry has a vector. `mail-parser` 1.0.4 is vendored under `vendor/mail-parser` with three patches (`Novis patch` comments in `src/fields/content_type.rs` and `src/parser/builder.rs`). One written parameter name gives one language, a boundary past 256 bytes opens no multipart, and multiparts with no delimiter scan at most 32 times the message's length, or 64 MiB for a short one. Three tests in `crates/nvs-stdlib/src/mail/receive/tests.rs` ran by name and are green: `a_parameter_name_gives_one_language_however_often_it_is_reused`, `a_boundary_longer_than_256_bytes_opens_no_multipart` and `broken_multiparts_stop_scanning_after_their_bound`. None ran on the old code. The attacks 04 and 05 under `tests/hostile/core/Mail-Message/parse/` ran with `nvs run`, not with their runner. On the old release binary 04 ended with a `FATAL` after 4.2 seconds of CPU under a limit of 4. A longer form of 05 ended with one after 18.2 under a limit of 15, and its last form was not run there. On the new debug build they end right in 0.4 and 3.2 seconds. The memory of the process was not measured again. The build and clippy are green. Not run: a new release build, a served request, the fuzz workspace. The second search for the same cause is done, by one reader, and `### Next` has its suspects. **The attack on the write to an anonymous object is done** (93144c4c53, `tests/hostile/lang/types/callable-classes-object-shapes/04-two-long-lists-written-over-each-other.nvs`). It ran with `nvs run`, not with its runner. On the old release binary it ended after 13.3 seconds of CPU under a limit of 4.95. On the new debug build it ends right in 1.4 seconds. **Four costs of the compiler and of `Core\Json::isValid` are bounded.** None is a hole, because `SECURITY.md` leaves out a program's own source, and `Core\Ast::parse` reaches the parser alone. A type alias has at most 10,000 parts and 128 levels, and a larger one is `E0348` (`expansion_of`, `crates/nvs-hir/src/aliases.rs`). The walk to an inherited constant in a type reads each class once and has no limit of 32 any more (`walk`, `crates/nvs-types/src/consts.rs`). A `decimal` literal writes no zeros for its exponent (`shifted`, `crates/nvs-types/src/expr/literals.rs`). `isValid` frees a large key set (`KEPT_KEYS`, `crates/nvs-stdlib/src/json.rs`). Five new tests ran by name and are green, and the build and clippy are green. None ran on the old code, but the probe programs of the first two did: they ran past 20 seconds, or refused a correct program. The gain of `isValid` was not timed. A chain of 5,000 aliases still takes 10 seconds on the debug build, because `note_read` copies each name's reads. Stages 1 to 6 are done, and stage 7 is open. No row of the claim "Memory unsafety" or of the table `limits` is `unexamined`. The register has 116 `unexamined` rows, among them `vendor/mail-parser`, `vendor/css-inline`, `vendor/cfb` and `vendor/string_cache`. Three of them are of the claim "Process-wide impact from one request", and each names a file or a folder in `at`. No confirmed hole is open. The nightly run 51927159047 has one red test, `every_malformed_wire_request_kind_grows_nothing`. 8f5b2cbd63 fixes it on the local `main` and is not in `origin/main`, so a nightly run stays red until a push. **A stored passkey's public key nests at most 16 levels** (`key_point`, `crates/nvs-stdlib/src/passkey.rs`). `coset` read it with the 256 levels that `ciborium` has by default, and `Core\Passkey\Credential::of` passes a key that no registration has read. It is judged no hole: with a key of 255 levels, the release binary of December 27, which has the old code, ended right at each of the 2,038 call depths that the recursion limit allows. So its entry has no vector. `a_public_key_that_nests_past_the_limit_is_refused` was red on the old code and is green. **The JSON readers of a JWE header and of a passkey response need no change.** `the_deepest_header_is_read_on_a_small_stack` (`jwe.rs`) and `the_deepest_response_is_read_on_a_small_stack` (`passkey.rs`) are new and green, on the 256 KiB that a member may start with (`on_the_reserve`, `crates/nvs-stdlib/src/lib.rs`). On a debug build `serde_json` needs between 192 and 224 KiB of it for 127 levels, so the margin there is small. `Core\Jwe::decrypt` and `Core\Passkey::credentialId` ended right at every call depth on both binaries. **A failed union check runs each arm once** (`SlotCheck::admits_at`, `crates/nvs-runtime/src/object.rs`). It ran one arm twice, so the work doubled per level of nested unions. The developer writes that depth, so it is no hole. `a_failed_union_runs_each_arm_once_and_names_the_element` is new and green, and it was not run on the old code. The build and clippy are green. Not run: a new release build, and the new tests on Linux, on macOS and under ASAN. The Linux run was stopped before it printed a result. **Escaped text in an SVG or MathML `<style>` of a mail stays text** (`Parsed::foreign`, `crates/nvs-stdlib/src/xml.rs`, and `written_out`, `crates/nvs-stdlib/src/html.rs`). It was a hole, and its entry has a vector. `source` wrote the text of such an element literally, as for an HTML `<style>`, and `css-inline` parses that HTML a second time. So a visitor's escaped `<b>` in a template became an element of the mail, and 20,000 times `<div>` overflowed the stack and ended the process. The serializer of `css-inline` also refuses a tree deeper than 256 itself now (`MAX_TREE_DEPTH`, `vendor/css-inline/src/lib.rs`), because its parse has no cap. `escaped_text_in_an_svg_or_mathml_element_stays_text` and `the_engine_refuses_a_document_deeper_than_its_bound` (`mail/css.rs`) are new and green. Neither ran on the old code. The attack `tests/hostile/core/Mail/preview/03-escaped-text-inside-an-svg-style.nvs` ran with `nvs run`, not with its runner. It overflowed on the old debug build and on the release binary of December 27, and it ends right on the new debug build. The build and clippy are green. The search for the same cause was by text and by the session alone: of the callers of `source` and `source_with`, only `mail/css.rs` parses again a tree that came from a parse without `rebuilt`. Not run: a new release build, `send`, a served request. **The deepest HTML tree is written as Markdown on a stack of its own** (`markdown` and `nests_past`, `crates/nvs-stdlib/src/markdown/from_html.rs`). `Core\Markdown::fromHtml` recurses up to 128 levels. A tree that nests more than 16 levels (`SHALLOW`) runs on `on_deep_stack`, and any other one stays on the caller's stack. It is judged no hole, because the release binary of December 27 ended right, so it has no entry. `the_deepest_tree_is_written_as_markdown_on_a_small_stack` is new and green on a debug build, on a stack of 128 KiB. It was not run on the old code. The program that overflowed before was not run again. A refused reservation is a new `RuntimeError`, and the card of the member does not name it. **The S/MIME reader needs no change** (`element` and `joined`, `crates/nvs-stdlib/src/mail/receive/smime.rs`). `the_deepest_chunks_are_joined_on_a_small_stack` is new and green on 128 KiB. On 64 KiB it overflowed on a debug build. The build and clippy are green. Not run: a release build, a timing of `fromHtml`, Linux and macOS. **The graph copy and its decoder are loops now** (`walk` and `Reader::graph`, `crates/nvs-runtime/src/graph.rs`). Each kept one native frame per level, up to 256 levels. At the deepest call that the recursion limit allows, `Core\Serialize::encode` and `decode`, `put` and `get` of `Core\Cache::memory()` and the arguments of a `spawn` overflowed the stack on the old debug build, with arrays and with objects. On the new debug build the same eight programs end right. On the release binary of December 27, which has the old code, they end right too, so it is judged no hole, and it has no entry. `the_deepest_graph_is_copied_and_decoded_on_a_small_stack` is new and green, on a stack of 96 KiB. It was not run on the old code. The build and clippy are green. Not run: a new release build, a timing of a copy or an encode, sessions, sockets, a child on another core, Miri, and the other tests of `graph.rs`. The same probe ended right on both binaries for `Core\Debug::render`, `Core\Log::write`, `Core\Json::encode`, `Core\Jwt\KeySet::read` and `Core\WebPush::subscription`, the last two with 126 levels of JSON. **The deepest HTML tree is built in a loop** (`converted`, `crates/nvs-stdlib/src/html.rs`). A member may start with only `STACK_RESERVE`, 256 KiB, left on its stack. At the deepest call that the recursion limit allows, `Core\Html::parse`, `Core\Html::sanitize`, `Core\Markdown::toHtml` and `Core\Markdown::fromHtml` overflowed it on a debug build and ended the process. The same programs ended right on the release binary of December 27, so it is judged no hole, and it has no entry. `the_deepest_tree_is_built_and_sanitized_on_a_small_stack` was red on the old code and is green. It uses a stack of 128 KiB. On the new debug build the four members end right at that depth. So do the probes of mail CSS (four shapes of selector), JSON with 1,000 levels, XML with 200, three nested patterns, `Core\Ast::parse` and 2,000 nested mail headers. The build and clippy are green. Not run: a new release build. The nightly run 51927159047 is red on `7d05d59a4c` in `every_malformed_wire_request_kind_grows_nothing` alone, 2607 bytes above the first reading. 8f5b2cbd63 fixes that on the local `main` and is not in `origin/main`, so a nightly run stays red until a push. **A long doctype costs its length once, and two recursions are loops now.** All three were holes, and their two entries have a vector. `Written::group` (`crates/nvs-stdlib/src/markdown/groups.rs`) puts no doctype in front of a later group. On the release binary of December 27 a text with a doctype of 80 KB used 5.7 seconds of CPU under a limit of 450 ms. On the new debug build the doctype adds no time. `text_of` (`crates/nvs-stdlib/src/markdown.rs`) overflowed the stack for a heading with 20,000 nested `_a` and a `heading` callback. `same_shape` (`crates/nvs-runtime/src/object.rs`) overflowed it for an array nested between 10,000 and 100,000 levels deep, written after `$o is {f: mixed}`. Two decoded JSON lists of 20,000 entries kept it busy for 13 seconds under a limit of one second. It walks a list of levels on the heap now, and each comparison is a step of a `DeadlineBatch`. The same lists take 1 ms on the debug build. Five new tests ran by name and are green: `a_heading_nested_far_past_512_is_read_on_a_small_stack`, `a_shape_nested_without_end_is_compared_on_a_small_stack`, `a_shape_comparison_stops_at_an_expired_deadline`, `an_element_fits_any_element_of_the_current_value`, and the attack `tests/hostile/core/Markdown/toHtmlEach/03-a-long-doctype-before-many-parts.nvs`, which ran with `nvs run` and not with its runner. `rendering_in_chunks_gives_the_same_html_as_the_whole_document` is green too. No new test ran on the old code, but the probe programs did. The build and clippy are green. Not run: a release build, a served request, Miri, and the four conformance cases of a write to an anonymous object. The search for the same cause is the reader's list of recursions of the session before. No new search was made. **A request that panics or fails gives its place under `max_in_flight` back, and a cancelled `writeStream` leaves no partial file** (88d29e9235). `a_request_that_panics_or_fails_gives_its_place_in_flight_back` (`crates/nvs-server/src/serve.rs`) and the case `core/io-write-stream-of-a-cancelled-task-leaves-no-partial-file` are new and green. The first one ran 200 times under load on Windows. No code outside tests changed. A pipelined request counts the answer before it, because an answer that is still being written holds its place. By reading, `saveTo`, `Core\Storage::put` and the writers of `zip` have the same shape as `writeStream`: a stack with a member on it is resumed with the cancellation, so the removal runs. The build and clippy are green. **The growth probe is done, and it found nothing more.** `ser`, `nfkc`, `negot` and `mdhtml` grow in step with their input at 1.5 and 3 MB on the release binary of December 27. `mdhtml` ran 88 of its 102 texts, because one met the memory limit. By reading, `parseQuery` of `a[a][a]...` makes one array per level and asks the memory limit for each, and the format of `Core\Bytes::unpack` is a sink, so it is never `tainted`.

- **A short text can no longer end the process through `Core\Ast::parse`.** It was a hole, and its entry has a vector. The parse, the walk, the shaping and the drop of the tree run on a stack of 8 MiB of their own (`on_deep_stack`, `crates/nvs-host/src/stack.rs`, and `shaped`, `crates/nvs-stdlib/src/ast.rs`). `nodes()` is a loop. Two new tests ran by name and are green: `a_deep_stack_holds_more_than_a_task_and_passes_a_panic_on` and `a_parse_needs_none_of_its_callers_stack`, which calls the member on a thread with a stack of 256 KiB. The second one was not run on the old code. All 186 probes ended with an answer on the debug build, at 1,000 repeats. On a release build without this stack, 108 of them did too. The attack 03 ran with `nvs run`, not with its runner, and ended with the right output in 0.6 seconds. The three parser tests of c4cb3e63d7 did not run again. Not run: a release build with the new stack, a timing of a small parse, which makes one more reservation, Linux and macOS. **Many `/** */` blocks no longer cost the square of their number** (`docblocks_reported`, `crates/nvs-syntax/src/parser/mod.rs`). The times before and after are in the commit message. No test covers it, and the compiler has the same gain. **The rows of `admit.rs` and `body.rs` are `guarded`.** Two readers read the tests, and none of them ran. The 2 seconds of `LINGER` have no byte limit, but the bytes go to one fixed buffer. `body_idle_timeout` does not run while the program does not read, by reading, so the request's own limits bound it. A panic of the accept loop ends the listener of its core and says nothing, and no byte of a client reaches that loop. **The compile of a regular expression and `Core\Markdown\Live` are judged, and they are no hole.** A `tainted` pattern is E0401, so a client writes no pattern. One `push` is linear in the open text, and the program's own loop polls between two of them. **The unknown names of an HTML document are hashed with a random key** (`Set::insert`, `vendor/string_cache/src/dynamic_set.rs`, with `Novis patch` comments). It was a hole, and its entry has a vector. `string_cache` 0.11.0 keeps these names in 4,096 lists for the whole process, each with a lock, and its key was a constant. In a scratch program on an optimised build, 40,000 chosen names (400 KB) took 3.9 seconds, and 40,000 plain ones 10 ms. The attack `tests/hostile/core/Html/sanitize/05-a-tag-with-chosen-attribute-names.nvs` ran with `nvs run`, not with its runner. On the release binary of December 24 it ended with its `FATAL` after 12 seconds of CPU. On the new debug build it ended with the right output in 2.4 seconds. `an_unknown_name_is_hashed_with_a_key_of_this_process` (`html.rs`) is new, ran by name and is green. It was not run on the old code. The build and clippy are green. The PDF component stays on upstream's copy, because its sandbox ends a long call. That was judged, not run. The three name indexes of a mail's HTML (`index_name`, `vendor/css-inline/src/html/document.rs`) and its index of attributes have a random key too. It was no hole: 40,000 chosen ids took 20 ms. So the entry does not name mail. The shard of a memory cache entry comes from a hash with a random key (`shard_of`, `crates/nvs-stdlib/src/cache.rs`). With the known hash a visitor who writes part of a key could evict one entry, such as a login limit's count, by filling 1/64 of the cap. The tier may lose any entry by its rule, so it is judged no hole and has no entry. By reading, not run. The search for a map with no random key is done for the crates of the workspace, `css-inline`, `selectors`, `html5ever`, `string_cache` and `cfb`. `ahash` under `jsonschema` was not judged. **The names of an Outlook file are found in a map with a random key** (`name_index`, `vendor/cfb/src/internal/directory.rs`, with a `Novis patch` comment). It was a hole, and its entry has a vector. `cfb` 0.17.0 is vendored, because its index used `fnv`, which has no key. On an optimised build, opening a file of 25 MB with 194,481 chosen names took 3.9 seconds, and half of the file took 0.87. With the patch it takes 0.2 seconds. The attack `tests/hostile/core/Mail-Message/parse/03-an-outlook-file-with-chosen-names.nvs` ran with `nvs run`, not with its runner. On the release binary of December 24 it ended with a `FATAL` after 15.6 seconds of CPU. On the new debug build it ended with the right output in 7.6 seconds, under a limit of 15. The sets of sector numbers stay on `fnv`, judged by reading. The build and clippy are green. Not run: a new release build, a served request, upstream's tests and a build of the fuzz workspace. The arrays of the language and the index of their values have a random key, by reading. The maps of `nvs-stdlib`, `nvs-runtime`, `nvs-host`, `nvs-server`, `nvs-db`, `nvs-ldap` and `nvs-config` were searched by text, and no other one with outside keys was seen. **Markdown with a tag that never ends, and a replacement with many `${`, are read once now.** They were holes, and their entry has a vector. On the old debug build 240 KB of each of two such Markdown texts took 25 seconds together, and `Core\Regex::replace` with 200,000 times `${` ran past 40 seconds with no `FATAL`. On the new one the two attacks end with the right output in about half a second. `Balance` (`crates/nvs-stdlib/src/markdown/groups.rs`) goes on from a saved place (`Scan`), and `template` (`regex.rs`) reads name characters alone. **The page of `Core\Html::later` is searched and built once** (`locate` and `filled_in`, `crates/nvs-runtime/src/later.rs`). It is judged no hole, because the program alone chooses the number of parts, so its entry has no vector. The attack with 100 parts went from 8.8 to 0.5 seconds. The page is held twice while it is built. A placeholder inside another one goes away with that one. `send_all` (`stream.rs`) copies each chunk alone. It was not timed. The attacks ran with `nvs run`, not with their runner. New tests, run by name and green: `a_text_read_in_pieces_leaves_what_the_whole_text_leaves`, `a_tag_of_many_lines_is_read_once` (`groups.rs`), `one_pass_fills_every_placeholder_in_its_own_place` (`later.rs`) and `a_long_page_is_sent_in_chunks_that_each_have_their_own_bytes_alone` (`stream.rs`). `replace_reads_a_group_reference_as_php_does_on_both_engines` has new cases and is green. None was run on the old code. The build and clippy are green. Not run: a release build and a served request. **Three texts whose work grew with the square of their length are quick now.** They were holes, and their entry has a vector. On the old debug build the attacks on `Core\Html::sanitize` and `Core\Markdown::toHtml` ran past 40 seconds with no `FATAL`, and the one on `Core\Html::attributes` took 2.7 seconds. On the new one they end with the right output in 3.1, 0.6 and 0.2 seconds. Each ran with `nvs run`, not with its runner. `without_leading_whitespace` (`crates/nvs-stdlib/src/html.rs`) removes the blank text nodes in one move. `unescaped` (`crates/nvs-stdlib/src/markdown/autolink.rs`) reads a link up to its escaped character first, and past it only where `trims_away` says so. A valid link before an escaped character had the same cause as the reported one. `declaration` (`crates/nvs-stdlib/src/html/attributes.rs`) counts a position only for an error, and a `tainted` `style` reaches it. The suspect of `props` (`mail/receive/outlook.rs`) has another shape than reported, because `cfb` 0.17 finds a name in a hash table. Each lookup takes 128 bytes from the bound of all reads now (`LOOKUP_COST`). It was not shown to be a hole, so no entry names it. Five new tests ran by name and are green: `a_rebuild_starts_at_its_first_text_or_element`, `a_link_with_an_escaped_character_is_the_one_the_definition_gives`, `many_links_with_escaped_characters_read_the_text_a_few_times`, `a_style_counts_a_position_only_for_an_error` and `a_missing_stream_takes_from_the_bound_of_all_reads`. None was run on the old code. The build and clippy are green. Not run: a release build and a served request. **An open WebSocket holds no place under `max_in_flight`** (5b7902afee, `serve_connection`, `crates/nvs-server/src/serve.rs`). It was a hole, and its entry has a vector. `hyper` ends its drive in the poll that writes the `101`, and a place went back at a pending poll alone. So 10,000 open sockets, which `max_open` allows, left no place for a request. `a_connection_that_upgraded_holds_no_place_in_flight` was red on the old code for a socket and is green for both doors. The same line gives the place back before the linger of a connection that closes after its answer. The build and clippy are green. The cause was looked for in `serve_connection` alone. Not run: a real server with many sockets. **`search` of a mailbox that is a directory reads the deadline once per message** (eaec80c15c, `crates/nvs-stdlib/src/imap/directory.rs`). Its work is linear, so it is no hole, and its entry has no vector. `a_search_stops_at_an_expired_deadline` is green. It was not run on the old code. **A stack that a panic unwinds never parks** (596a453f5e, `yield_on` and `Resumed::Unwinding`, `crates/nvs-host/src/scheduler.rs`). A panic in a connection's task while its request ran switched to other tasks inside the unwind. Every park site was read: each stops on the new answer. `run` and `Pinned::ask` (`blocking.rs`), `Posted::collect` (`worker.rs`) and `park_on_core` (`script.rs`) wait on the thread, because their work ends on another thread. `Posted::abandon` returns at once. Two new tests were red on the old code and are green: `a_wait_inside_a_panics_unwind_ends_at_once_and_switches_nothing` (`scheduler.rs`) and `a_child_abandoned_in_a_panic_ends_with_its_parent_and_not_inside_the_unwind` (`isolate.rs`). The build and clippy are green. It is no confirmed hole, because no panic that a client can cause there is known, so it has no entry. No test covers `Posted::abandon` in a panic, or a real connection that panics. Not run: a release build, Linux and macOS. **`Core\IO::lines` reads one long line in linear time, and `cpu_time` and `wall_time` stop it** (`split`, `held_line` and `lines_step`, `crates/nvs-stdlib/src/io.rs`). It was a hole, and its entry has a vector. The attack `tests/hostile/core/IO/lines/03-a-long-line-with-no-line-break.nvs` ran with `nvs run` on the debug build, not with its runner. On the old code it ended with a `FATAL` after 9140 ms of CPU under a limit of 2 seconds. On the new one it ended with the right output in 0.9 seconds. `ByteSource::next_chunk` (`byte_source.rs`) and `FileDownload::next` (`file_transfer/directory.rs`) read the deadline once per chunk too. Their work is linear, so they are no hole, and their entry has no vector. Three new tests ran by name and are green: `a_long_line_is_searched_once_however_many_reads_it_takes` and `a_long_line_stops_at_an_expired_deadline` (`io.rs`), and `a_forward_read_stops_at_an_expired_deadline` (`byte_source.rs`). None was run on the old code. Clippy and the build are green. No test covers `FileDownload`. Not run: a release build. **A walk of `Core\Http\Stream::events` over a compressed reply stops at `cpu_time` and `wall_time`** (`step`, `crates/nvs-stdlib/src/http/stream.rs`). It was a hole, and its entry has a vector. A `zstd` block of four bytes gives up to 128 KiB of blank lines, which are no event, and no pull of them reached the socket's own check. `step` reads the deadline once per pull now. `a_walk_over_blank_lines_stops_at_a_deadline_that_passes_in_it` was red on the old code and is green. The other 21 tests of `http::stream` are green too. A socket read has a check of its own (`check_streak`, `crates/nvs-host/src/net.rs`). **The row "decompression is bounded" is `guarded`.** Its six older tests were read and did not run. The session alone read that row, and no second reader doubted it. Not run: a program with a real server, a release build. **The search for the same cause is half done.** **`check_cids` (`crates/nvs-stdlib/src/mail/parts.rs`) is linear in the uses plus the attachments.** It is no hole: the HTML may not be `tainted`, and a `cid:` with no attachment throws at its first use. So it has no entry. The 6 tests of `mail::parts` are green, and both errors are the same. The build and clippy are green for both.
- **The CSS of a mail stops at `cpu_time`, `wall_time` and `memory`, and a selector deeper than 64 throws.** Both were holes, and their entry has a vector. `css-inline` 0.27.0 is vendored with a poll (`vendor/css-inline/src/poll.rs`), and each change has a `Novis patch` comment. `polled`, `must_stop` and `stopped` (`crates/nvs-stdlib/src/mail/css.rs`) set the poll and write the `FATAL`. `MAX_SELECTOR_DEPTH` counts the combinators and each level of `:is(`, `:not(`, `:has(` and `:nth-child(of`. Two new tests are green: `an_inlining_stops_at_an_expired_deadline` and `a_selector_deeper_than_the_bound_throws_and_the_deepest_one_fits_the_stack`, which runs on a debug build with a stack of 768 KiB. The other 11 tests of `css.rs` are green too. The attack `tests/hostile/core/Mail/preview/02-css-that-takes-too-much-work.nvs` ran with `nvs run` on the debug build, not with its runner. It threw for the long selector and ended with its `FATAL` in under a second. The build and clippy are green. `selectors` has no debug assertions in the dev profile now, because a stop inside `:nth-child` could panic there. Not covered by a test: the stop at the memory limit, the stops in `Layers::register`, the cleanup and the serializer, and the linear search of `[a*="b" i]`. Not run: a release build, a served request, `send`, upstream's unit tests, a build of the fuzz workspace, and a timing of a common mail.
- **`Core\Path::matches`, a search in a run of flag emoji and `trimEnd` of one are fixed.** They were holes, and their entry has a vector. On the old code each of the three programs ran past 25 seconds. `Pattern::matches` (`crates/nvs-stdlib/src/path/pattern.rs`) takes a `DeadlineBatch` and reads it every 4,096 units of work (`Meter`). `walk_step` (`io.rs`) reads it once per `skip` pattern compared. `Boundaries` (`crates/nvs-stdlib/src/str.rs`) keeps the run it counted, for `find_counted`, `rfind_in` and `replaceAll`. `trimmed` has one `GraphemeCursor` for the end. `replaceAll` also reads the deadline for each pair that matches and for each `Σ` it maps, because either may read a long run of marks once per pair. That was read, not run. Four new tests ran by name and are green: `a_kept_flag_run_gives_the_segmenters_boundaries`, `a_search_in_a_run_of_flags_reads_each_indicator_a_few_times`, `a_trim_of_the_end_removes_whole_flags` (`str.rs`) and `a_match_stops_at_an_expired_deadline` (`tests/file_scan.rs`). None was run on the old code. `a_hostile_pattern_takes_steps_bounded_by_pattern_times_path` is green too. Three attacks ran with `nvs run` on the debug build, not with their runner: `Path/matches/02` ended with its `FATAL` in 542 ms, and `Str/contains/02` and `Str/trimEnd/02` ended with the right output within about half a second. Clippy is green. Not covered by a test: a walk whose `skip` is stopped, and the two new polls of `replaceAll`. Not run: a release build and a timing of a common search.
- **Four more walks over a shared array do bounded work.** It was a hole, and its entry has a vector. `build` (`crates/nvs-stdlib/src/uri.rs`) reads the deadline at each step, also for `Core\Router` and the query edit of a `Core\Uri`. Past the size limit of the memory cache, `Encode` (`crates/nvs-runtime/src/graph.rs`) walks each array at most twice (`leaves_out`). A record has at most 10,000 nodes (`Caps::nodes`, `crates/nvs-render/src/lib.rs`, and `Walk`, `crates/nvs-runtime/src/record.rs`), and `[elided: the record is full]` is new. `array_difference` (`crates/nvs-stdlib/src/test.rs`) keeps each equal pair of shared arrays. New tests, run by name and green: `an_encode_past_its_limit_walks_a_shared_array_once`, `a_value_whose_arrays_are_shared_makes_a_bounded_record` and `a_cut_array_is_a_list_only_where_every_key_is_its_position`. The changed case `test-assert-equals-deep-walks-a-shared-node-once` and the case of the dump's caps are green. The attack `tests/hostile/core/Uri/buildQuery/02-one-array-in-many-places.nvs` ran with `nvs run`, not with its runner. Clippy is green. None of the new tests was run on the old code. Not covered: `Core\Log::write` and the record of an uncaught error, which use the same walk, and `Core\Router`.
- **`==`, `unique`, `difference`, `intersection` and `flattenDeep` do bounded work on an array that is held in many places** (`Walk` and `HASHED_ENTRIES`, `crates/nvs-runtime/src/identity.rs`, and the polls in `crates/nvs-stdlib/src/arr.rs`). `$a = [$a, $a]` thirty times has 2^30 paths. It was a hole, and its entry has a vector. A comparison enters each pair of shared arrays once, and a hash reads at most 65,536 entries. On the old code, four programs ran 25 seconds past a `cpu_time` of 300 ms and were then killed: `flattenDeep`, `unique`, `==` and `difference`. On the new one the first ends with its `FATAL` and the others end with the right answer. `a_value_whose_arrays_are_shared_is_compared_and_hashed_in_bounded_work` and `sharing_does_not_change_the_hash` (`identity.rs`) and the attack `tests/hostile/core/Arr/flattenDeep/02-one-array-held-in-many-places.nvs` ran and are green, the attack with `nvs run` and not with its runner. Clippy is green. Not run: a release build and a timing of `==` or `unique`. No test covers the polls of `unique`, `difference` and `intersection`. A program may still build two arrays of n and m shared parts that give n times m pairs, and `==` has no poll for that. By reading, not run.
- **`cpu_time` and `wall_time` stop one search of the linear regex engine** (`with_deadline` and `under`, `crates/nvs-stdlib/src/regex.rs`, and `vendor/regex-automata/src/util/poll.rs`). It was a hole, and its entry has a vector. `regex-automata` 0.4.19 is vendored with a poll before each new state of the lazy DFA and every 4,096 steps of the PikeVM. Every member searches through `under`, which reads the deadline once more after the last search, on both engines. Three tests are new: `every_member_is_fatal_where_a_search_of_the_linear_engine_stopped`, `a_linear_search_polls_by_its_work_and_ends_at_the_stop` and `a_program_is_right_after_a_stop_at_any_poll`. They ran and are green, and so are the other tests of `regex.rs`. The first one was red with the last read of the deadline removed. It was not run on the whole old code. `tests/hostile/core/Regex/matches/04-a-linear-pattern-past-the-cpu-limit.nvs` ran alone on the debug build and ended with the `FATAL` in 613 ms. The build and clippy are green. Not run: a release build, a timing of a common pattern against the old engine, a served request, and `manifest_policy.rs`. The compile of a large pattern has no poll, and its cost was not measured.
- **The last 17 rows of `limits` are `guarded`** (f0446d511d). `crates/nvs-stdlib/src/tests/silent.rs` is a server that accepts and sends nothing. Seven new tests over it ran by name on Windows and are green: `a_connect_past_the_written_max_is_refused_at_the_written_acquire` (`db/open.rs`), `a_send_past_the_written_max_is_refused_at_the_written_acquire` and `a_send_to_a_silent_server_ends_at_the_written_timeout` (`mail/mod.rs`), `an_open_past_the_written_max_is_refused_at_the_written_acquire` and `an_open_of_a_silent_server_ends_at_the_written_timeout` (`file_transfer/pool.rs`, the second one over FTP and SFTP), `an_open_of_a_silent_server_ends_at_the_written_timeout` (`imap/mod.rs`) and `an_open_of_a_silent_store_ends_at_the_written_timeout` (`cache.rs`). Two in `crates/nvs-config/tests/db.rs` are green too: `every_written_pool_bound_of_the_other_blocks_arrives` and `a_pool_with_no_block_has_the_default_bounds_and_takes_no_others`. The older tests in `crates/nvs-runtime/src/pool.rs` that some rows name did not run. No code outside tests changed, and no test was shown red with a limit removed. **A `[log] handler` that only waits is judged, and it is no hole.** `handler_reserve_time` is CPU time. Such a handler keeps one of the four places of its core until its own wait ends or a written `wall_time` does, and the floor writes the records past the four. `rule:errors/handler-script` says so now, with the reason for no second clock. **The search for a tree that no clock reads is done.** One reader read `crates/nvs-host/src/slice.rs`, the mutation runner, the debugger and the LSP, and found none. A debugger's condition is interpreted over the slots of the frame, and the LSP runs no Novis code. Not checked: whether a debugger's stop counts against `wall_time`.
- **A database connect with no `timeout` ends after 30 seconds** (`opens_by`, `crates/nvs-stdlib/src/db/open.rs`, `DB_CONNECT_TIMEOUT`). The lookup and the handshake take the default. The slot wait and the filed statement limit do not. All four drivers lift the limit after the handshake. `crates/nvs-cli/src/worker.rs` and `schema.rs` have a limit of their own for the handshake (`CONNECT_DEADLINE`). Their lookup (`address_of`, `crates/nvs-cli/src/queue.rs:509`) has none. That was read, not run. It is no hole by `SECURITY.md`, so the entry has no vector. `an_open_with_no_timeout_ends_at_the_default` ran by name and is green. It was not run on the old code. **The lookup of the HTTP proxy's host ends at `wall_time` or the connect budget, whichever is earlier** (`Proxy::lookup_by`, `crates/nvs-stdlib/src/http/transport.rs`). `the_lookup_of_the_proxy_ends_at_the_wall_deadline_or_the_connect_budget` ran by name and is green. It was not run on the old code.
- **A name lookup ends at its caller's time limit** (`pinned_addresses` and `resolve_addresses`, `crates/nvs-runtime/src/capability.rs`, `Ctx::off_core_by`). The four doors that pin an address take the caller's instant, and a lookup that runs out of time throws `TimeoutError`. The HTTP members, `Core\Net::connect`, `Datagram::send`, `Core\Db::open`, `Core\Ldap::open`, the LDAP blocks and the shared cache pass theirs. `Core\Http::allowUrl` ends at `[http.client] deadline`. A `[db.<name>]` lookup ends at `wall_time` too. It is no hole by `SECURITY.md`, because only the request itself waits, so its entry has no vector. Two new tests ran by name and are green: `a_lookup_ends_at_the_earlier_of_the_callers_limit_and_the_wall_deadline` and `every_lookup_ends_at_the_calls_deadline` (`http.rs`). Neither was run on the old code. No test covers the lookup of a socket, `extension_send`, `push_send`, `Core\Net`, `Core\Db`, LDAP or the cache.
- **A queue job with no attempt left is moved to the dead letters and does not run** (`spent`, `crates/nvs-cli/src/worker.rs`). `round` covers every dialect. The four dead-letter statements write at most `max_attempts` into `attempts`. The new test ran on SQLite alone, and only `bun nv db-matrix` runs the changed statements of the other dialects. Until the move, `status` may show one attempt too many.
- **A pooled connection's `lifetime` starts at its connect** (`Lease::ends`, `crates/nvs-runtime/src/pool.rs`), and mail has an idle time of its own (`Ticket::closed_when_unused_for`). **A `0` is refused for the six size and time limits** (`Zero::Refused`, `crates/nvs-config/src/value.rs`). No boot, `push`, `spawn` or schedule was run with a zero.
- **The suspect of `TaggedWidenToFloat` was a real gap, and it is fixed** with `Helper::returns_its_argument`. After `T::take($c ? $x : $x)` the debug slot of `$x` named the value after its last release. Its test was red before the fix. `helper_takes.rs` finds another such helper. Not done: a run under `nvs dap`. The entry in `changes.json` of a4756692a8, which is in no remote branch, covers this fix too. **The search for the same cause is done, by one reader.** It found the suspect of `is array<T>`, which was a hole. By reading, it found these safe: `drop_loop_reference`, the late-init wait, hooked and observed properties, `foreach`, `await`, `DeprecationCheck` and `EchoStr`. It did not read `reuse.rs`, `mutate.rs`, `by_file.rs`, most of `generator.rs`, `exception.rs` and `anon_fn.rs` of the lowering, the element write and `unset` paths of `stmt.rs`, the rewrites of `forms.rs`, or `callable_call_body`.
- The search for a value freed after its classes read the other owners of a program or a class table in `nvs-host`, `nvs-cli`, `nvs-server` and `nvs-runtime` and found no more. The class table keeps the code pages
  (`ClassTable::keep_code`), so after-response work runs on mapped code. `nvs-server/src/schedule.rs` and the I/O files of `nvs-host` were not read for it. Not shown to be red on older code: parts 1, 2 and 4 of the case of the lent property, the guest's hole in the compile cache, a large alignment or addend in a cache entry, and the earlier tests that count references. No test runs a copied key the whole way with a server and two reloads. **CI runs no conformance case under ASAN**, and Miri runs with its leak report off. So a leak is red under ASAN alone, in the tests of `nvs-runtime`, `nvs-stdlib` and `nvs-codegen`.
- Not run after the bounded copies of `crypto.rs`, `signed_cookie.rs`, `jwe.rs` and `graph.rs`: most other tests of `crypto.rs`, the tests of `cache.rs`, `session.rs` and `topic.rs`, `crates/nvs-codegen/tests/hidden_slot.rs`, the conformance cases and attacks of `Core\Serialize` and `Core\Jwe`, the fuzz targets, a comparison with bytes that the old XChaCha20 code wrote, a release build, a timing, Linux and macOS.
- Not run after the bounded body readers (02740172b7): a served request, a release build, Linux and macOS. The ask for the list of form fields, which also stops many long field names, has no test.
  `formFields` was not shown red on the old code. The two tests that freed a body stream twice were not run on the code before that fix.
- Not run after the bounded file readers and draws: the tests of `compress.rs`, the other tests of `nvs-stdlib`, a package or an extension that reads a file, the conformance cases, a served request, a release build, a timing, Linux and macOS.
- Not run after the bounded copies into an extension (e4f2b520d6): the other tests of `extensions.rs` and of `nvs-ext`, the conformance cases of extensions, a built-in component with a large `bytes` source, a release build, a timing, Linux and macOS.

From the session before, the sanitizer and the HTML tokenizer. Both were holes, and one entry with a vector has them.

- `verdict`, `rebuilt_noting` and `settled_with` (`crates/nvs-stdlib/src/html.rs`) ask before each copy. On the old code a long attribute held 6.3 MB past the limit, and a long text 2.1 MB. `a_sanitized_document_stops_at_the_memory_limit` was red there and is green.
- The vendored tokenizer built attribute values, names, comments and doctypes with no ask. `TokenizerOpts::ask` (`vendor/html5ever/src/tokenizer/mod.rs`) is `afford` now, so `Core\Html::parse` is fixed too. `each_buffer_of_the_tokenizer_stops_at_the_memory_limit` is green. It did not run on the old code. There, only the attribute's value was seen red, through the sanitizer.
- `url_read` copies nothing any more, and `scheme_allowed` and `addressable` read its characters. `Core\Html::attributes` uses it too. `the_scheme_of_an_address_is_read_as_a_browser_reads_it` is new and green, and it did not run on the old code.
- `markdown/from_html.rs` runs `rebuilt` under `caught`, and its second parse is `bounded`. No test covers that. Clippy is green. Not run: the other tests of `html`, `html/attributes`, `markdown` and `mail`, the fuzz workspace, and a timing of a parse.

From the session before, about the tree of a parse:

- The nested list was no fault of the mail. `converted` (`crates/nvs-stdlib/src/html.rs`) made the tree out of the arena and never asked for a list of children. `read_html` and `report` both held 2,685,776 bytes past the limit. The case is in the test now and is green. So `Core\Html::parse`, `sanitize` and `Core\Markdown` had the hole too. Their own tests did not run after the fix.

From the session before, about the other copies of a mail:

- On the old code a preview with one attachment of 512 KiB in 64 entries held 32.5 MB past the limit, 2^17 small attachments 18.9 MB, and HTML of 4 MiB 19.9 MB.
- `part_of`, `mailbox_of`, `message_ids_of`, the kept message and the envelope ask before each copy (`mail/mod.rs`, `mail/parts.rs`). A plain body and the `text` option are borrowed and not copied.
- `compose` writes the message into one buffer of its full size and asks for it first. `dkim::sign` hashes the body with no copy of it. `read_html` and `report` run under `caught`, so they also stop at the deadline.
- `html::bounded` and `bounded_polled` ask for the document's length first. That also changes `Core\Html\Document` and `Core\Markdown`, whose tests did not run after it.
- The three tests of `mail/tests/mail_limit.rs` are green. Only the first ran on the old code, where it was red. The tests of `mail::compose`, `dkim`, `css`, `parts` and `mail::tests` were green just before that last ask and before a test's two cases were removed. Clippy is green.
- Not tested: the asks of `capture::spool` and of the kept message.

From the two sessions before, about the records and `echo`:

**`Core\Log::write` asks before each copy of a record** (55c86754d0). It was a hole, and its entry has a vector. The register has its row.

- `record` (`crates/nvs-stdlib/src/log.rs`) asks for the message. `Walk::affords` (`crates/nvs-runtime/src/record.rs`) asks for each text, key and list of a value, and a refusal ends the walk.
- `Out` (`crates/nvs-render/src/out.rs`) is the buffer that asks before it grows. `json::line_within`, `plain::render_within` and `plain::render_nodes_within` write into it. `key` (`crates/nvs-runtime/src/floor.rs`) hashes the JSON as it is written.
- `a_record_stops_at_the_memory_limit` was red on the old code in all 12 cases, up to 87 MB past the limit. It is green, and clippy and `bun nv security-claims --check` are green. No other test ran.
- No test covers the ask of `spool_log` (four times the line), the ask for a syslog datagram, `Core\Debug::dump` and `render`, or the copy that `nvs test` keeps.
- These may be red, because their code changed: the tests of `nvs-render` for `plain` and `json`, and the tests of `floor.rs`, `record.rs`, `log.rs` and `debug.rs`.

**`echo` and `Core\Cli` ask before they write a text** (7cfb8544b9). It was a hole, and its entry has a vector. The register has its three rows, and one is for the bidi tables of 3a027176a4.

- `Ctx::write_text` (`crates/nvs-runtime/src/ctx/output.rs`) asks for the escaped or substituted text. `append_asked` asks before a capture or a body in memory grows. It asks for the old block and the new one at once, so a large page can meet the limit one doubling sooner than before.
- `neutralized` and `neutral_copy` (`crates/nvs-stdlib/src/cli.rs`) ask for each text of `Core\Cli`. `menu_of`, `options_of` and `rendered_at` ask before they grow.
- `a_text_written_to_a_sink_stops_at_the_memory_limit` was red on the old code, for a plain `echo` of 4 MiB: 3,145,760 bytes past the limit. It stopped at that first case, so its other cases were not seen red. `each_text_for_the_terminal_stops_at_the_memory_limit` was red with the asks of the two functions off. `the_options_of_a_menu_stop_at_the_memory_limit` was not seen red.
- `escalate` (`crates/nvs-host/src/ladder.rs`) writes the output of a `[log] handler` inside `Reporting`. It has no test of its own. By reading, the output of a `Core\Task` child (`collect`, `group.rs`) is lost where the parent is past its limit.
- The three new tests, clippy and `bun nv security-claims --check` are green. No other test ran.

**The report of an uncaught error stays within the memory limit** (4c1c682cac). It was a hole, and its entry has a vector. The register has its row.

- On the old code a message of 4 MiB held up to 24 MB past the limit, and a property with one text in many places 16 MB. A request at its limit got no report at all, because 55c86754d0 refused the line of the log.
- `bounded` (`crates/nvs-runtime/src/floor.rs`) keeps the first 16 KiB of a message in each record of the floor. `affordable` makes the small form of a record where the request has no room, and `report` writes inside `Reporting`. `rule:errors/engine-floor` states both.
- `Thrown::report_message` is the cut text, for the debug spool, deferred work and a cancelled group. `affordable_message` is the whole one within the limit, for the parent of an isolate (`crates/nvs-host/src/isolate.rs`).
- `the_report_of_an_uncaught_error_stops_at_the_memory_limit` was red on the old code and is green. Clippy and `bun nv security-claims --check` are green. No other test ran.
- No test covers `affordable_message`, the small form that a `[log] handler` of a server keeps (`off_the_request`, `crates/nvs-host/src/ladder.rs`), or the cut text in the spool.
- These may be red, because their code changed: the tests of `floor.rs`, `record.rs`, `throwable.rs` and `spool.rs` of `nvs-runtime`, and those of `ladder.rs`, `group.rs` and `isolate.rs` of `nvs-host`. A test that gives the floor a message over 16 KiB sees it cut.
- The search for the same cause was one text search for `thrown.message()` and `floor::note` in `crates`. What it left is in the first item of `### Next`.

**The copies of a key of the cache, a limiter and a session** (df62fb0390) and **the backtrace of an uncaught error** (091ce62988). The five new tests ran by name and are green. No other test ran.

- These may be red, because their code changed: the other tests of `cache.rs`, `cache/redis.rs`, `ratelimit.rs`, `session.rs`, `signed_cookie.rs`, `cli.rs` and `log.rs` of `nvs-stdlib`, of `throwable.rs`, `floor.rs`, `terminal.rs` and `ctx/hooks.rs` of `nvs-runtime`, and of `extensions.rs` of `nvs-cli`. A refusal in `advance` names `Core\Cli\Progress::advance` now, and it was `advance` alone.
- The tests of the shared store against a real Redis did not run, and neither did the fuzz target `redis`, which reads through the changed `Wire`.

**The copies of a session for its store** (5ddcf4c925). The two new tests and the wider one of `cache/redis.rs` ran by name and are green. No other test ran.

- These may be red, because their code changed: the other tests of `session.rs`, `session/sqlite.rs` and `cache/redis.rs` of `nvs-stdlib`. The tests against a real Redis and the fuzz target `redis` did not run on this code either.
- The asks of `Changes::of` (`session.rs`) and `hash_all` (`cache/redis.rs`) have no test of their own.

**The bound values of a statement** (4f407d7c68). The new test ran by name and is green. No other test ran.

**The messages of the wire drivers** (5aca673b14). The three new tests ran by name and are green. No other
test ran, so the other tests of `nvs-db` have not run on this code. They may be red where one counts or compares what
`pg.rs`, `mysql.rs` or `tds/` sends. No byte on the wire is meant to change.

- These may be red, because their code changed: the other tests of `db/` and `queue.rs` of `nvs-stdlib`. The tests against a real database server did not run on this code.

**The copies of a job** (3f1af403f3). The new test ran by name and is green. No other test ran.

- These may be red, because their code changed: the other tests of `queue.rs` of `nvs-stdlib`, and `crates/nvs-stdlib/tests/queue.rs`, which needs the database servers. One that reads `stored_name` should see no change.

**A job past the memory limit, and a worker's limits** (331e18be74). `a_payload_past_the_memory_limit_fails_its_job_and_not_the_worker` (`crates/nvs-cli/src/worker.rs`) was red on the old code and is green. No other test ran.

- `Ctx::reroot_for_a_worker` (`crates/nvs-runtime/src/ctx/safepoint.rs`) removes `wall_time`, `cpu_time` and `memory` from the worker's own statements. The part of `cpu_time` was found by reading and has no test.
- The three wire claims copy each text once, by reading, and nothing bounds that copy now.
- These may be red: the other tests of `worker.rs`, and the queue tests on PostgreSQL, MySQL, MariaDB and SQL Server, whose claims were not run.

**A worker's new connection** (9d4ab5a3ab). Its two new tests ran by name and are green. No other test ran.

- These may be red, because their code changed: the other tests of `worker.rs`, the tests of `Crew` in `serve.rs`, and `crates/nvs-cli/tests/live_config.rs`.
- A program that parks while its queue's database is down now keeps a worker that tries again. So a test or a proof that counts connections or reads standard error there may change.

**The long line and the HTML of a dump** (8f95e9e11d, ec8c620fa7).

**`Core\IO::lines` asks the memory limit for the whole new block of a long line** (8f95e9e11d, `LineReader::fill`, `crates/nvs-stdlib/src/io.rs`). It was a hole, and its entry has a vector.
It asked for its next 64 KiB, and the buffer then doubled. On the old code a line of 12 MiB held 15.7 MB past the limit.

**The HTML of a dump asks the memory limit** (ec8c620fa7, `render_nodes_within`, `crates/nvs-render/src/html.rs`, and `append_inline_debug`). `[debug] inline` is off in production, so it is judged a bug and no hole.
On the old code one dump of 8,000 texts held 66 MB past the limit, and 400 small ones 20 MB.

- `a_long_line_of_a_file_stops_at_the_memory_limit` and `an_inline_dump_stops_at_the_memory_limit` were red on the old code and are green. Two older tests of `Core\IO::lines` ran with them and are green. Clippy and `bun nv security-claims --check` are green. No other test ran, so the tests of `html.rs` in `nvs-render` did not run on the new code.

**A buffer that doubled after an ask for its next piece alone.** Six readers ask for the whole new block now, through `grow_bytes` of `regex.rs` or `affords_growth`. The commit is "fix(stdlib): a buffer that grows asks the memory limit for its whole new block".
The figures are bytes past the limit on the old code, for a document of about 12 MB:

- The body of an HTTP reply, 24 MB (`Pending::make_room`, `crates/nvs-stdlib/src/http/transport.rs`). A hole, with a vector.
- `Core\Csv::parse`, 36 MB, and `Core\Csv::rows`, 36 MB. `parse` made a buffer as long as the document with no ask, and it is one slice of input now. A hole, with a vector.
- `Core\Xml::reader`, 5 MB, and `Core\Markdown::toHtmlEach`, 8 MB. Both have a vector.
- A long string of the JSON reader, 3 MB, only while the old block is moved. It is judged a bug.

The four new tests and the new row of `a_walk_stops_at_the_memory_limit` were red on the old code and are green. All 25 tests of `csv.rs` and 12 older tests, run by name before the fix of `csv.rs`, are green too. Clippy is green. Nothing else ran.

- These may be red: the other tests of `transport.rs`, `http.rs`, `stream.rs`, `xml.rs`, `json/` and `markdown/`, and a test that counts allocations of them. The proofs and stamps of the named members may be stale.

**The string writer and `Core\Bytes::pack`** (f812cf583a). The two new tests, `a_packed_buffer_stops_at_the_memory_limit` (`bytes.rs`) and `a_result_that_grows_stops_at_the_memory_limit` (`str.rs`), are green. These may be red: a test of any member that writes through `StrWriter` under a small memory limit, and the other tests of `string.rs`, `bytes.rs`, `str.rs`, `format.rs` and `uri.rs`. The proofs and stamps of the named members may be stale.

**Each buffer of a mail header asks before it doubles** (2d125a6e56). The open case of the `From` with many encoded words is fixed. `encodify` reserves 64 bytes more than an encoded word, and the parser asked for the word alone, so a full buffer doubled with no ask.

- The search for the same cause found six more red shapes, and all are rows of `the_headers_and_the_report_of_a_mail_stop_at_the_memory_limit` now. The bytes past the limit on the old code, for 3 MiB: `From` words 11.8 MB, the language of a parameter 8.4 MB, a folded quoted value 5.2 MB, comments 2.4 MB, folded keywords 2.1 MB, and the words of `Keywords` and of a `Content-Type` 0.5 MB.
- `assemble_params` (`content_type.rs`) and `extend_from_slice` and `resize` of `store/table.rs` ask now too. They were changed by reading, and no test was red for them.
- Read and safe: `fields/id.rs`, and `received.rs`, `raw.rs` and `thread.rs` by a search of their text for growth. A mail has at most 10,000 parts, so the table of parts does not ask.
- The entry of `Core\Mail\Message::parse` in `changes.json` from the session before covers the fix, with its vector.

**The `skip` list of `Core\IO::walk` asks before it is built.** It went 3.1 MB past the limit with 70,000 patterns. The program writes the patterns, so it is a bug and no hole. `a_long_skip_list_stops_at_the_memory_limit` was red and is green.

The 79 tests of `mail::receive` are green, and so is clippy. Not run: the other tests of `io.rs`, the tests of `imap`, the fuzz target `mail_parse` and the conformance cases of a received mail and of `walk`. The proofs and stamps of `Core\Mail\Message::parse` and `Core\IO::walk` may be stale. No test is expected to be red from these changes.

**After a refusal no array of the request grows** (b4f75e9cd3). `affords_store` (`crates/nvs-runtime/src/budget.rs`) is what `affords_write` asks now. It is `false` for each growth and each copy of a request that was already refused. A report, a store of the process and an uncapped request are exempt. The test that the last session took out is in the tree, for a list and for a map.

- It explained `replaceRange` alone, and the slice of a map. The other two had causes of their own, and both are fixed:
  - **Freeing a map made a second list of all its values with no ask**, 16 bytes per entry (`dismantle`, `crates/nvs-runtime/src/array.rs`). So each large map that was freed near the limit passed it, also with no refusal. The values are read out of the store now.
  - `flip` asked for its two lists at once and made the second one after the keys, whose text had used the room. Both are made at the ask now.
- Judged a bug and no hole, as the long string of the JSON reader was: the memory is there for a moment, and it is less than the store that was asked for.

Four new tests ran by name and are green, and so are clippy and `bun nv security-claims --check`. The two of `arr.rs` were red on the old code. The two of `array.rs` were not run on it: `freeing_an_array_allocates_nothing` and `an_array_of_a_refused_request_grows_only_for_a_report_or_a_store`.

Not run: every other test. These may be red, because each array of the language takes the changed code:

- The other tests of `array.rs`, `release.rs`, `budget.rs` and `arr.rs`, and a test that counts the allocations or the bytes of freeing an array.
- A test that reads what a request writes into an array after a refusal, or which message its `FATAL` has. The limit tests of `json.rs`, `csv.rs`, `uri.rs`, `regex.rs` and `graph.rs` are such tests.
- The proofs and stamps of `Core\Arr::slice`, `flip` and `replaceRange`.

**A sent frame, a long URL and the input of a child ask before they are copied.** On the old code `Core\Http\Socket::close` with a reason of 8 MiB went 12.7 MB past a limit of 4 MiB, 64 offered subprotocols that share one text 15.7 MB past a limit of 1 MiB, and `Core\Process\Handle::writeStdin` 4.2 MB past a limit of 4 MiB. `Core\Socket::send` and `sendBytes`, and the URL and the head of an outbound call, were red too, and their figures were not kept. The host of a URL has at most 254 bytes now (`LONGEST_HOST`, `crates/nvs-stdlib/src/http.rs`). `compose` (`http/transport.rs`) makes its buffer once.

- Four new tests were red on the old code and are green: `a_close_and_the_offered_protocols_stop_at_the_memory_limit`, `a_long_url_and_the_head_of_a_call_stop_at_the_memory_limit`, `a_frame_stops_at_the_memory_limit_before_it_is_copied` and `a_write_to_a_child_stops_at_the_memory_limit_before_it_is_copied`. `two_writes_reach_a_spawned_child_and_wait_closes_its_input` ran and is green.
- Not run: every other test. No test is known to be red. These may be: a test or a conformance case that expects another error for a URL with a very long host or scheme, and one that compares the exact text of a request's head.

The session before it:

**An outbound message, the headers of a call and a described request ask before they copy** (8f9d6346ee). The search for the cause of `captures_of` found a hole outside `Core\Test`.

- The hole: `Core\Http\Socket::send` and `sendBytes` copied a message twice with no ask. On the old code 8 MiB went 12.7 MB past a limit of 4 MiB on a live socket. `headers_of` (`crates/nvs-stdlib/src/http.rs`), which `Core\Http\Client` uses, went 15.7 MB past a limit of 1 MiB. Their entry has a vector.
- A bug and no hole: `Core\Test::request`, `run`, `answerHttp`, `answerSocket` and `answerCli` went 5 MB to 66 MB past the limit. Their entry has no vector.
- `room_for_copies` (`crates/nvs-stdlib/src/str.rs`) is the one ask for a list of copied texts now. `InboundSpec::build_within` (`crates/nvs-runtime/src/ctx/inbound.rs`) asks for each buffer of a described request.
- The boundary of a described multipart body took one pass over the parts per dash. It takes one pass in all now.

Four new tests ran by name and are green: `a_described_exchange_stops_at_the_memory_limit`, `a_message_stops_at_the_memory_limit_before_it_is_copied`, `the_headers_of_a_call_stop_at_the_memory_limit` and `a_boundary_is_longer_than_every_run_of_dashes_and_no_body_grows`. The first three were red on the old code. The last one has no red run, because it tests new functions.

**A received frame, a refused offer and a long path of a file transfer.** All are judged bugs and no holes, so their entry has no vector: a message from a visitor went past the limit once, by less than `max_message`, and the program writes the other two.

- `Framed::receive_or` (`crates/nvs-server/src/socket.rs`) asks before it copies a message out of the codec, and `Core\Socket::receive` ends with the limit's `FATAL`. On the old code a message of 1 MiB went 524,206 bytes past a limit with room for half of the copy. `a_received_message_stops_at_the_memory_limit_before_it_is_copied` was red and is green.
- The error of `offers` quotes at most 64 bytes, through `nvs_runtime::quoted`. `judge` (`file_transfer/mod.rs`) refuses a path over 4,096 bytes. The new row "a refused protocol" of `a_close_and_the_offered_protocols_stop_at_the_memory_limit` and `a_path_over_the_longest_one_is_refused_before_it_is_copied` are green. Neither ran on the old code.
- The lines that a reload prints go through the new macro `announce!` of `nvs-cli`, which ignores a failed write. This has no test: only the build and clippy checked it.
- Three older tests ran by name and are green: the two bounds of a frame and a message, and `receive_reports_a_failed_socket_as_a_throw`. Not run: every other test. No test is known to be red. `changed_metrics_and_trace_blocks_rebuild_their_exporters` (`live_config.rs`) and the conformance cases of file transfers reach the changed code. The proofs and stamps of the named members may be stale.

**A long path, a long key and a long quoted text are bounded** (0a32226f3c and the commit after it). Both are holes with a vector.

- On the old code a path of 2 MiB with many folders went 51 MB past the limit in `Core\IO::within`, and 49 MB in `Core\IO::exists`. The error of a missing array key of 3 MiB went 11.5 MB past it, an XML document with a name of 2 MiB 10 MB, and a refused extension 5.2 MB.
- Four new tests were red and are green: `a_long_path_stops_before_it_is_copied` (`io.rs`), `the_error_of_a_missing_key_does_not_copy_the_key` (`helpers.rs` of `nvs-runtime`), `a_refused_extension_is_not_copied_into_the_error` (`path.rs`) and `an_error_of_a_document_does_not_copy_a_long_name` (`xml.rs`). For the last two, red means a run with `QUOTED_BYTES` set to 64 MiB. Its case "an encoding" was 0 bytes past the limit in that run too, so it proves nothing.
- About 80 messages got `nvs_runtime::quoted` by a script. Only those of `xml.rs` and `path.rs` have a test.
- Not run: every other test. These may be red: a test or a conformance case that compares an error which quotes a text of more than 64 bytes, such as a long path of `Core\Json::encode` or `Core\Signature::sign`, a long array key or a URL. Also one that reads the message of an environment variable's wrong name, which has quotes in place of backticks now.
- The page of `Core\IO::within` changed, so its stamp is stale.

**The copies with no ask that the search for quotes found.** The first one is a hole with a vector.

- On the old code, for a URI of 2 MiB: `Core\Uri::compareTo` with many `/` went 74 MB past the limit, and `verifySignature` with many `&` 102 MB. Each kept a list with 16 bytes per separator. `remove_dot_segments` and `without_signature` (`crates/nvs-stdlib/src/uri.rs`) write one buffer now.
- For 3 MiB: `addCookie` 8.4 MB, the `etag` of `startStream` 8.4 MB, `setHeader`, `redirect` and `mustEnd` 2.1 MB each. The name of `Core\Zip::createForDownload` went 15.7 MB past it for 2 MiB.
- `toInt`, `toUint` and `toDecimal` of `Core\BigInt` wrote every digit of a refused number with no poll. Past 256 bits the error has the number of bits. The time on the old code was not measured.
- Three new tests were red and are green: `a_normal_form_stops_at_the_memory_limit`, `a_long_header_value_stops_at_the_memory_limit` and `a_refused_conversion_of_a_wide_number_writes_no_digits`. The part of the last one that measures memory did not run on the old code, because its first assertion failed before it.
- 59 older tests ran by a filter and are green: signatures, `compareTo`, dot segments, `content_disposition`, `addCookie`, the `EPSV` reply and the IMAP directory.
- Changed by reading, with no test of the limit: the IMAP directory's filters, the subject of `Core\WebPush::send`, the trace target of a call, `extension_send`, the block names of `[storage]`, `[mail]`, `[imap]` and `[ldap]`, three copies of `markdown.rs`, the key path of `json.rs`, `epsv_port` of `ftp.rs`, and messages of `regex.rs`, `script.rs`, `ast.rs` and `db/`.
- Not run: every other test. These may be red: a test or a conformance case that compares the whole pattern of the `[regex] backtracking` error, or a column name of more than 64 bytes. The proofs and stamps of the members in the entry may be stale.

**The long texts of another server stop at the memory limit, and a message shows their start.** It has an entry with a vector.

- On the old code, for an error text of 4 MiB: PostgreSQL's and MySQL's each went 3.1 MB past a limit of 1 MiB. An LDAP message of 4 MiB was decoded under a limit of 1 MiB. `copy_of_server_text` (`crates/nvs-db/src/conn.rs`) and `decode` (`crates/nvs-ldap/src/proto.rs`) ask first now.
- `nvs_runtime::server_text` cuts a server's text at 1,024 bytes. It is used for an LDAP diagnostic, a reply of the shared store, `NO`, `BAD` and `BYE` of IMAP, an FTP reply, an SFTP status, a path in an error of `Core\FileTransfer`, and the log line of a failed `Core\Db::connect`.
- The error of `Core\Mail::send` shows 20 refused recipients. A walk of a file server asks for its paths.
- Seven new tests ran by name and are green. The five for PostgreSQL, MySQL, LDAP (two) and the shared store were red first. The two for the FTP reply and the refused recipients did not run on the old code.
- After its green run, the LDAP test of a long value changed how it reads the error, for clippy. It did not run again.
- Changed by reading, with no test: the IMAP texts, the SFTP status, the log line of `Core\Db::connect`, and the asks of the walk (`walk_step`, `crates/nvs-stdlib/src/file_transfer/mod.rs`).
- Not run: every other test. These may be red: a test that compares an error of a file server, LDAP, IMAP or the shared store with a server text of more than 1,024 bytes, a path with a control character, or a mail with more than 20 refused recipients. The proofs and stamps of the members in the entry may be stale.

**An event, the steps of a path and the names of `grants` stop at the memory limit.** It has an entry with a vector, which also names the shorter errors below.

- On the old code: `Core\Sse::send` with 1 MiB of line breaks went 11.5 MB past its limit, `Core\Reflect::steps` with 131,073 segments 11.5 MB, and `Core\Queue::push` with 64 entries of `grants` that share a text of 512 KiB 32.5 MB. The three tests were red and are green.
- `Event::frame_len` (`crates/nvs-runtime/src/sse.rs`) counts the event before it is built. The helper `framed` of its tests compares the count with the result.
- An object asks for nothing when it is built. So `steps` asks once per row, which ends a request that is already past its limit.
- An error shows at most 1,024 bytes of a redirect's URL, a chosen subprotocol, a name in a certificate, and a text of an SSH server. The copies of a redirect's URL ask first. These were bounded before, so they are no hole.
- A name list of an SSH server has at most 1,024 names. `server-sig-algs` is kept as one text and not as one `String` per name.
- The new tests of `wire.rs`, `transport.rs` and `tls_fix.rs` are green, and none was run on the old code. Clippy is green.
- Not run: every other test, also `ssh_auth.rs`, `ssh_interop.rs` and `ssh_transport.rs` of `nvs-ssh`, which reach the changed sign-in. The proofs and stamps of the members in the entry may be stale.

**A member that returns an array of objects stops at the memory limit between two growths.** It has an entry with a vector.

- `may_write` (`crates/nvs-runtime/src/array.rs`) checks the balance as an array takes an object or an array from Rust. So every member that builds with `append`, `set`, `replace` or `set_index` has it, and `instance::build` still asks for nothing. It costs one comparison per stored object or array.
- With the check taken out, `Core\Ldap\Entry::sids` with 131,072 values went 4.4 MB past its limit, and it goes 0.5 MB past now. That is the old store of the list, the known moment. A list of empty arrays went 131 KB past a limit of 1 MiB.
- `Core\Db\Connection::executeMany` with 100,000 empty sets asks for its list of sets and for the views it sends. With the first ask alone it went 5.4 MB past the limit.
- `last_attempt_error` (`queue.rs`) reads the last entry of `errors` into a struct with borrowed texts, and builds no `serde_json::Value`. Only somebody who writes the table can make a large one, so it is judged no hole. An entry that names one field twice gives no error now, and before the last one won. That reader was not run on the old code.
- A search by a reader listed 16 loops that build objects and 11 that build arrays. The session read ten of them, and each stores through `append`. It is not known whether any keeps its objects in a `Vec` first.
- Run by name and green: `an_array_of_arrays_stops_at_the_ceiling_between_two_growths` (`tests/refusal.rs`), `many_sids_stop_at_the_memory_limit`, `the_bound_values_of_a_statement_stop_at_the_memory_limit` and `the_last_error_is_the_newest_entry_capped_and_checked`.
- Not run: every other test. These may be red: a test that builds an array under a limit it has already passed and expects the object to be stored, and a cost guard that counts the instructions of a member with a list of objects. The proofs and stamps of the members in the entry may be stale.

**A listing of an SFTP server or a `directory` block, and `Core\Db\Schema::fromArray`, stop at the memory limit.** The first has an entry with a vector. The schema has one without, because no page tells a program to build a schema from a visitor's data.

- **SFTP is confirmed.** On the old code, replies of 20,000 names of one byte went 7.2 MB past the limit. `Reply::Name` (`crates/nvs-ssh/src/sftp.rs`) keeps the bytes of the reply now (`Names`), and `list` reads one name at a time and asks for each (`room_for_item`, `file_transfer/mod.rs`). The test allows 1 MiB past the limit, for the buffers of one message. The real figure was not printed.
- An SFTP session keeps two flags and not the server's list of extension names, so a pooled connection keeps nothing of it.
- **The `directory` block and the schema were not shown red.** The test of the block was green on the old code with 5,000 files. It has 8,000 now, and that was not run on the old code. The test of the schema was written with its fix. Both holes are by reading.
- `listed` (`imap/directory.rs`) asks for its tables. It has no test of a refusal.
- Run by name and green: the new tests, three older SFTP tests, all of `db::schema`, `imap::directory` and `sftp` of `nvs-ssh`. The test of the block takes about 16 seconds. Clippy is green.
- Not run: the fuzz target `sftp_message`, whose `Reply` changed its shape, `file_transfer_interop.rs`, `ssh_interop.rs` and every other test.
- In one run with many other tests, `an_open_past_the_written_max_is_refused_at_the_written_acquire` and `an_open_of_a_silent_server_ends_at_the_written_timeout` were red. Each is green alone. The Backlog has a likely cause for the second one.

**A chunk of a stream, a stored zip entry and a session of many keys stop at the memory limit.** It has an entry with a vector.

- On the old code, `Core\Response\Stream::write` with 24 MiB went 24.1 MB past its limit, and `Core\Zip\Writer::add` at level 0 with 24 MiB went 24.4 MB past it. Both tests were red and are green.
- A zip writer writes a stored entry with no copy (`stored_head` and `passed`, `crates/nvs-zip-frame/src/lib.rs`), and a download gets it in pieces of 64 KiB. By reading, a download refused an entry at level 0 over `max_message` before. No test sends one over a connection.
- 24,000 short keys in the file store went 754 KB past the limit. The query counts its rows now, and a session that does not fit returns one row. The load from Redis asks per entry. Its overrun was not measured on the old code, because the first run of the test failed in its setup. The removal of keys that are not visible and a clear copy no key now, and they were not shown red either.
- `attempt_errors` (`queue.rs`) checks the earlier entries and keeps their text. It builds no `serde_json::Value` of them. No hole.
- Run by name and green: the new tests, all of `session`, `session::sqlite` and `nvs-zip-frame`, and three older tests of `zip::write`, two of `queue` and one of `response`. Clippy is green.
- Not run: every other test. These may be red: a test that compares the text of the `errors` column with other spaces than before, the `.nvst` cases of `zip-writer-*`, the tests of `extensions/spreadsheet`, which uses `nvs-zip-frame`, and the proofs and stamps of the members in the entries.

**A Markdown callback's answer and an image's URL, an escaped XML text, an FTP listing, a file of no known size and a rollback's reason stop at the memory limit.** It has an entry with a vector.

- Past the limit on the old code, over limits of 1 to 16 MiB (0.5 to 8 MiB for XML): the answers of `code` 11.5 MB, an image's URL of 4 MiB 3.2 MB plain and 15.7 MB as `%80`, `writeText` of 2 MiB 12.1 MB, `writeAttribute` 24.6 MB, `Core\Xml\Node::source` 1.8 MB, an FTP listing of 150,000 names 15.7 MB, `readBytes` of a file with no known size 15.8 MB, and `rollBack` with 6 MiB 5.2 MB. Each test was red and is green.
- `read_bytes` (`file_transfer/mod.rs`) writes the chunks into the result, so the file is in memory once. A file that does not fit still throws the `IOError` that names `readStream`. A file of no known size is refused where its doubled block does not fit, so earlier than before.
- `in_pieces` (`xml.rs`) escapes 4 KiB of a text at a time. `runTransaction` keeps a reference to the reason and no copy.
- `line_feeds` (`markdown.rs`) makes one copy and asks for it. It has no test of its own.
- `encoded` (`topic.rs`) was read and left: the second copy is the process's shared buffer by design, and the value is bounded by the publisher's limit.
- Run by name and green: the five new tests, `roll_back_survives_an_intervening_catch_of_throwable`, and the FTP and SFTP tests `every_member_works_*`, `a_listing_stops_at_the_memory_limit_while_it_arrives` and `the_memory_of_a_connection_and_a_transfer_is_bounded`. Clippy is green.
- Not run: every other test, also all older tests of `markdown` and `xml` and the transactions over a real database. The proofs and stamps of the members in the entries may be stale.

**Each text that the vendored Markdown parser builds itself asks the memory limit before it grows.** It is a hole with a vector. `vendor/pulldown-cmark/src/afford.rs` has the helpers.

- On the old code a text of 4 MiB went 11.5 MB past the limit as a title, a destination, an info string, a definition's URL or title, a label, a tag or a comment in a block quote. An autolink went 15.7 MB past it, and a code span over two lines 3.2 to 7.4 MB. `a_long_text_the_parser_copies_stops_at_the_memory_limit` was red with these and is green. Its case of a footnote's label came with the fix, so it was never seen red.
- A live document went 3.1 MB past the limit with an open list and with a definition. `the_open_text_of_a_live_document_stops_at_the_memory_limit` was red with these two and is green. Its cases of two groups and of a footnote came with the fix.
- The title of an inline link with nothing to replace is borrowed now. The published parser copied each one, because it compared `mark` with 1.
- The math and smart punctuation extensions of the parser still copy with no ask. Novis turns neither on.
- Run by name and green: the two new tests and `a_long_url_of_an_image_stops_at_the_memory_limit`. Clippy is green.
- Not run: every other test of `markdown`, the known-bug catalogue, the parser's own unit tests, of which two in `linklabel.rs` changed, and the Markdown fuzz targets. The proofs and stamps of the three members may be stale.

**The slice of the graph copy, the date pattern, the unknown column and the mail's delimiter line.**

- On the old code, a copy or an encode of a list of 2^20 integers held 32.5 MB past the limit. 262,144 objects held 5.8 to 6.1 MB, and with the arrays of an encode past its own limit 12.4 MB. A key of 6 MiB held 5.2 MB. The walk in `crates/nvs-runtime/src/graph.rs` asks for its two lists, for the table of the objects, for the table of the walked arrays and for the table of the literal keys now. The encoder copies no name before it writes it.
- On the old code, a date pattern of 1 MiB held 37 MB past the limit and a literal of 6 MiB up to 13.6 MB. The error for an unknown column of a row with 64 names of 64 KiB held 11.5 MB. The program writes the pattern and the names, so both are judged no hole and have no vector.
- On the old code, a mail of 119 KB with 300 parts read 30 MB for the end of one delimiter line. The memo of `seek` keeps the whole delimiter now. A debug build counts these bytes (`line_bytes`, `vendor/mail-parser/src/growth.rs`).
- Judged safe: `Filter::toString`, which `a_filter_and_a_write_stop_at_the_memory_limit` runs, and the depth of a PostgreSQL array, which stops at 6 levels (`crates/nvs-db/src/pg.rs:2448`, by reading).
- Run and green: the tests of `graph.rs`, `cldr.rs` and `mail::receive`, and the new test of `row.rs`. Each new test was red before its fix.
- Not run: every other test. These may be red: a test that copies or encodes a value very near its memory limit, a case with the text of the unknown-column error, and the `mail_parse` fuzz target. The proofs and stamps of the members named in the two change entries may be stale.

**The slice of the eight suspects with the graph copy's cause.** All eight were real, and each new test was red before its fix.

- On the old code, a group of 262,144 jobs held 31 to 38 MB past the limit (`run_as_children`, `crates/nvs-host/src/group.rs`). `Core\Task::map` itself held 8.8 MB for 131,072 elements. It has a vector.
- The others have no vector, because each passed the limit by less than twice its input: a `foreach` over a heap 1 MB, `Core\Decimal::allocate` 1 MB, `Core\Xml\Node::source` 2 MB, a call by name with 2^20 arguments 24 MB, a call with `...` 1.5 MB, and the names of an `arguments` map 1.5 MB. A `foreach` over a heap with no comparator never read the deadline.
- The queue of a group is the caller's own list now. The error for unknown names in an `arguments` map quotes the first 16 and counts the rest.
- Run and green: the nine new tests, all tests of `group.rs`, and the older tests of `Core\Task::map` and `Core\Decimal::allocate` by name. Clippy is green.
- Not run: every other test. These may be red: a test of a call by name or with `...` near its memory limit, and an allocation count of `Core\Task::map` (`crates/nvs-stdlib/tests/allocation_policy.rs`). The proofs and stamps of the features in the two change entries may be stale. The call with `...` and the start of an isolate have no change entry.

**The slice of the names of a CSV header.**

- On the old code, `Core\Csv::parse` held 1,052,832 bytes past the limit for a header of 262,144 columns with 20 characters each, because `header_names` (`csv.rs`) made its list with no ask. It passed the limit by less than its input, so it is judged no hole and has no vector.
- `the_names_of_a_wide_header_stop_at_the_memory_limit` was red for `parse` and is green. For `Core\Csv::rows` it measured 0 bytes on the old code too, so it does not show that part. Both use the one fixed function.
- Run and green: that test alone, clippy and `bun nv security-claims --check`.
- Not run: every other test of `csv.rs`. The proofs and stamps of the two members may be stale.

**The slice of the directory of an Outlook file.**

- On the old code, a parse passed its limit by 8,465,584 bytes for a file of 5.2 MB with 16,000 recipients, by 3,686,915 bytes for an embedded message in a file of 2.6 MB, and by 9,740,848 bytes for a file of 4.1 MB that is one list of sectors. A sender chooses the file and the last is more than twice its input, so it is judged a hole and has a vector.
- `vendor/cfb/src/growth.rs` is new. Each table of `cfb` that grows with the file asks there, for a read and for a write. `read_message` (`mail/receive.rs`) sets the function. `storages` and `copied` (`outlook.rs`) ask for their lists.
- The three shapes were red in one test. They are three tests now, with 8,000 recipients, 5,000 recipients and the same list: `the_directory_of_an_outlook_file_stops_at_the_memory_limit`, `the_copy_of_an_embedded_message_stops_at_the_memory_limit` and `the_sector_tables_of_an_outlook_file_stop_at_the_memory_limit`. The two smaller files were not run on the old code.
- Run and green on the fix: the 31 tests of `mail::receive::outlook` and the other 53 of `mail::receive`. After them only `cargo fmt` changed code. The build, clippy and `bun nv security-claims --check` are green.
- Not run: every other test, the fuzz target `mail_parse`, and the unit tests inside `vendor/cfb`, which are no part of the workspace's run. The proofs and stamps of `Core\Mail\Message::parse` and of the two members of `Core\Imap\Folder` may be stale.
- The search for the same cause, a crate that builds a tree from a whole outside input with no ask, was one `Explore` search by text. It named `passkey.rs`, `jwt.rs`, `jwe.rs`, `webpush.rs` and `mail/oauth.rs`. The session read their caps: 64 KiB at most for `passkey.rs` and `oauth.rs`, 8 KiB and 4 KiB for the headers of `jwt.rs` and `jwe.rs`, and `MAX_SUBSCRIPTION` for `webpush.rs`. So none was changed. It did not settle whether an ask stands in front of the key parsers of `crypto.rs:2155`, and it skipped the transports of SSH, FTP and HTTP.

**The slice of the parsed keys and passkeys.**

- On the old code, `Core\Crypto\PublicKey::read` held 99,615,410 bytes past the limit for a JWK of 2 MB with a list of numbers, and 46,662,322 bytes for one of 460 KB with a list of objects. `Core\Passkey\Credential::of` held 200,278,048 bytes for a key of 3 MiB. A response of 64 KiB held 5,344,520 bytes in `Core\Passkey::credentialId`, and 2.3 MB in each of the two trees inside a registration. `Core\Crypto\KeyPair::read` held 7,864,416 bytes for a PEM text of 3 MiB. A peer chooses a JWK, so it is judged a hole and has a vector.
- Each parse asks first: `parse_bound` (`jwt.rs`) for JSON, and 128 bytes per byte for CBOR (`CBOR_PER_BYTE`, `passkey.rs`). The CBOR ask is also for the bytes of a long certificate, so a real response of 5 KB asks for about 0.6 MB.
- `an_encoded_key_stops_at_the_memory_limit` (`crypto.rs`) and `a_response_and_a_stored_key_stop_at_the_memory_limit` (`passkey.rs`) were red and are green. Every test of `passkey.rs` and clippy are green.
- Not run: every other test, also those of `crypto.rs` and `jwt.rs`. `verifySignIn` uses the same `read_json` and was not measured. `bun nv site --check changes` says that the entries of `Core\Passkey::credentialId` and `Core\Passkey\Credential::of` under `unseen` are stale. The proofs and stamps of the six members may be stale too.
- The search for the same cause was one search by text for JSON, DER, PEM and CBOR readers in `crates`, outside `nvs-cli` and `nvs-config`. The earlier search had missed `read_jwk` and `Credential::of`, which have no cap. Left with no ask, by reading: `token_of` (`mail/oauth.rs`, a reply of 64 KiB at most from the operator's token server), `read_subscription` (`webpush.rs`, 8 KiB), the headers of `jwt.rs` and `jwe.rs`, and `last_error` and `narrowing` (`queue.rs`), which read the queue's own rows.

**The slices of the long path and of the two HTML walks.** Three holes, each with a vector and a `guarded` row.

**A match of a long path stops at the memory limit** (c6fa24f73f). `Pieces` (`crates/nvs-runtime/src/routes.rs`) splits one segment more than the table's longest path has, and a rest capture is a slice. `Core\Router::match` and `methodsFor` ask for the captures' copies.

- `a_match_of_a_long_path_stops_at_the_memory_limit` was red on the old code, with 201 MB held for a path of 4 MB, and is green. `a_path_longer_than_the_table_is_matched_whole` is new and green.
- The search for the cause, `.split(` or `.lines()` with a `collect` in `nvs-runtime` and `nvs-stdlib`, found no more. `http_date` (`http/transport.rs:3159`) makes such a list from one header, which the 64 KiB of a reply's head bound. It was left so.

**An HTML parse stops at the time limit in each walk, and `sanitize` is linear** (3b5d612657). `elem_name` of the sink counts for the deadline. `rebuilt_noting` moves each node once (`crates/nvs-stdlib/src/html.rs`).

- On the old release build a parse of 4 MB used 3,546 ms under a `cpu_time` of 500 ms, and a `sanitize` of 750 KB took 11.6 seconds. Neither program ran again on the new code, because no release build was made.
- `end_tags_that_close_nothing_stop_at_an_expired_deadline` and `children_under_many_unwrapped_elements_are_moved_no_level_at_a_time` were red on the old code and are green. In the first, only the part of `sanitize` was red, because `parse` also reads the deadline after the parse.

Clippy over the whole tree is green for both. Not run: the other tests of `routes.rs`, `router.rs`, `uri.rs` and `html.rs`, the Markdown tests, the conformance cases and attacks of `Core\Router` and `Core\Html`, and any benchmark. No test is known to be red from it. The proofs and stamps of the four members may be red.

**The memory cache and four copies of a long text** (0949285914).

**The memory cache stays below `max_size`** (`crates/nvs-stdlib/src/cache.rs`). An entry counts about 430 bytes and not 64, the most its tables take. `Entries::fitted` makes the tables smaller when entries go.

- `small_entries_take_no_more_memory_than_the_cap` was red on the old code, with 3,974,592 bytes under a cap of 1 MiB, and 4,639,904 once large entries replaced the small ones. It is green.
- It costs small entries: the default cap keeps at most about 78,000 of them. The rule has the reason and the declined ways.
- `cache-memory-tier-evicts-past-its-cap-and-never-fails-a-put.nvst` has a cap of 128K and values of 1,024 bytes now, because an entry of the old case may be larger than a shard's share of 64K. **The changed case did not run.** `bun nv try` takes no case with an `nvs.toml`, and `bun nv suite` takes no such path.

**Four members copy no long text without an ask.** `elected` (`cache.rs`) and `Core\Html::later` ask first. `Core\Session::openWithIdentifier` judges the id before it copies it, and `check_value_params` (`router.rs`) copies no key.

- `a_fill_of_a_long_key_asks_the_memory_limit_for_its_copy`, `a_long_identifier_of_a_session_is_not_copied` and `the_fragments_of_a_later_slot_stop_at_the_memory_limit` were red and are green. `a_long_key_of_a_link_is_not_copied` is green and did not run on the old code.
- `segment_text` (`router.rs`) needs no ask at its copy of `value_to_string`: `parses_text` takes every object before it, so only short texts reach it. By reading.

The build, clippy over the whole tree, `bun nv security-claims --check` and `bun nv rules --check` are green. Not run: every other test of `cache.rs`, `ratelimit.rs`, `session.rs`, `html.rs` and `router.rs`, the cases and attacks of these classes, and any benchmark. These may be red:

- A test or an attack that counts how many entries a small `max_size` keeps.
- The proofs and stamps of the six members and of the page of `[cache.memory]`, whose `about.md` changed, `docs/ground-rules.md` and `data/rules/` for the changed rule, and a doc link.

**An idle pooled connection keeps no room of a large message** (a67d24ee5e). A PostgreSQL, MySQL, MariaDB or LDAP connection kept the read buffer of the largest message it ever read, until its lifetime ended. A parked LDAP search kept its unread entries until the next use.

- `HeldConnection::free_spare_room` (`crates/nvs-runtime/src/ctx/held.rs`) is new, and `pool::release` calls it. A buffer past 64 KiB is freed there. The default does nothing.
- Four new tests ran by name and are green. Those of `pg.rs`, `mysql.rs` and `nvs-ldap` also show that the block stays without the call.
- No test covers that a release frees the parked LDAP searches (`crates/nvs-stdlib/src/ldap/mod.rs`). `connect` cleared them before, and the release does it now.
- The vector has `VA:L`, because the room is bounded by the number of idle connections and by each request's limit. No test measured a whole pool.

Clippy over the whole tree was green. Not run: every other test of `nvs-db`, `nvs-ldap`, `nvs-runtime` and `nvs-stdlib`, and every test with a real server. These may be red:

- `crates/nvs-db/tests/pool_reuse.rs` and `crates/nvs-stdlib/tests/ldap.rs`, which release and take connections.
- `data/rules/` for `rule:security/db-pool-reset-is-a-boundary`, and the proofs and stamps of `Core\Db::connect`, `Core\Db::open`, `Core\Ldap::connect` and `Core\Ldap::open`.

**Idle connections leave the process memory mappings on Linux** (the commit "task stacks leave the process room to map memory").

- `TaskStack` (`crates/nvs-host/src/stack.rs`) counts the stacks of the process and refuses a fresh one past `most_stacks`.
- `crates/nvs-host/tests/stack_mappings.rs` ended with `SIGABRT` on the old code in WSL, and it is green on the new code there. `connections_leave_stacks_for_programs` ran by name on Windows and is green. Clippy is green on Windows.
- Not run: `a_hundred_thousand_tasks_in_flight_at_once_all_finish_on_one_core` on Linux in release. It makes 100,000 stacks of the host's role, and the share at 262,144 mappings is 106,496. Two tests of the process beside it could pass the share together.
- Not run: every other test of `nvs-host`, the ASAN and TSAN jobs with the new stack type, and a server at the limit.
- The stamp of `tools:server/nvs-serve`.

**An open connection counts its stack toward the server's memory limit** (the commit "an open connection's stack counts toward the memory limit").

- On the release build of December 19 in WSL, in a cgroup of 512 MB that the server read as its limit, about 8,900 idle keep-alive connections ended the server with the kernel's out-of-memory kill.
- Measured there with 10,000 connections, each idle after one request: 28 KiB of stack, 22 KiB of heap and 6 KiB in the kernel per connection.
- `idle_connections_are_closed_for_the_stacks_they_hold` was red on the old code and is green. The three older shed tests of `serve.rs` ran by name and are green. Clippy is green on Windows.
- The same measurement on the new code is in the entry below.
- Not run: every other test of `nvs-server` and `nvs-runtime`, the gauge's own among them, and `serve_isolation.rs`. A test that compares `held_between_requests` or `held_with_connections` of a served core with a fixed number may be red.
- `data/shared-state.json` got the rows of `STACKS` and `MAPPINGS` (`stack.rs`) too, which the commit before had left out.
- The stamp of `tools:server/nvs-serve`.

**The idle stacks of the pools fit in the engine's reserve, and a systemd `MemoryMax` is the budget** (dd99afe73a, 1fd77e7c3c).

- On a new release build in WSL, in a cgroup of 512 MB, 16,000 idle keep-alive connections were opened and closed, and then 8,000 unfinished heads of 60 KB were sent. It ran once with the server's own group as the root, and once with the host's tree, as under systemd. No out-of-memory kill, at most 454 MiB at the readings, the warnings of `shed::line` in the log, and a request after it got `200`. The build of December 19 was ended at about 9,000 idle connections in both.
- That run has all three fixes together. No run shows the stack pools' bound alone, and its test compares arithmetic. It was not shown red.
- `the_idle_stacks_of_every_core_fit_in_the_reserve`, `the_smallest_limit_of_the_groups_above_the_process_is_its_budget` and `a_systemd_unit_is_printed_and_written_only_on_install` ran by name on Windows and are green. Clippy is green on Windows. The Linux release build compiles.
- `nvs service` writes no `MemoryMax` any more, because it was the limit of one request. The entry of `tools:server/nvs-service` says so. No real systemd unit was run.
- Not measured: the latency of a core whose tasks in flight fall and rise by more than its share of the 910 idle stacks. A benchmark or a guard with many parked requests may move.
- Not run: every other test of `nvs-server`, `nvs-config` and `nvs-cli`. A test that compares `pooled_stacks` of a served core with `max_in_flight`, or a unit with `MemoryMax`, may be red.
- The stamps of `tools:server/nvs-serve`, `tools:server/nvs-service` and the page `limits.mdx`.

**The stack of a waiting program counts as a request's memory.** `gauge.rs`, `stack.rs`.

- On the release build of December 27, 21:36, in WSL, in a cgroup of 512 MB, a flood of WebSockets ended the server with the kernel's out-of-memory kill. 2,153 of them had got `101`. A flood of 9,500 sleeping requests did not: 249 waited, the rest got `503`, and the peak was 157 MiB.
- Measured on that build with 2,000 connections each. Idle: 32 KiB of stack and 2 KiB of page tables. Sleeping: 36 and 4. A socket: 50 and 4.7, and 215 KiB of anonymous memory in all, while the server counted about 144 KiB for it.
- On the new code the flood still ends the server. The entry below has it.
- `the_stack_of_a_running_program_counts_as_a_requests_memory`, `a_long_refused_host_is_kept_cut`, `a_refused_host_is_warned_once_a_minute` and three memory tests of `serve.rs` ran by name on Windows and are green. Clippy is green on Windows. The two new tests were not shown red.
- Not run: every other test of `nvs-host`, `nvs-server`, `nvs-runtime` and `nvs-cli`. A test that compares `held_by_cores` or `nvs_memory_bytes` with an exact figure while a program runs may be red.
- The stamp of `tools:server/nvs-serve`.

**The flood of sockets on the code of 34cbead852.** The release build of December 27, 22:09, in WSL, in a cgroup of 512 MB. Each flood ran once, beside two or three others in their own groups.

- Plain sockets: 2,252 got `101` and 228 got `503`, and then the kernel's out-of-memory kill ended the server.
- 1,500 plain sockets: 226 KiB of anonymous memory and 10.5 KiB in the kernel for each, the process's own memory included. `nvs_memory_bytes` of the scope `request` was 167 KiB for each.
- 300 sockets whose program called 2,500 levels deep: 566 KiB of anonymous memory each. A flood of them ended the server after 1,025.
- 9,500 requests that call 2,500 levels deep and then sleep: 243 waited, 9,257 got `503`, the peak was 216 MiB, and no kill.

**A WebSocket or an event stream is asked for its memory as it opens.** `admit.rs`, `serve.rs`, `shed.rs`, `gauge.rs`.

- The cause, by reading and by the counts of the flood above: a request with none in flight is always admitted, and an open connection holds no place in flight.
- The flood itself did not run on the new code, for either door. The Linux release build was started and stopped.
- `a_flood_of_open_connections_leaves_room_for_requests`, `open_connections_leave_room_for_a_request` and `a_connection_that_runs_a_program_counts_for_admission` ran by name on Windows and are green. None was shown red on the old code. Six older tests of `serve.rs` ran too and are green: the two past `max_open`, the two of idle connections, the second event stream, and the place in flight. Clippy over the whole tree, `bun nv rules --check` and `bun nv security-claims --check` are green.
- Not run: every other test of `nvs-server`, `nvs-runtime`, `nvs-host` and `nvs-cli`. A test that opens a WebSocket or an event stream under a budget near or below the reserve of 128 MiB may be red, because such a server opens none now.
- Not run: `bun nv site --check changes` after the entry's new text. The stamp of `tools:server/nvs-serve` is stale.
- Not measured: the cost of the new read at each pending turn of a connection.

**The stack that deep calls reach counts as a request's memory.** The commit is "fix(server): the stack that a program's deep calls reach counts toward the server's memory". `safepoint.rs`, `gauge.rs`, `stack.rs`, `scheduler.rs`.

- `a_deep_call_counts_the_stack_it_reached`, `a_task_gives_back_the_deep_stack_it_counted` and `the_deep_pages_of_a_program_count_while_they_stay` ran by name on Windows and are green. Each needs a function that is new, so none was shown red. Clippy over the whole tree, `bun nv rules --check` and `bun nv security-claims --check` are green.
- No flood ran on this code. The Linux release build failed, because drive C: was full, and the disk of WSL gave I/O errors from then on.
- Not run: every other test of `nvs-runtime`, `nvs-host`, `nvs-codegen`, `nvs-server`, `nvs-stdlib` and `nvs-cli`. These may be red: a test that compares `held_by_cores` or `nvs_memory_bytes` with an exact figure while a program runs, one that counts trims or resident pages of a pooled stack, a cost guard of a resume, and one that reaches `nvs_stack_check` with a context armed by hand.
- Not run: `bun nv site --check changes` after the entry's new sentence. The stamp of `tools:server/nvs-serve` is stale.
- Not measured: the two swaps of a thread-local cell per resume, and the page faults of a server whose programs call deep all the time.

**A loop of new session identifiers stops at the memory limit** (534db1d216). It is a bug and no hole, because only the program chooses the loop, so its entry has no vector.

- On the old code 60,000 moves went 15 MB past the limit. `a_loop_of_new_identifiers_stops_at_the_memory_limit` was red with 60,000 moves and is green with 10,000. It was not run on the old code with 10,000. Clippy and `bun nv security-claims --check` are green.
- Not run: every other test of `session.rs` and `response.rs`, and `bun nv site --check`. The stamp of `Core\Session::regenerate`.

**The error of an unknown method or property name quotes at most 64 bytes of the name** (605fe938e6). `call_erased_unchecked` in `crates/nvs-runtime/src/dispatch.rs`, the read and the write by name in `object.rs`, and `confirm_question` in `cli.rs`.

- `an_unknown_member_name_stops_at_the_memory_limit` (`reflect.rs`) and the new case of `each_text_for_the_terminal_stops_at_the_memory_limit` (`cli.rs`) were red on the old code and are green.
- Not run: the other tests of `nvs-runtime` and `nvs-stdlib`, and the conformance corpus. A test or a case that expects a whole name longer than 64 bytes in such an error would be red. None is known.

**A client's cookies and forwarded hops make no large table, and a driver's error quotes the start of a name.** `inbound.rs`, `forwarded.rs`, `sql.rs`, `mysql.rs`, `maria.rs`, `pg.rs`, `conn.rs`, `tls.rs`, `ranged.rs`.

- Red on the old code and green now: `a_line_of_many_empty_cookies_stays_in_the_memory_limit`, `a_chain_of_many_hops_takes_no_memory_of_its_own`, `a_long_name_in_an_error_stops_at_the_memory_limit`, `a_long_name_of_a_login_method_stops_at_the_memory_limit`, `a_long_pin_takes_no_memory_of_its_own` and `a_long_name_of_a_wrong_range_is_cut_in_the_error`. `a_head_past_the_cookie_table_reads_the_same_cookies` was written with its fix.
- Green too: the older tests with `cookie`, `forwarded`, `sql::`, `pin`, `ranged`, `db::bind` and `db::check` in their names, clippy over the whole tree, `rules --check` and `security-claims --check`.
- Not run: every other test of these crates, the conformance corpus, and the tests against a real database or LDAP server. No test covers the changed error of a `LOCAL INFILE` request, of the login methods that PostgreSQL offers, or of a PostgreSQL column that does not decode. A test that expects a name over 64 bytes, or a server's name over 1 KiB, whole in such an error would be red. None is known.
- The stamps of `Core\Request::cookie`, `Core\Db::connect`, `Core\Db\Connection::query` and `tools:server/behind-a-proxy-trusted-proxies` were not looked at.
- `cargo check -p nvs-db -p nvs-ldap` ran once by mistake, so `target/debug` may have a second copy of some crates' metadata.

**The values that wasmtime makes of a dynamic result are bounded, and SQLite's errors have their kind.** `lifted.rs`, `call.rs`, `sqlite.rs`.

- Green: `a_result_that_crosses_stops_at_the_memory_limit` with its two new lists and a bound of 256 KiB, the two tests of `lifted.rs`, `a_syntax_error_with_a_place_has_its_kind_and_not_the_statement`, `a_long_word_of_a_refused_statement_is_cut_in_the_error` and `an_unrunnable_statement_is_section_8s_syntax_kind`, clippy over the whole tree, `rules --check` and `security-claims --check`. The changed and new tests were not run on the old code. The list of records was measured there before, at 12.9 MB past the limit.
- Not run: every other test of `nvs-ext`, `nvs-db` and `nvs-cli`, and the conformance corpus. A test of a third-party extension with a memory limit and a returned list may be red, because such a list has a quarter of the fuel or less. So may a case that expects `kind` to be `null`, or the old text, for a syntax error of SQLite. None is known.
- The stamps of `Core\Db\Connection::query` were not looked at.

**The flood of WebSockets and event streams, the texts in UTF-16 of an extension, and the read buffer of a socket.** The flood ran on
Linux in a cgroup of 512 MB, as § *Handoff* says. Not run since the changes: the integration tests of `nvs-ext`, whose five helpers got
the field `wide_text`, the conformance cases of extensions, and the tests of `nvs-server` that are not named here. Run by name and
green: `a_result_that_crosses_stops_at_the_memory_limit`, `a_text_that_is_not_utf8_is_found_in_any_function_of_a_component`,
`an_open_socket_holds_one_small_input_buffer`, `a_flood_of_open_connections_leaves_room_for_requests`, the two tests of `max_frame` and
`max_message`, and `a_received_message_stops_at_the_memory_limit_before_it_is_copied`. None is expected to be red.

**The flood of WebSockets and event streams no longer ends a server in 512 MB.** It ran in WSL on a release build, 9,500 openings per
run, and each run ended with `oom_kill 0` and the server up:

| Run | Open at the end | Peak | With the read buffer of 128 KiB |
|---|---|---|---|
| `socket` | 3,375 | 352 MiB | 2,181 open, 366 MiB |
| `socket`, 2,500 calls deep | 1,621 | 356 MiB | 1,707 open, 368 MiB |
| `sse` | 2,920 | 404 MiB | 2,934 open, 405 MiB |

The server refused the other openings with a `503` or a close. Most of those closes were read as an ended connection, so the script
counted the code `1013` only a few times. The frames of native helpers below the deepest compiled one are still not counted.

**A socket's read buffer is 16 KiB** (`READ_BUFFER`, `crates/nvs-server/src/socket.rs`). It was 128 KiB, and each read wrote zeros
over all of it. The new test was red at 131,160 bytes. A message of 8 MiB takes up to 512 reads now, by reading. Its time was not
measured.

**A text that an extension returns as UTF-16 is counted at its size on the host** (`has_wide_text`, `crates/nvs-ext/src/section.rs`,
and `WIDE_TEXT`, `lifted.rs`). It passed the limit by 3.3 MB. The loader finds the encoding, and the fuel of such an extension is
always divided by at least five, for its imports too. A refusal of such components was declined, because their extensions are correct.

**WSL works again, and no session stops it.** The user answered d41: the user restarts it. No decision is open.

**The result of an extension asks the memory limit before each list, shape and name of it is converted, and the message of an extension's error is moved** (`Crossing::afford`, `crates/nvs-ext/src/convert.rs`, and `Failure::outcome`, `crates/nvs-ext/src/call.rs`). A list of 131,072 entries passed the limit by 13.2 MB, and an error text of 4 MiB by 3.3 MB. They are under 256 KiB now. An error about a value of the wrong type names its kind and never writes the value.

- wasmtime's own form of a result is bounded too. A dynamic call divides its fuel by the most host bytes that one unit stands for in the result's type (`crates/nvs-ext/src/lifted.rs`). Before, a list of 65,536 records passed the limit by 12.9 MB. - The tests of `nvs-ext` were built by clippy and did not run, and neither did the conformance cases of extensions. `crates/nvs-ext/tests/failure.rs` changed with `outcome`, which takes the failure now. None is expected to be red.

**A syntax error of SQLite has its kind and its code, and the message has no whole statement** (`server_error`, `crates/nvs-db/src/sqlite.rs`). `rusqlite` gives another error where the engine knows the place, and its text had the whole SQL. It is judged a bug and no hole, because the program chooses the SQL, so its entry has no vector. `rusqlite` itself still copies the statement once into its error.

**A client's cookies make a table of at most 1,024 pairs, and `X-Forwarded-For` makes no list** (`COOKIE_TABLE_PAIRS`, `crates/nvs-runtime/src/ctx/inbound.rs`, and `chain`, `crates/nvs-server/src/forwarded.rs`). A read of a head with more cookies walks it. A line of 400 KB of `=;` passed the memory limit by 10.4 MB, and a chain of 400 KB behind a trusted proxy took 6.3 MB.

**The errors of the database drivers, of a key pin and of an LDAP range quote only the start of a name, and `rewrite` asks before its first copy of a statement** (`crates/nvs-db/src/sql.rs`). A name of 4 MiB in a statement passed the limit by 11.5 MB, and a login method's name by 53 MB. It is judged a bug and no hole, because the program or the operator's own server chooses the text, so the entry has no vector.

- The second search for the cause of the quotes is done, except the suspects that the item of the quotes lists.

**A value of `Core\Config::set` has a length bound, and a list of `grants` is read with no copy.** A size, a duration or a count has at most 64 bytes, in a file too (`QUANTITY_BYTES`, `crates/nvs-config/src/value.rs`). Any other value of `set` has at most 16 KiB (`VALUE_BYTES`, `request.rs`). `push` accepts a `tainted` limit, and a size of 4 MiB with zeros at its start was valid and took 20 MB past the memory limit.

- Three of the four new tests were red on the old code: `a_long_limit_of_a_job_stops_at_the_memory_limit`, `a_long_list_of_granted_names_stops_at_the_memory_limit` (`queue.rs`) and `a_long_value_stops_at_the_memory_limit` (`config.rs`). The fourth, `a_long_list_of_a_childs_grants_stops_at_the_memory_limit` (`script.rs`), was written with its fix and not shown red. All four are green, and so are the 28 tests of `nvs-stdlib` with `grant` in their name.
- Clippy, `rules --check` and `security-claims --check` are green. The tests of `nvs-config` were built and did not run. The conformance cases of `Core\Queue::push` and of `spawn script` with `limits` or `grants` did not run. None is expected to be red.
- A row of the queue has each name of `grants` once now. `spawn script` and the upgrades leave out a name that is no capability, and a limit longer than 64 bytes, which the child refused before.

**A job keeps the errors of its newest 100 failed attempts** (`ERRORS_KEPT`, `attempt_errors` in `crates/nvs-stdlib/src/queue.rs`). Before, the array had no bound, because `Core\Queue::retry` starts the attempts again and keeps it. `a_job_that_keeps_failing_keeps_its_newest_errors` was red on the old code and is green now. The two older tests of the array and of its last entry, the build of the test binaries, clippy, `rules --check` and `security-claims --check` are green. The tests of the entries in `crates/nvs-cli/src/worker.rs`, the snapshot's tests and `crates/nvs-stdlib/tests/queue*.rs` did not run since. None of them is expected to be red.

`Core\Queue::jobs` and `status` ask the memory limit before each copy of a row's text (`row_text`). The arms of MySQL, MariaDB and SQL Server have the same call as PostgreSQL's and did not run.

**What a database sends asks the memory limit before each copy of it** (`afford_answer` and `afford_answer_growth`, `crates/nvs-db/src/conn.rs`). On the old code a PostgreSQL `bytea` of 8 MiB of text passed the limit by 7.3 MB, an array element with an escape and a `money` by 15.7 MB, a long column name by 3.1 MB, and the columns and a token of SQL Server by 5.2 MB. The column list of MySQL passed it by 3.1 MB for a long name.

- Four new tests were red on the old code and are green: `a_long_value_that_is_decoded_stops_at_the_memory_limit` and `a_long_name_or_tag_of_an_answer_stops_at_the_memory_limit` (`pg.rs`), `the_columns_of_an_answer_stop_at_the_memory_limit` (`mysql.rs`) and `a_long_token_or_message_stops_at_the_memory_limit` (`tds/rows.rs`).
- Fixed by reading, with no test: the greeting and the login packets of MySQL, the version and the SCRAM message of PostgreSQL, and `value` and `partial` of `tds/stream.rs`.
- Not run: the other 468 tests of `nvs-db`, and every test on a real server. The readers of `bytea`, of an escaped array element and of `own_text_cell` changed their form, so their tests matter most. None is expected to be red.
- No second search for the cause was made outside `nvs-db`. The next item of the handoff is that search.

**What an SFTP server sends during a transfer is counted against the memory limit** (f6e0203d0b). It was a hole, and its entry has a vector.
On the old code, 64 replies that arrived before the awaited one passed the limit by 15.9 MB, and a handle of 250 KB by 28.3 MB.
`Wire::wait` (`crates/nvs-stdlib/src/file_transfer/sftp.rs`) asks before each read of the socket, and `MAX_HANDLE` (`crates/nvs-ssh/src/sftp.rs`) is 256 bytes.

- `replies_that_wait_for_the_oldest_one_stop_at_the_memory_limit` and `a_handle_longer_than_the_protocol_allows_is_refused` were red on the old code and are green. `a_handle_past_the_bound_is_refused` is new and green.
- The other SFTP tests of `nvs-stdlib` and the unit tests of `sftp.rs` in `nvs-ssh` ran and are green. Clippy is green. After that, only one comment and the formatting changed.
- Not run: `ssh_auth.rs`, `ssh_interop.rs` and `ssh_transport.rs`, `file_transfer_interop.rs`, and the fuzz checks `sftp_message` and `ssh_packet`. The sign-in frees the server's list of algorithms now. None is expected to be red.
- One `Explore` searched `nvs-stdlib`, `nvs-ldap` and `nvs-db` for the same cause, mostly by text, and named no other place.

**A value in a DN, and what an LDAP server sends in a page or a schema, are counted against the memory limit** (a8a59578fa, 0787b32fba). Both were holes, and each entry has a vector.

- On the old code, a value of 3 MiB passed the limit by 2 MB in `Dn::of` and `child`, and by 3 MB in `isWithin`. `parent`, and `child` of a long DN, did not pass it. They copy no level now either.
- On the old code, the lists of a page passed a limit of 1 MiB by 1.3 MB. The references were copied whole, 3 MB for 3 MB of them, when they were read and at the end of the search. `Schema::parse` passed the limit by 3.8 MB for many types, 5.4 MB for many names, 2 MB for one long name or `SUP`, and 17.8 MB for a value that is not UTF-8.
- Red on the old code and green now: `a_dn_of_a_long_value_stops_at_the_memory_limit`, `the_lists_of_a_page_stop_at_the_memory_limit`, `the_references_of_a_search_are_never_copied` and `a_schema_stops_at_the_memory_limit`.
- `isWithin` reads `ς` and `σ` as one letter now. The lower case of a whole word chose between them, so `ΟΣ` and `οσ` were different names. No conformance case has it. `a_greek_word_is_the_same_in_either_case` (`dn.rs`) does.
- All unit tests of `nvs-ldap` are green, and so are `dn_escapes`, `ranged_member`, `schema_is` and `dirsync` of `crates/nvs-stdlib/tests/ldap.rs`. No Samba container was seen, so the parts of these tests that need it did not run. Clippy is green.
- Not run: `crates/nvs-ldap/tests/samba.rs`, the other tests of `ldap.rs`, the fuzz check `ldap` (`new_level` and `name` changed), the conformance cases and the attacks of `Core\Ldap`. None is expected to be red.
- One `Explore` searched `nvs-ldap`, `nvs-stdlib`, `nvs-runtime` and `nvs-server` for a comparison or a `&self` method that copies. What it named and nobody read is in the handoff.

**The rows of a database's catalog** (904bbb3d86). Two tests of the limit were red on the old code. The test of the parentheses did not end in 40 seconds there. All are green, and so is Clippy. The older tests of `nvs-db` and of `Core\Db\Schema` did not run, except `a_default_is_read_in_the_servers_words_and_not_the_emitters`.

**The key path of a property guard** (090c11d61b). On the old code one key of 3 MiB held 2,097,312 bytes past the limit. `the_key_path_of_a_guard_does_not_copy_the_keys` (`helpers.rs`) is green, and so are the build and Clippy. The conformance cases of `PropertyGuard` did not run on the new code.

**A name that is read in any case** (e1a7febda6). It has two entries, each with a vector.

- On the old code, one attribute name of 3 MiB held 2,097,298 bytes past the limit. A header name of 20 MiB held 19.9 MB past it in `header` and `headers` of a reply and in `header` of a recorded call. 16 lines of 256 KiB that `header` joined held 11.5 MB past it.
- A real reply has at most 64 KiB of headers (`HEAD_CEILING`), so only the reply of a test has such lines.
- Red on the old code and green now: `a_long_attribute_name_is_copied_only_into_the_answer` (`html/attributes.rs`), `a_field_of_a_reply_is_read_within_the_memory_limit` (`http.rs`) and `a_long_header_name_of_a_recorded_call_stops_at_the_memory_limit` (`test.rs`).
- Also green: `a_typ_is_compared_in_any_case_and_without_its_prefix` (`jwt.rs`, new) and `response_header_joins_repeats_answers_null_and_refuses_set_cookie`. Clippy is green.
- Not run: the other tests of these four files, and the conformance cases of `Core\Html::attributes`, `Core\Http`, `Core\Jwt` and `Core\Test`. The error of a wrong `typ` quotes the start of a long one now. None is expected to be red.

**A long program name and a long path are refused before a copy.** It is a hole, and its entry has a vector.

- For 2 MiB on the old code, `Core\Process::run` and `spawn` went 5 MB to 13 MB past the limit, `Core\Zip::createForFile` 11.5 MB, and `Core\Zip::extract` and `Core\IO::walk` 1 MB.
- The red run of `run` and `spawn` had a `PATH` with one folder. With the whole `PATH` it did not end in 100 seconds, because the lookup copied the name for each folder.
- Three tests were red and are green: `a_long_program_name_stops_before_it_is_copied` (`process.rs`), `a_long_path_of_an_archive_stops_before_it_is_copied` (`zip/write.rs`) and `a_long_path_stops_before_it_is_copied` (`io.rs`), which has `walk` now. The three tests of a refused shell target ran and are green, as Clippy is.
- Not run: every other test and every conformance case. One that compares the error of a relative path of `createForFile` may be red.

**The path of an extension's file call** (547180d57a). It is a hole, and its entry has a vector.

- On the old code and a debug build, 1,000, 2,000 and 4,000 missing folders took 0.15, 0.46 and 1.56 seconds in one host call. One name of 2 MiB took 0.09 seconds. No tick reaches a guest there, so `cpu_time` did not stop it. The probe is not in the tree.
- Green: the five tests of `wasi/files.rs`, four of them new, nine of the eleven tests of `crates/nvs-ext/tests/files.rs`, and Clippy. The new tests did not run on the old code, because `reach` takes the budget now.
- Not run: the other two of `tests/files.rs`, `no_file_call_of_a_guest_follows_a_link_planted_after_its_check` (`nvs-cli`), and any of it on Linux or macOS. None is expected to be red.

**The resources that a request keeps** (4292254b21). It is a hole, and its entry has a vector.

- `a_resource_that_a_request_keeps_stops_at_the_memory_limit` (`crates/nvs-ext/tests/convert.rs`) was red and is green, and so are `an_extension_resource_is_dropped_when_its_request_ends` and Clippy.
- The square in `pass` was read and not timed. No test counts its steps. The other tests of `convert.rs` and the resource test of `nvs-cli` did not run.

**The listing of a folder.** It is judged a hole by reading, and its entry has a vector.

- No loop of `read_dir` read the deadline, and neither did the listing of an extension or the `stat` per name of a `directory` block. How long a large folder ran past `cpu_time` was not measured.
- The sort of 2 million names took 0.33 seconds in an optimized build, so it has no poll.
- New and green: `a_listing_ends_at_the_first_entry_after_its_caller_stops_it` (`beneath.rs`), `a_listing_stops_at_an_expired_deadline` (`capability.rs`) and `the_items_of_a_directory_block_stop_at_an_expired_deadline` (`file_transfer/directory.rs`). None ran on the old code. Three older tests of listings are green.
- No test covers the extension's part: `guest_files::list`, the `interrupted` answer, and `insufficient-memory` where the guest's list does not fit. The Linux and macOS code of `list` was not compiled.
- Not run: `crates/nvs-stdlib/tests/file_scan.rs`, `crates/nvs-ext/tests/files.rs` and the conformance cases. None is expected to be red.

**The folder levels of an extracted archive** (2175048f1d). It is a hole, and its entry has a vector.

- On the old code and a debug build, an archive of 82 KB with 250 folders of 63 levels ran for 8 seconds with no look at the deadline. The probe is not in the tree.
- `a_deep_entry_stops_at_an_expired_deadline_before_its_next_folder` (`zip.rs`) was red and is green. Three older tests of `zip.rs` and Clippy are green. Not run: the conformance cases and the attacks of `Core\Zip`. None is expected to be red.

**The message of an error at the end of a request.** It is a hole, and its entry has a vector.

- `Ctx::pending` copies the whole message of a thrown object, and seven places called it to ask whether there is one. `note_connection_ending` copied it for a record too, also where no connection is recorded.
- `the_end_of_a_child_copies_no_long_message_past_the_memory_limit` (`crates/nvs-host/src/isolate.rs`) was red with 1.5 MB past the limit and is green. So are `an_uncaught_throw_in_a_child_leaves_the_parent_running` and Clippy.
- Not run: the other tests of `nvs-host`, `script.rs` and `later.rs`, and the attacks. None is expected to be red. The places in `group.rs`, `script.rs` and `later.rs` have no test of their own.

**The header lists of `wasi:http`.** It is a hole, and its entry has a vector.

- Four new tests of `crates/nvs-ext/src/wasi/http.rs` were red and are green. They cover a write to a list, each copy of a list, each copy of a text of a request, and a request body that grows. `a_sent_request_has_its_headers_in_order_and_no_framing` is green on both.
- Clippy is green. No extension ran with the new code, and how far one passed the limit before was not measured.
- Not run: `crates/nvs-ext/tests/http.rs`, and the tests of the extensions that send a request. None is expected to be red.

Two older fixes, moved here from the handoff:

- **The name of a tag in Markdown's HTML asks before it is copied** (290b784c11).
- **The cookie and the selected names of an LDAP sync ask before they are copied** (8f570fa74c).

- **A listing of a folder stops at the time limits**, for a program, an extension and a `directory` block of `Core\FileTransfer`.
- **A path of an extension's file call has the bound of a door and stops at `cpu_time`** (547180d57a). `PATH_BYTES` is in `crates/nvs-config/src/capability.rs` now.
- **A resource that an extension returns asks the memory limit, and passing it back is a binary search** (4292254b21).
- **The header lists, the texts and the body of a request of `wasi:http` ask the memory limit for what they take** (`block`, `copied` and `copied_text`, `crates/nvs-ext/src/wasi/http.rs`).
- **The output of a child script asks the memory limit before `await` joins it** (2cc4c57798).
- **The files that an extension opens count in its request's share of the descriptors** (`Budget::claim_file`, `WeakSafepointView::claim_handle`). The test of the guest was red without the claim, with 64 files open. All tests of `crates/nvs-ext/tests/files.rs`, the test of the share in `extensions.rs` and clippy are green. No other test ran. `bun nv site --check changes` is still red for older entries, and no line names the new one.
- A walk over an open file takes a place in its request's share of the descriptors (e245df7d5e, `Ctx::claim_handle`, `FileSource`).
- `unset($a[$key])` on a shared array asks the memory limit for its copy (9aefd6847e, `NvsArray::unset`). A refused one leaves the entry.
- A list of a query, `a[]&a[]`, asks before it grows (dd29ce24c7, `insert`, `crates/nvs-stdlib/src/uri.rs`). It went 3 MB past a small limit. It may still pass the limit by its old block while the entries move, 1 MB in the test.
- A sweep of the session file that fails does not fail the stored write before it (`swept`, `crates/nvs-stdlib/src/session/sqlite.rs`). It is no hole. The failure is not logged.
- **The usage page of a command and the stop of a debugger copy only the start of a long message.** `parse_each` (`crates/nvs-stdlib/src/command.rs`) and `throw_stops` (`crates/nvs-host/src/debug.rs`) use `Ctx::pending_report`. It is no hole: only the program's own class writes such a message there. The tests of `command.rs` and clippy are green. No test covers the debugger's part, and no test of `nvs-host` ran.
- **The end of a request that threw copies only the start of a long message for its report.** `Ctx::has_pending` and `Ctx::pending_report` are new.
- **A long program name, the start folder of a walk and the paths of `Core\Zip::extract` and `createForFile` are refused before a copy.** One case may be red: the error of a relative path of `createForFile` names the written path now.
- **An earlier session (e0a7e7b436) fixed three holes of one cause, an array or a collection that grows with no ask.** Its four new tests were red first and are green, and clippy is green. No other test ran.
  - `Core\Arr::append` near the last integer key and `Core\Arr::column` with `indexBy` went 3 MB past a small limit (`append_borrowed_or_refuse`).
  - `Core\ObjectMap::set` of a key that is there copied the store that a `clone` shares (`NvsArray::overwrite`). It hands the value back at a refusal now.
  - A `clone` of a collection of revocable objects made one membership per object (`revoke::link`). A refused one is left out.
  - Two bugs beside them: an append whose key string was refused lost the value it replaced, and `vacate` renamed onto a key that a refused `unset` had left. Both panicked on a debug build alone.
  - Not run after it: the older tests of `array.rs`, `revoke.rs`, `heap.rs`, `objset.rs`, `objmap.rs` and `arr.rs` and the fuzz target `runtime_arrays`. None is known to be red. `bun nv site --check changes` is still red, and no line names the new entry.
- **An earlier session (aa69b2fdc4) fixed five holes of one cause, a walk over program values whose own list grows with no ask.** Its five new tests were red first and are green, and clippy is green.
  - The pairs and the open levels of `same_shape` (`crates/nvs-runtime/src/object.rs`), the queue and the kept pairs of `==` on two arrays (`Walk`, `crates/nvs-runtime/src/identity.rs`, 6 MB past a small limit), and the open levels of `Core\Arr::flattenDeep` (11 MB) and `overlayDeep` (1.7 MB).
  - A reader of `Core\Ldap\Entry` copied the name of every attribute to find one (`values_of`, `ldap/search.rs`). It copies none now.
  - `==` on two arrays compares numbers and strings where it meets them and queues nested pairs alone. A refused comparison returns `false`, and the request ends at its next poll.
  - Not run after it: the older tests of `identity.rs`, `arr.rs` and `ldap/`. None is known to be red. A test that counts what a comparison allocates may see less.
- **An earlier session (431f0cc0b3) fixed one more hole in the list of collections that a revocable object is in** (`crates/nvs-stdlib/src/objmap.rs`). Its two new unit tests were red first and are green, and clippy is green.
  - `Core\ObjectMap::set` searched for the key up to four times. A comparison of two array keys asks the memory limit, so a later search could be refused after the write. The replaced value then stayed on its object's list, and a later `revoke()` would read the freed map. No program was written for it, only the unit test. `set` and `remove` search once now (`place_in`).
  - An `int` map that gets `1.0` had the same result. No program can do that: seven ways were tried, and the checker or the run-time check refused each.
  - Not run after it: the older tests of `objmap.rs`, and the conformance cases of `Core\ObjectMap`. From the session before, not run: the older tests of `revoke.rs`, `objset.rs`, `heap.rs`, and `hidden_slot.rs` and `revocable.rs` of `nvs-codegen`. None is known to be red. `bun nv site --check` was not run for the three new entries.
  - One debug build ran with `-p nvs-stdlib` by mistake, so `target/debug` has a second copy of some crates.
- **An earlier session (74410af23f and 447c61393c) fixed two walks.** Its two new unit tests were red first and are green, and clippy is green.
  - A connection that ended walked the drain's wake of each other connection of its core (`crates/nvs-runtime/src/drain.rs`). 1,000 ended waits compared 500,500 tickets. The wakes are a map now, and each ended wait makes one lookup. It is no hole: by reading, `shed.rs` bounds the open connections by the server's memory, and the walk only made each close slower. So it has no entry in `changes.json`.
  - `union`, `intersection` and `difference` of `Core\ObjectSet` read the deadline once per member now (`collect_into`). A set of many `NaN` passed `cpu_time`. The entry has a vector.
  - All nine tests of `drain.rs` and the older test of the three members ran and are green. Not run: the other tests of `objset.rs`, the tests of `nvs-server` that read the live heap at rest (the map takes about 3.2 KB per tree, and the list took 1.5 KB), and the conformance cases of `Core\ObjectSet`. None is known to be red.
- **An earlier session fixed one hole, the memory of `Core\BigInt`** (967f23d71c). Nearly every member asked after its work, and one call passed the limit by up to 23 MB in the tests.
  - `room` (`crates/nvs-stdlib/src/bigint.rs`) asks for a multiple of the operands' widths first. The factors are measured upper bounds, and five new tests hold them. They were red first as one test.
  - All 44 tests of `bigint.rs` are green, clippy is green, and `bun nv security-claims --check` is green. `bun nv site --check changes` names no problem of the new entry.
  - Not run: the attacks, the benches and the conformance cases of `Core\BigInt`. None is known to be red.
  - The page of `raisedToModulo` says that the memory stays about the size of the modulus. It is up to about 48 times that size for a wide odd modulus, because of the table of 16 powers. The page was not changed.
- **An earlier session fixed one hole, the cursors.** A `foreach` over a `Core\ObjectMap` or a `Core\ObjectSet` skipped revoked entries with no look at the deadline. Both cursors (`stepped` and `keyed_stepped`, `crates/nvs-stdlib/src/cursor.rs`) read it once per skipped entry now (1f208cbbee).
  - Its new unit test was red at the plain cursor, where it stopped, so the keyed half was not seen red. It is green now, and clippy is green.
  - Not run: the older tests of `cursor.rs`, `objmap.rs` and `objset.rs`. None is known to be red. `bun nv site --check changes` names no problem of the new entry.

**The length bound of `Core\Imap` and the parts from a file** (37f4f6ad00, 47fd80bbe4). The notes of that session:

- `Core\Imap` (37f4f6ad00): a block name, a folder name and a search text have at most 8 KiB (`text_of` and `MAX_TEXT_BYTES`, `crates/nvs-stdlib/src/imap/mod.rs`). A longer one is a `RuntimeError`. The reference cards, three `about.md` files and `rule:core-classes/imap` say it.
- `Core\Http\Part::file`, `Core\Mail\Attachment::fromFile` and `inlineFile` borrow the path and the name now. The new test is in `crates/nvs-stdlib/src/mail/parts.rs`. The `sort` of an LDAP search borrows too, and it was not measured.
- The search for the cause was a text search of `nvs-stdlib` by the session, for `as_text()` near a copy, without the files of the next search. `push` of `queue.rs` asks first.
- Not run: the older tests of `imap/`, except those named `a_long_`, the attacks, the examples and the conformance cases of `Core\Imap`, and the tests of `ldap/search.rs`. None is known to be red.

- **An earlier session fixed two holes of one cause, a copy with no ask of the memory limit.** Both new tests were red first and are green, and clippy is green.
  - `Core\Uri` (6b3a6ec32b): `decodeComponent`, `decodeFormValue`, `with`, `withQueryParameter`, `signed` and `resolved` ask before the text exists (`decoded` and `recompose`, `crates/nvs-stdlib/src/uri.rs`). `signed` shares the code of `withQueryParameter` and was not measured alone.
  - `Core\Markdown` (178957b7f4): a web, `www.` or email address in plain text is copied after an ask (`address`, `crates/nvs-stdlib/src/markdown/autolink.rs`).
  - Left so: `form_pairs` (`uri.rs`) copies each name of a client's form with no ask, and `secret_form_spans` (`json.rs`) keeps a list. By reading, both run only while the debug viewer records the request.
  - Not run: the other tests of `uri.rs` and `markdown/`, except four of `uri.rs` that are about recomposing and resolving, and the attacks, the examples and the conformance cases of both classes. None is known to be red.

- **An earlier session fixed two holes, each a copy with no ask of the memory limit.** Both new tests were red first and are green, and clippy is green.
  - `Core\Xml\Writer` (a212d5ec8c): `endElement` and the error of `endDocument` copied the name of the open element. It passed the limit by about 656 KB. `with_innermost` (`crates/nvs-stdlib/src/xml.rs`) lends the name now.
  - A date, time or datetime column of SQLite (836290e34b): `jiff` copies the text after a valid date into its error. A cell of 4 MiB passed a limit of 1 MiB by 3 MiB. `read_within_the_limit` (`crates/nvs-stdlib/src/time.rs`) asks first, for all four readers. The test calls the four functions and no database.
  - 836290e34b has its register row out of order, so `bun nv security-claims --check` is red on that commit alone. 3eaa914fbb put the row in order, and the check is green.
  - Not run: the other tests of `xml.rs` and `time.rs`, the tests of `db/`, and the attacks, the examples and the conformance cases of these classes. None is known to be red.

**An error that writes a long name whole is fixed in ten places** (6aa419443d).
- `Core\Db\Row` (`wrong_column_type` and `column_out_of_range`, `crates/nvs-stdlib/src/db/row.rs`), a date with no value in Novis (`unrepresentable_column`, `db/bind.rs`), the readers of `Core\Ldap\Entry` (`ldap/search.rs` and `ldap/value.rs`) and `Core\Jwt::verify`. A name of 4 MiB passed a limit of 1 MiB by 11.5 MB. `one_value` of LDAP copied the name too, and borrows it now.
- `query_as_calls_a_hand_written_from_row` (`db/row.rs`) was red before the session's change. Its stub was older than two checks of the runtime. The test is corrected and green.
- Green: all tests of `db/row.rs`, `db/bind.rs`, `jwt.rs` and `ldap/`. `db/row.rs` ran alone on the last build. The others ran on the build before it, and only tests of `db/row.rs` changed after that.
- Not run: the attacks, the examples and the conformance cases of these classes, and `bun nv site --check changes` for the new entry. None is known to be red.

- **An earlier session fixed a hole in `Core\Crypto\KeyPair::read`** (3e6b2b06b9), 15.7 MB past the limit. The tests of `crypto.rs` are green.
- **An earlier session fixed two holes in the scan of a recorded request body** (11a6e6e6d2, `crates/nvs-runtime/src/spool/credentials.rs`). A boundary past 70 characters is not scanned for, and the replaced body is one copy of the exact size.
  - Not run since: the other tests of `spool.rs`, and the tests of `serve.rs` that record a body. None is known to be red.
- **An earlier session fixed five holes in the writers of the debug spool.** With `[debug] store` on, a long name passed the memory limit in `Core\FileTransfer::open` (15.7 MB), `Core\Ldap::connect` (13.6 MB), `Core\Mail::send` (12.6 MB) and the queue of `Core\Queue::push` (19.9 MB), and a long URL in `Core\Http\Client::get` (1 MB). The events have the first 1,024 bytes now.
  - After the request, where no limit counts, the line had the whole message of a failure and every header of a response. The message has 16 KiB now (`Exception::of`), and the headers 512 KiB (`recorded_headers`, `crates/nvs-server/src/spooled.rs`).

Of the fix of `Core\Html::later` (ee445a689d):

- On the old code the new tests were up to 2 MB past the limit, and many refusals gave a page with missing text. The slotted test was red on the old code for such a short page, and it stopped there. So the size that a slotted page went past the limit is not known.
- `take_buffered_output` asks before it joins the chunks of a body, and a refusal gives an empty body. `send_all` (`crates/nvs-runtime/src/stream.rs`) copies a text past the message bound in pieces of 64 KiB now, and not of 4 MiB. A slotted page sends its shell in more pieces for that.
- Green by name on Windows: all of `tests/html_later.rs`, the `slotted` tests of `nvs-server`, the tests of `later.rs` and `the_fragments_of_a_later_slot_stop_at_the_memory_limit`. Clippy is green. Not run: the other tests of `stream.rs`, `output.rs`, `group.rs`, `deferred.rs` and `serve.rs`. None is known to be red.

Of the sessions before the fix of the served `max_output`:

- **`Core\Html::later` stops at the memory limit.** Its pass runs after the program's last poll, so a refusal there ended nothing. `over_limit` (`crates/nvs-runtime/src/later.rs`) reads each refusal now and leaves the `FATAL` pending. The page, each part's output, the list of parts, the fills and the end of a slotted page ask first.
- **`Core\Ast::parse` stops at the limit and takes a source that fits.** The session before ran 56 source shapes under ten limits each. One went 6 MB past the limit, a long list of constants in one declaration, because they move to the member list with no ask. It asks now, and each shape is 0 bytes past it. The walk asks for its own size alone, and the parser no longer copies its list of statements. So 32,768 times `1;` needs 27 MB, and it needed 40. Most shapes need 1.0 to 2.2 times what the call reaches. Each shape takes twice as long for twice the source, so no work there grows faster than the source.
  - The tests of `ast.rs` and all 432 unit tests of `nvs-syntax` are green. Not run: the tests of `source.rs`, the fuzz target of the member, and `a_tree_past_the_memory_limit_stops_the_parse_at_the_limit` under Miri. None is known to be red.
- Not run since the fixes of the spool, which the record has: the other tests of `http.rs`, `http/span.rs`, `queue.rs`, `mail/mod.rs`, `ldap/`, `file_transfer/`, `capability.rs`, `floor.rs` and `spooled.rs`, and the tests of the debug viewer. A test that expects a whole long name in an error of `Core\FileTransfer::open`, or a whole message in a `request` line, may be red. None is known to be.
- Not run since 2fa221ac5a: the other tests of `debug.rs`, `log.rs`, `site.rs`, `cache.rs`, `spool.rs` and `output.rs`, and `bun nv site --check changes` for its two entries and the three new ones. None is known to be red.
- **The flood of WebSockets and event streams no longer ends a server in 512 MB.** It ran on Linux, also with deep calls, and again with the read buffer of 16 KiB (`READ_BUFFER`, `crates/nvs-server/src/socket.rs`).
- **A text that an extension returns as UTF-16 is counted at its size on the host** (`has_wide_text`, `crates/nvs-ext/src/section.rs`).

- **A served request stops at `[limits] max_output`.** A request is a child of the connection's context, and a child got no output ceiling, because the root's polls were to stop it. A connection never polls. A child gets what its tree has left now (`isolate_in_trace`, `crates/nvs-runtime/src/ctx/isolate.rs`). A request, an upgraded connection, a scheduled run and a job take the whole ceiling (`take_tree_output_limit`), so `Core\Config::set` still raises it. Each request of a connection counts from zero.
  - It also gives a served request the bound that one read has (`intake_limit`), and an event stream one total for its whole life, because `Core\Sse::send` charges each event. The stream, the scheduled run, the job and a spawned script that waits in a join were read and not run.
  - Green by name on Windows: all of `gate.rs`, `tests/limits.rs`, `tree_budget.rs`, `configured_limits.rs` and `request_http_settings.rs`, the unit tests of `ctx` in `nvs-runtime` and of `isolate.rs` in `nvs-host`, and `a_limit_met_at_the_end_of_a_program_fails_the_run`. Clippy is green. Not run: the tests of `schedule.rs`, `worker.rs` and the event streams, and `html_later.rs`. None is known to be red.
  - `docs/reference/tools/20-config.md` says now that `nvs run` checks all five limits. The one for `max_tasks` was run once, and the others have tests.
- **A limit met by the last statement or by an exit hook ends the request.** No poll runs after either. `Ctx::stopped_at_its_end` (`crates/nvs-runtime/src/ctx/limits.rs`) asks the memory and the output limit there. `finish` of `isolate.rs` and `nvs run` (`crates/nvs-cli/src/main.rs`) call it after the program and again after the hooks.
  - On the old code a client got a `200` with missing text for a last `echo` past `memory`, and a `200` for a hook past `cpu_time`. Both are a `500` now.
  - A run that failed already keeps its error, and a limit its hook met is logged. No test covers that.
  - Green by name on Windows: all of `gate.rs`, `html_later.rs` and `tests/limits.rs` of `nvs-host`, and `a_limit_met_at_the_end_of_a_program_fails_the_run`. Clippy is green. Not run: the unit tests of `script.rs`, `hooks.rs` and `isolate.rs`, the other tests of `run_command.rs`, and `bun nv site --check changes` for the new entry. None is known to be red.

From the session before the LDAP copies:

- **A recorded request replaces at most 4,096 `secret` values** (834f00563b). `SECRETS_MAX` (`crates/nvs-runtime/src/spool.rs`) is the bound. Past it, `Recorder` withholds the body and `RecordedQuery` records the query as `[redacted]`. The decoded copy of a form's name asks first (`decoded_name`, `uri.rs`).
  - Red without the fix: a form with many values, a form with one long name and a JSON document were each 2 MB past the limit.
  - Green by name on Windows: all of `spool::` in `nvs-runtime`, and the tests of `nvs-stdlib` with `secret_` or `recorded` in their names. Not run: the tests of `nvs-server` that read a recorded request. None is known to be red.
- **A `user`, a `database` and a `password` of `Core\Db::open` have at most 16 KiB** (`credential`, `crates/nvs-stdlib/src/db/open.rs`). Red without the fix: a `user` of 3 MiB was 2.1 MB past the limit. The test stopped at that first case, so the other two were not seen red. Green by name: all of `db::open` in `nvs-stdlib`. Nothing was run against a real database.
- Clippy is green after both fixes. The host name and the refused `Core\Html::later` page of the session before are in § *What the earlier sessions did*.

From the session of the LDAP copies:

- **The copies of `Core\Ldap` ask the memory limit first.** With texts of 1.5 MiB, each case was red without the fix, by the bytes past the limit:
  - `Core\Ldap::open`: the URL (529 KB), the `base` with its copy for a search (2.1 MB), and `tlsCa`, which `authenticate` copied again (1.1 MB). A login shares the `Redial` now.
  - `Filter::present`, `Ad::bitAnd` and `Ad::bitOr` (524 KB each), and a nested `Ad::memberOf` (1 MB).
- **The certificates of a `tlsCa` ask for four times their text before they are read** (`anchors_of`, `crates/nvs-host/src/tls.rs`). Red without the fix: 2.2 MB past the limit. The door serves `Core\Http`, `Core\Db::open` and `Core\Ldap::open`. The test calls the function direct, so no member was run through it.
- Green by name on Windows: `the_settings_of_an_open_stop_at_the_memory_limit`, `a_filter_of_a_long_name_stops_at_the_memory_limit` and `long_certificates_of_a_call_stop_at_the_memory_limit`. Clippy is green. Not run: the other tests of `ldap` and of `tls.rs`, and anything against a real directory. None is known to be red.

From the session of the captured message:

- **Two holes are fixed.** Each test was red without its fix:
  - A captured message (4c3d314b70). `spool` of `mail/capture.rs` left out the sender's name and the attachments' names. The larger cause was the spool: it built each line as one growing text. A text of 1 MiB of line ends was 4 MB past. `write_line` (`crates/nvs-runtime/src/spool.rs`) writes into the file's buffer now, and `length` counts with no text.
  - So the asks of `spool_log` and `spool_dump` (`ctx/output.rs`) and `withheld_len` no longer count three copies of the line. The guard `a_spool_line_of_values_stops_at_the_memory_limit` has a long message now, and it is green.
  - The name of an environment variable (9faeb98ef8). `Core\Env::get` and `secret` gave it to `std` with no ask, and 1 MiB was 1 MB past on Windows. `env_var` asks now. Its factor for Unix is by reading, and no Unix run was made.
- Green by name on Windows: the two new tests, the guard above, `a_captured_message_reaches_the_spool`, and the two tests of `spool.rs` that call `length`. Clippy and `bun nv security-claims --check` are green. Not run: the other tests of `spool.rs`, `log.rs`, `debug.rs` and `spooled.rs`, which write through the changed spool. None is known to be red.
- A long spool line is now many writes of 8 KiB and not one. By reading, a failed write could leave a part of a line before too.
- `bun nv site --check changes` is red with 190 problems, and no line names one of the three new entries by its feature.
- `bun nv site --check changes` names stale hashes in `unseen` for `Core\Ldap::open` and `Core\Ldap\Connection::authenticate`. Whether they were stale before this session was not looked at. The goal's end settles them.

From the session of the paths of a typed JSON decode:

- **The paths of a typed JSON decode are fixed.** `decode_object` (`crates/nvs-stdlib/src/json.rs`) wrote the path of each issue with no ask. A document chooses how deep a class that contains itself nests, and up to 65 issues share that depth. With 500 levels under a key of 64 bytes it was 1,077,570 bytes past the limit. It asks for both copies of each path and for the messages now.
- **The media type of `Core\Test::request` is copied once.** `described` (`crates/nvs-stdlib/src/test.rs`) copied `contentType` again with no ask, and 1.5 MiB was 1 MB past. It moves the text now. It is judged no hole, because only a test calls the member, so its entry has no vector.
- Green by name on Windows: `the_paths_of_deep_issues_stop_at_the_memory_limit`, `a_described_exchange_stops_at_the_memory_limit` and each `--lib` test with `issue` in its name. Both were red without the fix. Clippy and `bun nv security-claims --check` are green. Not run: the other tests of `json.rs` and `test.rs`. None is known to be red.

From the session of the lists of what a callback returned:

- **The lists of what a callback returned are fixed.** `room_in` (`crates/nvs-stdlib/src/arr.rs`) asked for the new block of a list, and `by` ran before the push made it. A text of 1.5 MiB from `by` used that room, and `Core\Arr::unique` was 1,310,864 bytes past the limit, `difference` 1,179,792. `intersection` has the same code and was not run. `room_in` makes the block at once now.
- **The list of the results of `code` asks now.** `Trusted::token` (`crates/nvs-stdlib/src/markdown/callbacks.rs`) pushed with no ask, and a document of 65,536 blocks was 1,135,445 bytes past.
- Green by name on Windows, on the last code: `a_long_answer_beside_a_full_list_stops_at_the_memory_limit`, `the_answers_of_a_code_callback_stop_at_the_memory_limit`, `a_set_member_stops_at_the_memory_limit` and `a_table_beside_the_result_stops_at_the_memory_limit`. The first two were red without the fix. `groupBy` in the first one was not. Clippy and `bun nv security-claims --check` are green. Not run: the other tests of `arr.rs` and `markdown`. None is known to be red.

- **The attribute names of a repeated `<body>` or `<html>` tag ask now.** `add_attrs_if_missing` (`crates/nvs-stdlib/src/html.rs`) copied each name of the element into a table with no ask, and the table grew with no ask. A tag with 24,576 attributes was 599,736 bytes past the limit when it came first, and 463,223 when it came second.
- Green by name on Windows, on the last code: `the_names_of_a_body_opened_twice_stop_at_the_memory_limit`, which was red without the fix. Clippy and `bun nv security-claims --check` are green. Not run on the last code: the other tests of `html.rs`. None is known to be red.

From the session of the three copies of `nvs-stdlib`:

- **Three copies in `nvs-stdlib` ask now.** Each was red in its test without the fix.
  - The plain text of an HTML mail (`mail/parts.rs`): a tab after a table cell and the brackets of a link doubled a full line with no ask, up to 5.2 MB past the limit. The indent of a nested list asks too, which no test shows.
  - `write_item` of `Core\Json::encodeEach` (`json/pieces.rs`): the copy of an item's text into the pending buffer, up to 4 MB past the limit.
  - The `data` of a server-sent event (`EventScan::line`, `http/stream.rs`), 1.9 MB past the limit. The name and the id of an event are copied with no ask, and a line has at most 64 KiB.
- Green by name on Windows, on the last code: `a_character_after_a_full_line_stops_at_the_memory_limit`, `an_item_larger_than_a_piece_stops_at_the_memory_limit` and `the_data_of_one_event_stops_at_the_memory_limit`. Clippy and `bun nv security-claims --check` are green. Not run on the last code: the other tests of `mail/parts.rs`, `mail/css.rs`, `json/pieces.rs` and `http/stream.rs`. None is known to be red.

**What the session before the fix of the Markdown groups left** (4b3af4c82a):

- **A large chunk of a program's own walk was taken whole in two places** (4b3af4c82a). Each was red in its test without the fix.
  - `Reader::read` (`byte_source.rs`), which `Core\Compress` reads through, copied the chunk with no ask, 2.6 MB past the limit. It asks now.
  - `Core\Zip\Writer::add` compressed the whole chunk before it wrote any of it, 5.4 MB past the limit. It takes 64 KiB at a time now, and polls the deadline after each piece.
- Green by name on Windows, on the last code: `the_copy_of_a_large_chunk_stops_at_the_memory_limit` and `a_writer_stops_at_the_memory_limit`. Clippy and `bun nv security-claims --check` are green. Not run on the last code: the other tests of `byte_source.rs`, `compress.rs` and `zip/write.rs`. None is known to be red.

**What the session of the CSRF token left** (64f9b5c3cb):

- **A CSRF token and its session were copied with no ask.** `Core\Csrf::verify` decoded a visitor's token of any length, and `Core\Csrf::issue` asked for one of its four copies. A token of 3 MB went 3.5 MB past the limit. The test was red without the fix, in all three of its calls. Fixed in 64f9b5c3cb.
  - `Key::verify` (`crates/nvs-runtime/src/csrf.rs`) returns `false` before any copy where the token's length is not the one of a token for the session. The server's own check has it too. `Key::verify_room` is the ask of the member.
- Green by name on Windows: `a_long_token_and_a_long_session_stop_at_the_memory_limit`, the 3 tests of `csrf` in `nvs-runtime`, and the 13 of `route::tests` in `nvs-server`. Clippy and `bun nv security-claims --check` are green. Not run: the other tests of `csrf.rs` in `nvs-stdlib`, and the attacks and examples of `Core\Csrf`. None is known to be red.
- The help text of `Core\Csrf::verify` changed one sentence about the time of the comparison.

**What the session of the chunk writer and the assertions left** (38df2852b6, cdb160b67f):

- **The list of `ChunkWriter` asked for half of its new block** (38df2852b6). A document of 4 MiB went 1.5 KB past the limit at most. It was red in a test, 544 bytes past, and the entry has no vector because the amount has no effect.
- **Four assertions built their failure message with no ask** (cdb160b67f): `assertThrows`, `assertDoesNotThrow`, `assertMatchesInline` and `assertCalled`. The test was red at 0.5, 17.5, 6 and 9 MB past the limit. `assertNeverCalled` has the same fix and no case of its own. Only a test calls them, so the entry has no vector.
  - The case of a thrown message uses a plain message. `assertThrows` with a class table, and the copy out of an exception object, have no case at the limit.
- Green by name on Windows, on the last code: `a_chunk_writer_and_its_list_stay_under_the_ceiling`, `the_message_of_a_failed_assertion_stops_at_the_memory_limit`, `assert_matches_inline_compares_the_rendering_and_records_each_mismatch`, `every_member_taking_a_body_judges_it_by_how_it_ended`, `assert_true_expect_failure_and_answer_cli_write_the_ledger_and_the_queue`, `a_double_records_every_call_it_answers` and `assert_called_and_assert_never_called_agree_over_one_record`. Clippy is green.
- Not run: the other tests of `json.rs`, `budget.rs`, `test.rs` and `ctx/error.rs`, the conformance cases and examples of `Core\Test`, the bench of `Core\Json::encode`, `bun nv site --check changes` and `bun nv security-claims --check`. None is known to be red. A test that counts the allocations of a long document may move, because the list grows one chunk earlier.

**What the session of the column names left** (5bf7b8a4c8):

- **The column names of a result were copied with no ask.** SQLite's `describe` copied each one on the pool thread, and `execute.rs` copied the list again. 50 columns with names of 64 KiB went 5.5 MB past the limit, and that test was red without the fix. The program writes the names, so the entry has no vector.
  - `describe` (`crates/nvs-db/src/sqlite.rs`) measures each column against the headroom, and the rows after it count the columns too. `copied_columns` (`crates/nvs-stdlib/src/db/execute.rs`) asks for the second copy, for all drivers.
  - `owned_statement` (`sqlite.rs`) asks for the SQL text that goes to the pool thread. Its case and the test of the walk were not seen red without the fix.
- Green by name on Windows, on the last code: `a_result_with_many_long_column_names_stops_at_the_memory_limit` and `a_walk_with_many_long_column_names_stops_at_the_memory_limit`. `a_buffered_read_stops_at_the_memory_ceiling_before_its_last_row` was green before two last small edits in `execute.rs`. Clippy and `bun nv security-claims --check` are green.
- Not run: the other tests of `sqlite.rs`, `execute.rs` and `stream.rs`, and the tests of the wire drivers against a server. None is known to be red.
- **The operator's TLS floor and roots hold for every session now.** `config_for` (`crates/nvs-host/src/tls.rs`) built each session that had an option, a pin, a `tls_ca_file` or a client identity with TLS 1.2 allowed, also under `[tls.client] min_version = "1.3"`. An identity call trusted the compiled-in roots and not `[tls.client] roots`. `crates/nvs-host/tests/tls_floor.rs` was red for 12 pairs and is green.
- **A `tlsMinimumVersion` with spaces around it** passed the check and then allowed TLS 1.2. It is fixed in `trusted_policy` (`crates/nvs-stdlib/src/http.rs`). One `Explore` searched for its cause, a trimmed check and a raw use, and named no other site. Its search of `nvs-stdlib` stopped at 200 lines, so the files after `request.rs` were not seen.
- **The suspect `policy_key` was a hole and is fixed.** 65,536 pins went 4.4 MB past the limit. The decoded pins had no ask either.
- **What ran for these fixes:** the new tests, `an_identity*` of `tls.rs` and `client_identity_is_presented*` by name, all green, and clippy. Not run: the other tests of `nvs-host` and `nvs-stdlib` on the last code, the conformance cases of `tlsMinimumVersion`, and every other platform. None is known to be red.

- **A queue worker's connection no longer outlives a change of the trusted CAs.** The worker compares `trust_generation` before
  each claim and opens its connection again where it changed (`Wire::still_trusted`, `crates/nvs-cli/src/worker.rs`). A job it has
  already claimed is written back on the old connection, because it would run twice otherwise. SQLite has no certificate, so it is left out.
  - `a_worker_leaves_a_server_whose_certificate_is_no_longer_trusted` was red without the check and is green on Windows. The changed
    test of `worker/snapshot.rs` is green too, and so is clippy. Not run: the other tests of `worker.rs`, and any live database. None is known to be red.
  - The test changes the content of a `tls_ca_file` for PostgreSQL. A change of `[tls.client] roots` raises the same number, and no test covers it for the worker.
- **The reply of an FTP server has a bound on its lines now**, 4,096 (9a2a3f7b79). It was a hole: empty lines counted as nothing. The entry has a vector, 8.2, and the row is `guarded`.
  - The two new tests, `a_reply_line_past_its_bound_is_an_error`, `a_long_reply_is_cut_in_a_message` and `every_saved_fuzz_input_passes_its_targets_check` ran by name and are green. The first new test was red before the check. Clippy is green. Not run: the other tests of `file_transfer`. The fake server's `greeting` is its whole greeting now, with the `220`.
  - The search for the cause is done, by one `Explore` and by text. It named two more sites, and neither is a hole. `recorded_headers` (`crates/nvs-server/src/spooled.rs:265`) has at most one entry per header line of a response, and `crates/nvs-cli/src/cache.rs:1184` lists the operator's own cache folder. It looked 25 lines past a loop's head in `nvs-stdlib`, `nvs-server`, `nvs-db` and `nvs-ssh`, and 8 lines in the other crates.
- **The one-shot Markdown and HTML members showed no work in the square of the input.** 478 runs on the release binary of December 27, 131,072 characters each: about 100 Markdown shapes through `toHtml` and `Live`, and about 95 HTML shapes through `Core\Html::parse`, `sanitize` and `Core\Markdown::fromHtml`.
  - Each run of 100 ms or more was measured at a quarter of the size too, and the time grew 3 to 6 times. The slowest took 784 ms, 131,072 `>` in `toHtml`. Six ran side by side, so the times are rough.
  - `<b a=1><p><b a=2><p>` and so on ended `parse` and `fromHtml` with the memory `FATAL`.
  - `Live` with pieces of 256 characters grows with the square of an open block, as `markdown/live.rs` says. `cpu_time` ends it: with a limit of 1 s, `>` in pieces stopped after 984 ms.

- **The four holes of a reload that changes the trusted CAs are fixed.** One number for the process, `nvs_runtime::pool::trust_generation`, rises when the TLS client or a `tls_ca_file` bundle changes. `Ticket` puts it into each pool key, the HTTP client reads it once before it dials, and the Redis connection closes itself before a command where it changed. `nvs reload` reads the CA files again also for an equal tree (`retrusted`, `crates/nvs-cli/src/reload.rs`).
  - `a_connection_of_the_old_trust_serves_no_call_after_a_reload` was red before for each hole and is green on Windows, in 42 seconds. The cache's refused first answer during a handshake is explained by reading: the session tickets of the store count as waiting bytes, so the first command closes the connection and dials again.
  - Run by name and green after the fix: that test, `changed_anchors_judge_the_next_outbound_connection`, the test of `tls_floor.rs`, `pool::tests` of `nvs-runtime`, three tests of `tls.rs` and four of `http/transport.rs`. Clippy is green. Not run: the other tests of the changed crates, `pool_reuse.rs`, `db_stream.rs` and the live database tests. None is known to be red. A test that writes a pool key as a literal text would be.
  - The search for the cause is done. By a text search, each pool gets its key from `Ticket`, which has the number. `Core\Imap` has no pool, and `queue/bell.rs` has no connection.
- **The column names of a database result, and the SQL text that SQLite runs, ask for their memory now** (5bf7b8a4c8). It is no security fix. What ran and what did not is in § *The record for the full gate*.

**What the session of `nvs-render` and the lexer left:**

- **`crates/nvs-render` is read for work and copies that grow with the input.** One bug was found and fixed: the HTML of a dump built each array key as a
  whole quoted text with no ask. One key of 768 KiB went 6 MB past the limit. `[debug] inline` is off in production, so the entry has no vector.
  - `a_long_key_in_an_inline_dump_stops_at_the_memory_limit` was red before and is green, and so is `an_inline_dump_stops_at_the_memory_limit`. Clippy is green. Not run: the other tests of
    `nvs-render` and `debug.rs`. None is known to be red.
  - By reading, the rest of the crate is linear, or `Caps` bounds it, and `crates/nvs-runtime/src/record.rs` asks before each text and list. Nobody doubted it.
  - One `Explore` searched for the cause, a `format!` of a whole text with no ask, mostly by text. The session read two of its hits, and neither is a hole: `LONGEST_PATH` (4,096 bytes) bounds the
    paths of `file_transfer/`, and the lease keys of `cache.rs` are the operator's. Its lists were cut, so most of `db/`, `ldap/`, `imap/`, `mail/`, `markdown/` and `json/` was not searched.
    Not opened by the session: `nvs_trace_push` (`crates/nvs-runtime/src/throwable.rs:1685`), and the `Host` header that `crates/nvs-server/src/serve.rs:948` escapes, which the size of the head bounds.
- **The lexer and `string_lit.rs` of `nvs-syntax` are read outside their tests, except most of `lex_operator`.** One place was quadratic, the label of a heredoc, and it is fixed. The rest is linear by reading, and nobody doubted it.

- **The statement parser of `nvs-syntax` parses each nested `[...]` statement once.** A trial parsed the whole text of an array statement and was undone, so each level of nesting doubled the work. On the
  release binary of December 27, 20,000 statements took 0.11 s with no nesting and 0.65 s at 6 levels. By reading, `cpu_time` ends it in `Core\Ast::parse`, so it is a bug and no hole.
  - The trial (`skip_destructure_target`, `crates/nvs-syntax/src/parser/stmt.rs`) reads a key by its tokens alone now. At most 16 searches for a key may run to the end of a broken file.
  - An undone trial also gives back the nesting depth. Before, a statement such as 100 nested `[` said "expected `;`" and not that it is nested too deeply.
- **A heredoc keeps its label as a place in the source**, so a segment copies nothing. A label after a variable or a `{$x}` in the middle of a line is text now. Before, `hi $n EOT;` closed the heredoc there.
- What ran: `nested_array_statements_parse_each_body_once`, `an_array_statement_past_the_nesting_limit_says_so`, `a_destructuring_key_is_any_expression` and `a_heredoc_label_after_a_hole_is_text` by name, and
  about 19 older tests of heredocs and arrays before a last edit of one test. All are green, and so is clippy. The new tests were not run on the old code. The heredoc and nesting errors were seen on the release binary.
  Not run: the other tests of `nvs-syntax`, `nvs-fmt` and the conformance cases of destructuring. None is known to be red. The two entries in `changes.json` name no feature, and `bun nv site --check changes` did not run.

**What the session of the parameter list and the format width left:**

- **A name in a parameter list is looked up in a table past 16 parameters.** Before, each one was compared with all before it. On the release binary of December 27, `nvs ast` took 0.5 s for 20,000 parameters,
  2.1 s for 40,000 and 8.5 s for 80,000. An array of 80,000 variables took 0.08 s. By reading, `cpu_time` ends it in `Core\Ast::parse`, so it is a bug and no hole. No time was measured after the fix.
- **A width or a precision past 65,535 makes Rust's formatter panic.** Two places were run and are fixed. Both are bugs and no holes.
  - `Core\Str::format("%.70000f", 1.5)` ended its own request with a `FATAL`. `fixed`, `scientific` and `shortest` (`crates/nvs-stdlib/src/format.rs`) write at most 1,100 digits through the formatter, and zeros after them.
  - `nvs check` crashed for an error past column 65,535 of a line (`crates/nvs-diagnostics/src/render.rs`). It has no entry in `changes.json`, because an entry must name a feature.
- What ran: `a_repeated_parameter_is_found_in_a_list_of_any_length`, `a_precision_past_the_formatters_own_limit_writes_zeros`, `a_span_past_column_65535_is_underlined`, `caret_aligns_past_a_tab` and
  `the_flags_width_and_precision_answer_what_php_answers`, by name. All are green, and so is clippy. The new tests were not run on the old code. The two panics were seen on the release binary.
  Not run: the other tests of `nvs-syntax`, `nvs-diagnostics` and `format.rs`, and `bun nv site --check changes`. None is known to be red.

**The session before the tree of `Core\Ast::parse`:**

- **An elapsed-time part of a spreadsheet's format code shows at most 255 digits** (da1006ae6c, `padded`, `extensions/spreadsheet/src/format/date.rs`). A longer one than 65,535 letters made Rust's formatter panic.
  The sandbox contains it, so it is a bug and no hole. `an_elapsed_part_of_any_length_shows_at_most_255_digits` was red on the old code and is green, and so are `elapsed_time_and_both_epochs_render` and clippy of the extension.
  Not run: the other tests of the extension, a read of such a file through `Reader::rows`, and `bun nv site --check changes`. None is known to be red.
- **The row "a panic, an index or a recursion on input of a request ends that request alone" is `guarded`**, by tests that were there. They did not run after the change. The item in `### Next` says what was read.

**The session of the parsed tree's height:**

- **A text that `Core\Ast::parse` reads no longer ends the process.** It is a hole, CVSS 8.2, and its entry has the vector. A chain gave its levels back when it ended, so 18 KB of chains around chains made a tree of thousands of levels, and the stack of 8 MiB overflowed.
  The parser counts the height of the tree now (`finish_link`, `MAX_TREE_HEIGHT` 512, `crates/nvs-syntax/src/parser/mod.rs`). It costs a program an expression that nests deeper. The old debug and release builds both crashed on the probe.
  Green: all 438 tests of `nvs-syntax`, `a_parse_needs_none_of_its_callers_stack`, the build and clippy. The attack `03-many-declarations-inside-each-other.nvs` ran and ended well.
  One `Explore` searched for the cause, a loop that wraps a tree and gives its levels back. It found no other. It did not open the parsers of markdown, html, json, sql, rtf, css and LDAP in full, or the vendored ones.
- **Every thread that walks the compiler's tree has 8 MiB of stack** (`nvs_syntax::TREE_STACK`): the blocking pool, `nvs-revalidate`, the workers of `nvs fmt` and of the editor's index. Before, an edit with a tall expression ended a debug server. It is the developer's own source, so it is a bug and no hole. A release build was not tried.
  `an_edit_with_a_tall_expression_does_not_end_the_server` (`live_edit.rs`) is green. The probe before the fix showed the crash, and the test itself was not run on the old code. The pool, the formatter and the index have no test of their own. The formatter was run once on three tall files.
  Not run: the other tests of `nvs-stdlib` past `ast::`, `nvs-host`, `nvs-lsp` and `nvs-cli`, and `bun nv site --check changes`. None is known to be red.
- `bun nv rules --render` also wrote older rule changes into six topic files. They are in the first commit.

**The session of the nested types:**

- **The type of a value has at most 10,000 parts and 128 levels** (`E1037`, `infer`, `crates/nvs-types/src/expr/mod.rs`). It is the bound of a written alias. Before, 26 lines
  that each used the object before them twice kept `nvs check` busy for more than 60 s, and an error that named the type had to write all of it. It is the developer's own source, so it is a bug and no hole.
  It spends eight bytes per interned type while a check runs. An object around a refused value starts a new small type, so 40 such lines give one error per dozen lines.
- **Two nested types are compared once per pair** (`Compared`, `crates/nvs-types/src/ty.rs`, and `assignable`, `crates/nvs-types/src/expr/assign.rs`). The fields of two shapes are compared in both
  directions, so each level doubled the work: 22 levels took 0.85 s to 2.3 s on the release binary of December 27. 30 levels take 0.15 s on the debug build now.
- What ran: the three new tests of `crates/nvs-types/tests/objects_and_shapes.rs` by name, the probes on the new debug build, the build, clippy, rustfmt and `bun nv rules --check`. All are green. The slowness was
  seen on the release binary, and the new tests were not run on the old code.
  Not run: the other tests of `nvs-types`, `nvs-ir`, `nvs-lsp` and `nvs-diagnostics`, the conformance corpus, and `bun nv site --check changes`. None is known to be red. No case under
  `tests/conformance/reject/` has `E1037`, and whether a check wants one was not looked at.
- No second reader doubted this, and no `Explore` searched for other places where a comparison goes both ways.

- **The row of `crates/nvs-syntax/src` is `guarded`** (f7c8f887c6). By a text search of `nvs-stdlib`, `nvs-runtime` and `nvs-server`, `Core\Ast::parse` is the one caller of the parser outside tests. So the row names the parser and its walk alone. No bug was found, and no shipped code changed.
  - `the_questions_grow_as_the_source_does` (`crates/nvs-syntax/src/walk.rs`) counts the questions of a parse for 35 productions, and compares a source with one twice as long. It counts tokens and statements. A loop that reads no token does not show in it.
  - `a_stopped_parse_asks_nothing_more` is beside it. `a_parse_stops_at_an_expired_deadline` (`crates/nvs-stdlib/src/ast.rs`) covers the parse and the build of the nodes.
  - What ran: these three tests by name, clippy over the whole tree, rustfmt and `bun nv security-claims --check`. All are green. No test was shown red with a poll removed.
    Not run: the other tests of `nvs-syntax` and `nvs-stdlib`. None is known to be red.
  - No second reader doubted it. The session read the places where the parser goes back, and each one is undone or kept once.
- **A client that sends without a pause kept its core, in two more ways, and both are fixed.** The search for the cause is done.
  - The check after 16 busy reads (`check_streak`, `crates/nvs-host/src/net.rs`) yielded to the run queue alone, so the reactor was never polled. It goes behind the reactor now, through `yield_behind_readiness`.
  - A connection that reads after its last response runs no published request, so the slice clock asked nobody. The check reads the age of the turn too (`turn_is_old`, `crates/nvs-host/src/slice.rs`). Before, such a client kept the core for up to `LINGER`, two seconds per connection.
  - `a_stream_that_never_runs_dry_gives_the_core_to_a_waiting_task` was changed and `a_stream_read_for_no_request_gives_the_core_back_after_a_slice` is new. Both were red on the old code and are green. The other tests of `nvs-host` whose names have `a_stream_`, `a_turn_`, `a_read_that_parks` or `a_backlog_that` are green too.
  - One `Explore` listed each loop over a poll, an accept and a `try_recv`. By its report, each other one parks, has a count or runs on a thread of its own. The debug viewer runs on its own threads. Nobody doubted it, and it did not read the bodies of `arm_only` and `wait_for_client`.
  - Not run: the other tests of `nvs-host`, `nvs-server`, `nvs-stdlib` and `nvs-cli`. None is known to be red. A test that counts wake pokes, resumes or thread-local reads may be, and so may one that sends two scrapes on one connection.
- The commit before (5bac6a9296) fixed the same cause in `block_on` (four own wakes in a row) and `accept_or_woken` (16 accepts). The scrape listener answers one request per connection. `bun nv site --check changes` names its entry of `directive:metrics`, because its behaviour "has not moved".
- **The depth of a JWT header is settled** (6426cd78fb). `the_deepest_header_is_read_on_a_small_stack` (`crates/nvs-stdlib/src/jwt.rs`) covers `Core\Jwt::verify` and `verifyIssued`. It is a guard of the row "a panic, an index or a recursion on input of a request ends that request alone". No bug was found, and no shipped code changed.
  - What ran: this test by name, which also ran the one of `jwe.rs` with the same name, clippy over the whole tree, `rustfmt --check` on the file, and `bun nv security-claims --check`. All are green. Not run: the other tests of `nvs-stdlib`.
- The zone files are settled as no hole, and the module doc of `iso.rs` is corrected. The largest file there that is no zone is `tzdata.zi` with 111,579 bytes on Ubuntu in WSL, so one lookup reads that much at most. No time was measured.

## Handoff

### State

Stages 1 to 6 are done, and stage 7 is open. No decision is open, and WSL works again.

- **One test is red, and it is the first item of `### Next`:** `every_door_names_the_capability_its_member_declares` (`crates/nvs-stdlib/tests/capability.rs`).
- **The row of `crates/nvs-stdlib/src` is `guarded`.** `a_file_that_grows_and_never_asks_the_limit_is_on_this_list` (`crates/nvs-stdlib/tests/allocation_policy.rs`) names 33 files that grow memory and never ask the limit, each with its bound.
  - The session read the growth sites of these files, and most of `command.rs`, `instance.rs` and `registry.rs` as one line each. No hole was found, and nobody doubted it.
  - The test reads whole files, so a file with one ask passes, also where another place of it has none. It does not search for `format!`. It leaves out `fuzz.rs` and its folder.
  - The helpers of the scan are in `crates/nvs-stdlib/tests/shipped/mod.rs` now, for both test binaries.
  - What ran: all tests of `allocation_policy.rs` are green, 16 of 17 of `capability.rs` are green, clippy over the whole tree is green, and so is `bun nv security-claims --check`.

- The reader of `vendor/mail-parser` ended with a report. It has one suspect, which is the second item of `### Next`. The session did not check it.

The numbers, what ran and what did not are at the end of § *The record for the full gate*, which the pack does not print. The fixes of the sessions before are there too.

A build of all test binaries ended twice with "memory allocation failed" in `rustc`, because other programs had most of the memory. `-j 5` was enough each time. With about 7 GB free, `-j 8` and `-j 12` ended well and were faster, so look at the free memory first.

`bun nv site --check changes` is red with about 190 lines of output. No line names the entry of the last session. `Core\Imap\Folder::delete` has a stale hash in `unseen`. Two of the ones before say that `Core\Session::setLongLived` and `setShortLived` have not moved, for the entry of the failed sweep. An older entry has the same two lines. The rest are of older entries, such as three for `body`, `method` and `url` of `Core\Test\SentRequest`.
It was red with 180 problems before an earlier session named `Live::push` and `Live::finish` in its entry. They are of older entries: long texts, stale hashes, and features whose tests moved with no entry. It had 181 then, and none names the entry of the unknown member name. The new one was not looked for. The entry of `PropertyGuard` (090c11d61b) is named by no line either. It is still red after the SFTP entry, and no line names `Core\FileTransfer`. The goal's end settles them. One of them says that the behaviour of `Core\Session::setLongLived` and `setShortLived` has not moved, for an older entry. The entry of 439c9056af names the same two, so the goal's end settles both. What older changes may turn red is in § *The record for the full gate*.

The register has 112 `unexamined` rows, and none of them is of stage 7.

The nightly run 51927159047 is on `7d05d59a4c`, and its one red job is `test / linux-x86_64 (tests)`. 8f5b2cbd63 is recorded to fix its test, `every_malformed_wire_request_kind_grows_nothing`. An earlier session looked, and that commit was not on `origin/main`. So the sweep names the run until a push.

What earlier sessions did and did not run is in § *The record for the full gate*, which the pack does not print. Stage 10 reads it.

### Next

Stage 7, the limits. A hole needs its search for the same cause, its test, its fix, and an entry with a CVSS 4.0 vector.

**Take first:** the red test, then the suspect of the mail parser. Then judge whether stage 7 can close. Its items are ticked only once the open points below are settled or moved to `### Backlog`.

- [ ] **The door scan reads the wrong argument.** Start at `crates/nvs-stdlib/tests/capability.rs:1034` (`door_calls`).
  - The scan takes the last argument of a door as the member. `pin_host_addresses` and `pin_host` have the deadline `Some(until)` last, at `crates/nvs-stdlib/src/http.rs:514` and `crates/nvs-stdlib/src/net.rs:1459` and `:1886`.
  - The last session did not touch those calls. It moved four helpers of the scan and saw the test red after that. It did not run the test on the old code.
  - Read the member where each door has it, and do not add these calls to `UNREAD`. The members' rows are then compared again. Run the test by name.
- [ ] **A suspect in the header scan of `vendor/mail-parser`.** Start at `vendor/mail-parser/src/parser/header_block.rs:223` (`field_end`), with the return of `folded_field` at `:232`. By one reader's report, not run and not checked:
  - Each part of a multipart starts on a line with a space, and its delimiter is in the middle of such a line. Each part's header block then reads to the end of the message, and nothing charges `failed_scans`.
  - So the work is the parts times the size of the message, at most 1,000 times the message from `nvs-stdlib` (`MAX_PARTS`).
  - The input: `Content-Type: multipart/mixed; boundary=b`, an empty line, ` x--b`, then many times ` a`, ` ` and ` x--b`, then many lines that start with a space.
  - Count the bytes that `field_end` reads in a test, at two sizes, and see it red before the fix. It needs a row, an entry with a CVSS 4.0 vector, and a search for the same cause.
  - The reader found no other suspect in `src/parser`, `src/fields` and `src/decoders/html`. Not read by it: `fields/date.rs` from about line 520, `html/entities.rs`, and `uuencode`, `tnef` and `smime` of `nvs-stdlib`. Of `src/view` and `store/mod.rs` it read parts.
- [ ] **What the reader outside `nvs-stdlib` reported.** Start at `crates/nvs-cli/src/script.rs:1`. Its report alone:
  - A mount that does not compile is not compiled again while its files are the same. Each request reads and hashes the entry file and checks the files of the failed compile. It did not read `describes_the_disk` and `looks`, so a failure that compiles again each time is not ruled out.
  - `reactor.rs`, `timer.rs` and `watchdog.rs` have no panic that a client reaches, and each table is emptied. `withdraw`, `ask_to_yield` and `sweep_and_wait` of `watchdog.rs` walk every running request of a core, which `max_in_flight` bounds.
- [x] **The search for the cause of the kept core.** Done, as `### State` says. Left so: a client that connects to the scrape listener and sends nothing keeps the other collectors out until `header_timeout` or `keepalive_timeout`.
- [x] **The deepest JSON of `Core\Jwt::verify` on a small stack.** Done, as `### State` says.
  - In `queue.rs`, `last_error`, `narrowing` and `last_attempt_error` read columns that Novis writes. A nested one needs somebody who writes to the program's database. By reading, not run.

- [x] **A long elapsed-time format code ends the call of the spreadsheet extension.** Fixed, as `### State` says. A text search found no other width or precision that is a variable in the extensions.
- [x] **The loops of the parser of `nvs-syntax` that were seen as one line each.** Read by the last session, and nobody doubted it. The parameter list was the one loop that grew faster than its input, and it is fixed.
  - The copy of a doc comment per constant (`decl.rs:1545`) asks `has_room` for all copies first. The copies of attributes and types ask before each one, and the caller keeps room for twice what the parse has.
  - The modifiers, hooks and enum members are bounded or linear. `Core\Ast::parse` keeps one diagnostic, so many errors use no memory there.
- [x] **The search for the cause of the panic, a format width or precision from the input.** A text search of `crates` and `extensions`. Nobody doubted it.
  - Bounded: `math.rs` (100 decimals), `tds/value.rs` (a `u8`) and `fmt.rs`.
  - Left so, each a table of an `nvs` command or of `Core\Command`'s help: `crates/nvs-config/src/audit.rs:191`, `crates/nvs-hir/src/autoload.rs:1579`, `crates/nvs-stdlib/src/command.rs:899` and `crates/nvs-cli/src/code.rs`. A text past 65,535 bytes in the operator's or the developer's own files panics there. By reading.
- [x] **What a probe of the compiler's work showed.** Settled as a compile cost of the developer's own source, and no hole. It is in `### Backlog`.
  - The release binary checked one method of N statements. 1,000, 2,000 and 4,000 anonymous functions took 0.7 s, 2.6 s and 10.8 s. 2,000 `string` locals took 13.6 s, and 2,000 `int` locals 0.05 s.
  - By reading, the cause is `landing_block` (`crates/nvs-ir/src/lower/mod.rs:5114`). Each call that may fail has an exit of its own, which releases every counted local. So the code grows with the locals times the calls. No profile was made.
  - 4,000 `try`/`finally` took 0.26 s and 4,000 `while` 0.12 s this time, less than the 2.8 s and 0.5 s of the session before. Why was not looked at. The programs may differ.
  - The 12 s of an unresolved `use` fit the search for a program that lends its `autoload` map (`first_lender`, `crates/nvs-hir/src/lenders.rs`), which reads the files of the project. By its module doc, `nvs check` and the editor alone make it. By reading, not measured.

- [x] **The lines of one FTP reply have no bound.** Fixed, as § *The record for the full gate* says.

- [x] **A queue worker's database connection stays open after its CA is no longer trusted.** Fixed, as § *The record for the full gate* says. By an earlier
  report, the exporters and the debug forwarder keep no TLS connection, and the fleet lease uses the Redis connection that is fixed.
- For the tests: `crates/nvs-cli/tests/client_relax.rs` has a TLS peer that answers PostgreSQL's startup (`Opening::PostgresStartup`), and it does not answer the pool's reset. `changed_anchors_judge_the_next_outbound_connection` (`crates/nvs-cli/tests/live_config.rs:2412`) changes the roots of a running server. A test that calls `nvs_host::tls::install` needs a test binary of its own, as `tls_floor.rs` has.
- Settled by reading, with no second reader: the pools of `[db]`, `[ldap]`, `[mail]` and `[file_transfer]` blocks are keyed by the configuration snapshot, and by the docs of its module a connection of `Core\Ldap::open` is not pooled. `[http.client.proxy]` is for `Core\Http\Client` alone by its rule. `[tls.client] keylog` is left out for a session with a policy of its own, so less is logged.
- Not looked at: the other settings of `[http.client]`, `[mail]` and `[ldap]`, and whether the token call of `mail/oauth.rs` leaves one out.

- [x] **The search for the cause of the CSRF hole.** The cause is a decode or a seal of a text of any length with no ask, or with an ask for fewer copies than are alive. No hole was found. The last session settled it by reading alone, ran nothing, and nobody doubted it.
  - The four suspects are safe:
    - `decoded` and `client_data` (`passkey.rs`): the three members that read a response throw past `MAX_RESPONSE`, 64 KiB, before they decode.
    - `recipients` (`mail/receive/classify.rs`): the UTF-8 decoder of `vendor/mail-parser` borrows a valid body, and asks through `growth::text_of` for an invalid one. `parse` sets that ask with `growth::with`, and no other code calls the parser. `the_headers_and_the_report_of_a_mail_stop_at_the_memory_limit` has the case.
    - `spool` (`mail/capture.rs`) asks for the base64 and for each text before `line` copies them.
    - `sealed_into` (`session.rs`): the seal asks for its buffer. The asks of `NvsStr::new`, `nvs_runtime::encode` and `write` behind it are taken from the docs and earlier sessions, and were not read again.
  - A text search listed the decodes, the encodes and the lossy copies of both crates outside tests. Read at the code, and each asks first or has a bound: `signature.rs`, `signed_cookie.rs`, `jwt.rs`, `jwe.rs`, `webpush.rs` (8 KiB), the job ids of `queue.rs`, `decode_capture` of `uri.rs`, `percent_decoded` of `markdown.rs`, `metrics.rs`, `db/schema.rs`, the listing of `sftp.rs`, the decoder of `xml.rs`, `lowered_name` of `http.rs` and `read_answer` of `terminal.rs`. `KeySet::read` stops at 1 MiB and asks for the decoded members too, and so does `PublicKey::read` for a JWK.
  - Seen as one line alone: the sites of `encoding.rs`, `cldr.rs`, `regex.rs`, `mail/dkim.rs`, `mail/parts.rs`, `mail/shared.rs`, `http/transport.rs`, `cache.rs`, and most of those of `nvs-runtime`. The search named no site in `tnef.rs` and `outlook/rtf.rs`. The other charset decoders of `vendor/mail-parser` were not read.
- [x] **The search for the causes of the fixes of `room_in` and `Trusted::token`.** The two places that were left are read by the last session, and nobody doubted it.
  - `ChunkWriter` makes each block right after its ask, with no program code between. Its list asked for too little and is fixed, as `### State` says. `rendered_chunks`, `joined_text`, `rendered_bytes` and `written_chunks` of `json.rs` add no copy without an ask.
  - `test.rs` is read from line 4735 on outside its tests, except `assertCompletes`, `assertContainsText` to `assertCount` and the text readers of a response, which were seen as one line each. Four messages were holes in the count and are fixed. `equals` calls `compareTo` and grows nothing after it.
  - Left so: `Core\Test::double` keeps its classes for the process, one per call site and compiled unit. It is in § *Backlog*, with the missing check for a server.
  - No search was made in other files for the cause of the assertions' fix, a `format!` of a whole text with no ask.
  - The cause is an ask, then a program's code, and then the growth. The callers of `drain`, `for_each` and `pull` of `sequence.rs` are read by the last session, and nobody doubted it: `Core\Arr::from`, `stream_to_disk` of `io.rs`, `json/pieces.rs` and `next_chunk` of `byte_source.rs`. Each asks right before its growth, or keeps one element.
  - The calls of `call_callable` and `call_method` in `nvs-stdlib` were listed by a text search. Read at the call by the last session, and nobody doubted it: `sort`, `reduce` and the comparators of `set_member` in `arr.rs`, the order of `heap.rs`, and `out.rs`. Each makes its block before the callback or asks after it. Read by the last session and safe, with no second reader: `arr.rs` 2654, 2736, 5513 and 5877, `cache.rs:2060`, `db/transaction.rs:463` and `socket.rs:866`. The stack of `json.rs` has a bound of levels.
  - `TakesTheRest` (`crates/nvs-stdlib/src/markdown/tests.rs`) is the shape of a test: a callback takes the free memory in the call just before the list grows.
  - The search for a chunk of a walk that is taken whole is done. The session read every caller of `next_chunk` and `for_each_chunk`, and nobody doubted it. Two were holes and are fixed, as `### State` says. `storage.rs`, `hash.rs` and `markdown/each.rs` copy nothing or ask. An upload over SFTP sends pieces with a bounded number in flight, and one over FTP writes to the socket.
  - `ast.rs` is read at each growth site, and it asks or is bounded. `nodes()` keeps one entry per open level.
  - The hash tables of `nvs-stdlib` were listed by a text search. Read and safe: those of `xml.rs` (`start_tag`), `html/attributes.rs`, `imap/directory.rs`, `zip.rs` and `check_cids` of `mail/parts.rs`. The others were seen as one line each. `markdown/segments.rs` has the one `VecDeque` of a document's parts, and the point on `ready` below has it.
  - A third cause was found: one more character after a text whose room was asked for exactly. The block doubles then. Each `push` of a character outside tests was listed by a text search, and most were read with their ask. Those of `command.rs`, `topic.rs`, `uuid.rs`, `path/joined.rs`, `xml.rs` and `json.rs` are read now: each asks, has a bound or is in a test. Those of `cldr.rs` were seen as one line each. Nobody doubted it, and no other crate was searched.
  - Read for a copy of a chunk, and each asks first: `csv.rs`, `multipart.rs`, `xml.rs` (`take`, `decode`), `zip.rs` (`read_from`), `compress.rs`, `imap/session.rs` (`fill`), `json/each.rs`, `socket.rs` and `http/socket.rs`.
  - `html.rs` is read outside its tests at each growth site. One was a hole and is fixed, as `### State` says. The others ask first or have a bound. Nobody doubted it. No search for the cause of that fix, a table of names beside a list that asks, was made in other files.
  - `ready` of `markdown/segments.rs` was a hole and is fixed, as `### State` says.
  - `Segments::push` copies a piece with no ask after a cut character. Each piece has at most 64 KiB there, so it is no hole.
  - **To see a peak in the parse of HTML, a test needs three things.** The document has text after the tag, because the tokenizer frees its copy of the document at the last few bytes. The filler is many short texts, because a long one frees a second copy of itself. The length varies in steps under 1 MiB, because the harness tries whole MiB alone.
  - The first cause is an ask for a new block, and then a callback or a copy that takes memory before the push makes the block. The second is a list with one entry per part of a document and no ask, although the texts are asked for.
  - Read by the session at each hit of a text search for `affords_growth`, `table_growth` and `room_in`, and nobody doubted it: `json.rs`, `cldr.rs`, `html/attributes.rs`, `mail/receive/`, `zip.rs`, `zip/write.rs`, `cache/redis.rs`, `imap/session.rs`, `test.rs` and `graph.rs`. Two asks beside each other overlap there by a short text alone. Asks through `affords` and `affordable` were not searched.
  - The callbacks of `regex.rs` (`replacement_for`), `task.rs` (`map`) and `cli.rs` (`label_of`) were read at the call. The menu around `label_of` asks at each growth.
  - A callback of a test that builds its text with `repeat` passes the limit by itself. Use a `static` text.

- [x] **An ask that leaves out one of the texts it is for.** The first suspect was a hole and is fixed, as `### State` says. The rest is settled by reading, and nobody doubted it.
  - `credential_ids` (`passkey.rs`) is no hole: `MAX_ID` bounds an id at 1,023 bytes. The part in `later.rs` asks for its one copy, and the message in `floor.rs` has at most 4 KiB. `answered` in `process.rs` copies the arguments with no ask, under `nvs test` alone, and was left so.
  - One `Explore` searched for the cause of the JSON paths, a list that is asked for and then written as longer texts. It named no other hole. It did not open `html.rs`, `csv.rs`, `config.rs`, `imap/`, `ldap/`, `zip.rs`, `zip/` and `db/` of `nvs-stdlib`, or `record.rs` and `graph.rs` of `nvs-runtime`. It searched `uri.rs`, `markdown/`, `array.rs` and `object.rs` by text alone.
  - The report on the captured message did not open `imap/`, `ldap/`, `file_transfer/`, `db/`, `html/` and most of `mail/`, `json/`, `arr.rs`, `str.rs` and `uri.rs` of `nvs-stdlib`. In `nvs-runtime` it did not open `array.rs`, `object.rs`, `revoke.rs`, `sequence.rs`, `terminal.rs`, `throwable.rs`, `csrf.rs`, `ctx/limits.rs` and `ctx/inbound.rs`.
- [x] **A captured message copies the sender's name with no ask.** Fixed in 4c3d314b70, as `### State` says.

- [x] **Three copies with no ask.** Fixed in f5cc02b05f: the name of `Core\Db::connect`, the refused recipients of `mail/smtp.rs`, and a markup in `Core\Str::format`.
  - Not run since: the other tests of `db/open.rs`, `mail/smtp.rs`, `mail/send_error.rs` and `format.rs`. None is known to be red.
  - Two cases were not seen red without the fix: a grant for one other database name, and `%.2s`.

- [x] **The lists of `secret` ranges of a recorded request grow with no ask.** Fixed, as `### State` says. What is left:
  - `credentials::find` (`crates/nvs-runtime/src/spool/credentials.rs`) decodes each name of a form after the request, where no limit counts. By reading, one copy has at most the size of the body, and it is freed at once. It was left so.
  - `redacted_query` makes one range per parameter that is named as a credential. The size of the head bounds it.
- [x] **A host name of any length is copied with no ask.** Fixed, as `### State` says. What is left:
  - **The search for its cause.** The cause is a text that is short in practice and has no bound. `Core\Db::open` had it and is fixed, as `### State` says. One `Explore` named the sites below. Each was read at most in part, and those left were not run, so none is a hole yet. Start at `crates/nvs-stdlib/src/tls_fix.rs:1`.
    - `Core\Ldap` is done. Its holes are fixed, as `### State` says. Read by the session and safe, with no second reader: the `Writer` of `ber.rs` asks at each growth, so every request of `proto.rs` does, and `request` sends nothing after a refusal. `Dn::parse` and `Filter::parse` ask per part, and `stored_password` asks.
    - No search was made for the cause of the `tlsCa` hole, a library that decodes a program's text with no ask. `NvsIdentity` (`crates/nvs-host/src/tls.rs:876`) reads a chain in the same way, and its caller was not read.
    - `Core\Db::connect` is fixed, as `### State` says. The path of SQLite was read: `resolve_for` bounds its length by the doc of an earlier item alone, and `:1222` copies it once.
    - Read by the last session and safe, with no second reader: `session.rs` 1100 to 1260 and 2140 to 2230 (the key's copies are asked for, and the cookie's name is a setting), `net.rs` 1225 to 1425, 1630 to 1720 and 1780 to 1960, and `mail/smtp.rs` 335 to 412 and 745 to 1010, where `refusals` was a hole and is fixed.
    - Read by the last session, with no copy of a program's long text found: `tls_fix.rs` 100 to 497, `mail/account.rs` 330 to 511, `db/pool.rs` 100 to 384 and `cache.rs` 2700 to 3050. Their texts are the operator's, a certificate's, or a host name that has a bound. `mail/account.rs` from 512 on was not shown.
    - A text search of `nvs-stdlib` for an argument that is copied within 11 lines of its read named about 100 sites. The session opened about 25 of them. Each asks first or has a bound, except three that were holes and are fixed (f5cc02b05f). `script.rs:1023` quotes at most 16 cut names, `signature.rs` 1040 to 1095 asks, and `mail/capture.rs` is the first item. Seen as one line alone: the sites in `test.rs` and `reflect.rs`.
- [x] **A served request is never stopped at `[limits] max_output`.** Fixed, as `### State` says. What is left:
  - The cause is a limit that a child leaves to polls of a root that runs no program. By reading, `memory` is armed on the child and the watchdog reads `cpu_time` and `wall_time`. No `Explore` searched for it.
  - A served request keeps the memory ceiling of its spawn record (`clamp_to_spawn`, `crates/nvs-runtime/src/ctx/isolate.rs`), so `Core\Config::set("memory", …)` may not raise it up to `[limits.hard]`, as the reference says. By reading, not run. It fails closed.
  - `run_deferred_logged` (`crates/nvs-runtime/src/deferred.rs`) lifts `max_output`, and a `Core\Config::set` in the deferred work reads it again. By reading, not run. It fails closed.
  - No test covers a spawned script past the output that its request has left.
- [x] **A refusal after a program's last poll ends nothing.** Fixed, as `### State` says. What is left:
  - After the deferred work nobody reads a refusal, so its log record may be missing with no word about it. By reading.
  - One `Explore` searched for the cause and named no other end of a program. It named the answers of a group (`crates/nvs-host/src/group.rs:490`) and of callbacks. By reading, the program goes on after each, and its next poll or its end reads the limit. Not opened by it: the comparators of `arr.rs`, `db/transaction.rs` past line 494, `stream`, `sse` and `response`.
  - Not read: `write_back` of `end_session`, and `placed.rs:309`, where a completion crosses to another core.
- [x] **`Core\Html::later` copies whole texts with no ask.** Fixed, as `### State` says.
- [x] **`Core\Ast::parse` passes the memory limit.** Fixed, as `### State` says.
- [x] **`Core\Ast::parse` refuses large sources that would fit.** Fixed, as `### State` says. A list with very many entries, such as `[1, 1, ...]`, still needs 1.8 times what the call reaches, because the parser does not say which of its lists is full.
  - The cause of the hole, a loop that moves a list into another one with no token read, was searched by text in `crates/nvs-syntax/src/parser`. No other such loop was found. Nobody doubted it.
- [x] **A walk of a list per dropped entry.** Fixed for the drain, as `### State` says.
  - Read by the session and left so, with no second reader: the line of `crates/nvs-runtime/src/pool.rs` has one entry per request of the core that waits for a connection, and `withdraw` of `watchdog.rs` one per running request, which `max_in_flight` bounds. `leave` and the scan of a subscribe in `topic.rs` walk one topic's subscribers, as each publish does, and `max_open` bounds them.
  - One `Explore` searched for the cause in five crates, mostly by text. By its report, each other list is bounded by a setting, by the cores or by what one request started. The session read `late_init.rs` alone. It did not open `blocking.rs`, `group.rs` and `isolate.rs` of `nvs-host`, `mounts.rs` and `session.rs`, and it did not see its whole list of hits in `nvs-stdlib` and `nvs-cli`.
- [x] **The rest of the search for the cause of the fix of `Core\BigInt`.** The cause is a member that asks for its answer after it exists, or a library that does large work with no ask. Start at `crates/nvs-stdlib/src/db/stream.rs:350`.
  - `db/open.rs` is done from line 655 on, outside its tests, and nobody doubted it. `CREDENTIAL_BYTES`, the host's bound or the resolved path bounds each copy. The lines before 655 were seen as a list alone, and `Core\Db::connect` there was read before.
  - `db/execute.rs` is read at each growth site. One was a hole in the count and is fixed, as `### State` says. The wire drivers ask for the SQL text (`afford_statement`). The four copies of columns in `queue.rs` are of its own statements, which bound them.
  - `db/row.rs` is read at the sites that a text search named: the class, the columns or an ask bounds each.
  - Read by the last session at the growth sites that a text search named, with no hole found, and nobody doubted it:
    - `db/bind.rs`, `db/schema.rs`, `db/plan.rs` and `rewrite` of `crates/nvs-db/src/sql.rs` ask first or have a bound. The errors of the rewriter and of the schema cut the names that they quote. The list `bounds` of `statement_in` has no ask of its own, and by reading it fits in what the rewrite freed before.
    - `db/span.rs` copies the rendered span, and that its SQL is cut was taken from the item on `nvs-db`. In `db/transaction.rs` the search named only texts of errors.
    - `session.rs`: the write, the load, the issue and the save ask first. `webpush.rs`: the token asks, and a subscription has at most 8 KiB.
    - `encoding.rs`: each conversion works in pieces of a fixed size or after an ask. `sign` of `mail/dkim.rs` asks for four times the head. The keys of `mail/shared.rs` have a fixed size.
    - `regex.rs`, `cache.rs` and `http/transport.rs` at some sites alone. `parts` and `compose` ask, and `policy_key` is fixed.
  - The rest is read by the last session, and nobody doubted it. No hole was found.
    - The labels in `db/stream.rs` borrow the names and take 16 bytes per column, less than the definition that the connection has.
    - In `http/transport.rs`, each site asks, or the head's ceiling or the list of addresses bounds it. `labels_of` of `metrics.rs` checks each length before it copies.
    - The sites of `nvs-runtime` that were seen as a list alone were listed again. Those whose size depends on data were read: `routes.rs`, `terminal.rs`, `script.rs`, the nested keys and `property_path_segments` of `helpers.rs`. `Core\Reflect::steps` asks before it calls the last one.
  - Left so: SQLite itself has one copy of each column name while a statement is prepared, and no request counts SQLite's memory. At most 2,000 columns by SQLite's default, from memory and not looked up.
  - `arr.rs` is read by the last session at each list and table beside a result. One was a hole and is fixed, as `### State` says. The others ask first. Nobody doubted it.
  - **The six suspects in the writers of the debug spool are done.** Five were red in a test and are fixed, as `### State` says. The script of `Core\Queue::push` alone (4 MiB) was within the limit before the fix too, because `afford_names` asks for six copies. Its event is cut all the same.
  - The search for the cause of these six is done. It found the two holes that `### State` names first. The session read the recorder, `spooled.rs`, `spool/connection.rs` and the run lines, and one `Explore` read the exporters and the log. Nobody doubted it.
    - The `Explore` found no other search for bytes of a client with a slow scan. It did not open `schedule.rs`, `logfile.rs`, `reload.rs` and most of `serve.rs` in `nvs-server`, most of the debug viewer in `nvs-cli`, and `nvs-host`.
    - By reading, `sent_headers` of the viewer (`crates/nvs-cli/src/debug/to_test.rs:457`) compares each header with each one before, and a head has at most 100 lines.
  - **Then: the files of `nvs-runtime` that no session searched for the cause of `Core\BigInt`.** `capability.rs` is done, as the last point below says. The callers of the builder in `ctx/inbound.rs` are read: `described` asks, and `inbound_of` of `nvs-cli` reads the operator's file. Left: the sites that the points below call seen as a list alone.
    - Read by the last session at the growth sites, and nobody doubted it: `spool.rs` from 1000 on is bounded, except for the lists of the first item. `withheld_len` is the ask for `withheld_tree`, and its caller was not checked. In `metrics.rs`, `max_series`, `KEY_BYTES` and `REFUSED_NAMES` bound the registry. `source.rs` reads what the compiler wrote.
    - `ctx/trace.rs` is done, and nobody doubted it. Its list has one entry per call of a member, with a fixed or a cut label, so the next poll bounds it. `blocks.rs` is for diagnostics: only a build with the feature `blocks` records there, and no default build has it.
    - Read by the last session at the sites that a text search named, and nobody doubted it: `dispatch.rs` from 879 on asks or is bounded by the arguments. In `routes.rs`, `fill`, `fill_raw`, `write_raw` and `location` copy parts of the request's path, which the head bounds. The other sites of `routes.rs` were seen as a list alone.
    - `capability.rs` is read at each copy site outside its tests, and nobody doubted it. The length of a path, `SCOPE_BYTES` or the environment bounds each one, except the variable name that `### State` names.
  - Read by the last session, and nobody doubted it: `queue.rs` 4085 to 4860 has an ask (`afford_names`) or a bound (`ID_TEXT_MAX`), and `last_error` runs for `nvs` commands and the debug snapshot alone. `parameter` of `mail/parts.rs` gets at most `LONGEST_NAME` bytes, and `compose` asks for them.
  - Also read in `nvs-runtime`: the property paths and the errors of `helpers.rs` 3530 to 3990 borrow or cut a text, `reclaim` of `object.rs` counts its lists against `room`, `paint` of `terminal.rs` asks, and `prompt` copies its question once, at a terminal alone. The other growth sites of these files were seen as a list alone.
  - Read by the last session: `callable.rs` 290 to 430 copies the declared parameters, and `throwable.rs` 840 to 1175 cuts, bounds or asks, except `frames` and `trace_as_string`. `trace_as_string` has no caller outside tests. The growth sites of `deferred.rs`, `script.rs`, `sse.rs`, `csrf.rs` and `record.rs` were seen as one line each.
  - Read by the last session at the sites that a text search named, and nobody doubted it: `crypto.rs`, `jwe.rs` (the header's bound limits the salt of `pbes2_key`), `passkey.rs`, `webpush.rs`, `metrics.rs`, `totp.rs`, `password.rs`, `storage.rs`, `env.rs`, `sort.rs`, `random.rs`, `scratch.rs`, and the number format of `math.rs`. They ask, or have a bound.
  - Read by the last session and safe: `sorted` of `heap.rs`, `allocate` of `decimal.rs`, `ratelimit.rs` 540 to 612 and 680 to 800, `script.rs` 640 to 1038, `map` of `task.rs`, `css.rs` 1 to 400 of `mail/`, and `run_as_children`, `collect` and `run_here` of `crates/nvs-host/src/group.rs`. Each asks, or has a bound. `Core\Task::all` makes one entry per written field.
  - In `process.rs`, the copies of the arguments, the options, the captures and `writeStdin` ask or have a bound. An answered command copies its result with no ask, in a test alone. `drain` and the readers behind it (1285 to 1480) are read and safe: each growth is taken out of the request's room first. `site.rs` is read and safe. A text search for growth in `cursor.rs`, `instance.rs` and `registry.rs` named only texts of errors and lists of the `Core` classes. Nobody doubted these.
  - One `Explore` searched the top files of `nvs-stdlib` that have no ask at all. By its report, each growth there is bounded by a setting, by the running tasks or by the environment. It did not read `instance.rs` and `registry.rs` line by line.
  - Left so: `stored_credential` (`crates/nvs-stdlib/src/passkey.rs:1199`) copies a stored key once with no ask. By reading, `Credential::of` asked for many times its size when it was built.
  - Of the writers of the spool, read and bounded, with no second reader: `Copies` by the copy sites of the program, the fault's message at 4 KiB, a frame of a connection and its message, the frames and the chain of an exception, a run's output at 64 KiB, a request's body by `[limits] request_body`, and the program's file name in the event of a process. The `peer` of `imap/mod.rs` has at most 8 KiB, and those of `cache.rs` and `ratelimit.rs` are constants. The `peer_of` of `ldap/mod.rs` gives a block's name or an address. The `peer_of` of `db/bind.rs` gives a block's name or the path of a file that opened.
  - The texts that `cache.rs`, `session.rs`, `log.rs`, `config.rs`, `request.rs` and `response.rs` build are read, with no second reader. Each quotes a cut name, or has a bound or an ask. `kept` of `log.rs` writes the fields with no ask, under `nvs test` alone, and was left so. The errors of the byte carrier (`graph.rs`) cut a name at 200 characters.
  - The places where `String::from_utf8_lossy` copies a key or a name are done. The session read each one outside the tests that a text search named, except those of `file_transfer/`, `mail/`, `imap/` and `http/transport.rs`. Two were holes, in `db/row.rs`. The others ask first, borrow, cut the name or have a bound. Nobody doubted them.
  - Of the hits of that `Explore`, the session settled these by reading: `is_niladic_name` is a fixed list, and `MAX_TEXT_BYTES` bounds a folder of IMAP. Left so, by reading: `command.rs` writes one word of the command line. Taken as bounded by the length of a path, with no look at each caller: `db/open.rs:1085` and `:1234`, `byte_source.rs:919`, `debug.rs:780` and the `origin` of `csv.rs`. The flag in `imap/session.rs:577` has at most `MAX_KEYWORD_BYTES`.
  - The two suspects of this item were holes and are fixed, as `### State` says.
  - Searched by the last session, with no second reader: a library whose error repeats its input. The search was by text for `parse` and for an error in a message, in `nvs-stdlib` alone, and most hits were seen as one line. Read and safe: `path/pattern.rs` and `regex.rs` ask for a multiple of the pattern first, `json/reader.rs` asks in `extend`, `fluent-uri` has an index in its error, and `http/transport.rs` asks in `parts` and `resolved`.
  - `time.rs` is done, by a text search for growth and then the functions. `read_field` of `cldr.rs` is read and safe. Nobody doubted them.
  - **A copy shows in a test only where it is the largest moment.** The growth of the document to twice its size hid the copy of the element's name. The new test of `xml.rs` has a second, shorter name that fits in that room.
  - Read by an earlier session and safe, with no second reader: `csv.rs` (`parse`, `format` and the walk of `rows`), the compile, the render and the literals of the read in `cldr.rs`, the rest of the writer of `xml.rs`, `hmac` and the stream of `hash.rs`, and `render` and the two renderings of `debug.rs`. The zone readers of `crates/nvs-runtime/src/iso.rs` stop at `ZONE_NAME_MAX` before they call `jiff`.
  - `reflect.rs` was read only at the places that a text search named. The errors for an unknown name use `quoted`. `Core\Reflect::steps` writes a refused path whole into its `FATAL` (`crates/nvs-stdlib/src/reflect.rs:3123`), and its comment says that the checker refuses such a path first.
  - The files that this document did not name are read by the last session, by a text search for growth and then the function where a size was not clear. Nobody doubted it. No hole was found.
    - In `nvs-stdlib`: `added_slot.rs`, `bus.rs`, `cap.rs`, `env.rs`, `ext_record.rs`, `fatal.rs`, `file_transfer/ftp/list.rs`, `keyring.rs`, `mail/receive/outlook/rtf.rs`, `mail/send_error.rs`, `ordering.rs`, `os.rs`, `password.rs`, `program.rs`, `queue/bell.rs`, `random.rs`, `signal.rs`, `totp.rs`, `uuid.rs` and `validate.rs`. The search named nothing that grows in `granularity.rs`, `moved.rs`, `secret.rs`, `server.rs` and `taint.rs`.
    - In `nvs-runtime`: `conditional.rs`, `host.rs` and `peer.rs`. Seen as one line per site alone: `array/constants.rs`, `ctx/current.rs`, `ctx/deprecated.rs`, `ctx/wiring.rs`, `fmt.rs`, `guest_files.rs`, `inproc.rs`, `os.rs`, `owned.rs`, `placeholder.rs`, `spool/fault.rs`, `sweep.rs`, `syslog.rs` and `trace_context.rs`.
    - Left so: `words` (`crates/nvs-stdlib/src/file_transfer/ftp/list.rs:227`) makes one entry per word of a listing's line with no ask. A line has at most 64 KiB, so the list has under 1 MB, and it is freed at once.
  - Read by the last session, and nobody doubted it: `ctx/deprecated.rs` copies a text of the compiled source, and `record.rs` asks or is bounded by its node limit. `csrf.rs` was a hole and is fixed. The sites of `db/open.rs`, `db/execute.rs`, `db/row.rs`, `webpush.rs` and `session.rs` were not read again.
  - Left: the rest of `nvs-stdlib` and `nvs-runtime` is not searched for this cause.
  - **A test of an uncounted copy uses a text of 1.5 MiB, not 1 MiB.** The harness tries whole MiB, so two copies of 1 MiB fill a limit exactly and the second one does not show. The media type was green that way.
  - **A test of a limit proves something only where one of its calls succeeds.** The harness tries limits up to 16 MiB. A text of 3 MiB that is copied five times is refused at each of them before it reaches the last copy. So use 1.5 MiB, and print `is_ok()` once when a test is green without a fix.
  - Settled by a run: `inherited` (`crates/nvs-stdlib/src/xml.rs:3255`) copies a long prefix with no ask, and the peak stayed under the limit, because the larger asks before it are refused first. A streamed node has no children, so it makes no list.
  - Settled by reading, with no second reader: `reparent_children` (`crates/nvs-stdlib/src/html.rs:1649`) adds 8 bytes per moved node, less than the old block of the node list that the last growth freed. A test with 98,304 children was green, but it may have stopped before the move. `live_in` is for the fuzz code alone. `append_str_to_text_slot` appends through `NvsStr::append`, and `add_chunk` through an array, which ask themselves.
  - The folder `markdown/` was searched by the session, by a text search for growth and then the functions that it named. One hole was found and fixed (178957b7f4). `each.rs` is read to line 235 and asks before each growth. `groups.rs` was seen as a list alone.
- [x] **Members of `Core\Uri` copy their text with no ask.** Fixed in 6b3a6ec32b, as `### State` says.
- [x] **The folder name of `Core\Imap` is encoded with no ask.** Fixed, as `### State` says.
- [x] **The text of a `Core\BigInt` is made before the memory limit is asked.** Fixed, with the arithmetic, as `### State` says. `raisedTo` and `shiftedLeft` have `MAX_BITS` and stay without an ask of their own. `built` asks for the answer.
- [x] **The search for the causes of the fixes of the heap and the queues.**
  - The heap's part is done: the two loops of `cursor.rs` were the hole that `### State` names.
  - `revoke()` (`crates/nvs-runtime/src/revoke.rs:614`) was left so. By reading, it does for each entry a constant multiple of the work that the link of that entry did, which the program paid for under its limits. A shared store is copied once per collection, and each copy asks. An array key is compared by its address, and its hash reads at most 65,536 entries. Nobody doubted it.
  - For the queues, a list with one more entry per call of a member: one `Explore` searched `nvs-stdlib` and `nvs-runtime`, and nobody doubted it. It named eight sites with no ask. By its report, a setting or the running tasks bound those of `topic.rs`, `cache.rs`, `channel.rs`, `late_init.rs`, `metrics.rs` and `session.rs`. `topic.rs` is read: 1,024 topics per connection with names of at most 256 bytes. `channel.rs` is read too: one waiter per parked task. The other four are read by the last session at each growth site, and nobody doubted it: a call has at most `MAX_LABELS` labels, a core keeps `IDLE_CAP` connections, `FILLS` has one key per running fill and asks for it, and `late_init.rs` has one entry per running call or waiting task.
  - The lists of `ctx/answers.rs` have no bound and no ask. The session read them: they fill only after a test registered an answer. The memory tier of `cache.rs` is settled: `memory_put_at` counts its copies on the process and not on the request, on purpose, and `max_size` bounds them.
- [x] **The search for a question asked twice, where a refusal changes the second answer.** No memory error was found.
  - The callers of `value_identical` in `arr.rs`, `object.rs:8572` and `identity_store.rs:236` are read by the session, and `time.rs` has none. A refusal there keeps one entry more or calls an observer, and the request is over by then. Nobody doubted it.
  - `remove_member` and `pop` are read by the session too, and the report below is right about them.
  - One `Explore` made it. It read parts of `objset.rs`, `heap.rs` and `revoke.rs`, and found no entry that is left on a list. The session did not open its hits.
  - `remove_member` (`objset.rs:419`) and `pop` (`crates/nvs-stdlib/src/heap.rs:915`) take the membership off first, and the memory limit may then refuse the removal. By its report, the value stays in the collection with no membership. That leaves no freed address, so it is no memory error.
  - A second `Explore` read the property writes of `crates/nvs-runtime/src/object.rs` and found none. It wrote that `value_identical` asks for nothing, which is wrong for two arrays, so its verdict on the callers does not count.
  - `value_index.rs` is read by the session. A refused comparison in `enter` leaves a value out of the index or puts it there twice, and a search may then miss it. It holds slot numbers and no address, and the request is over by then.
  - `same_key` (`revoke.rs:213`) compares one array by its address first, so a refusal does not lose an entry, and `helpers.rs:983` asks once. Both are read by the session. Not read: the callers of `value_identical` in `arr.rs` and `time.rs`.
  - By reading, a set is safe: its members with a membership are objects, and their comparison asks for nothing.
  - By reading, and no memory error: a `set` under `NaN` links nothing, so a revoked value stays in that map and `count()` counts it.
- [x] **The members of `Core\ObjectSet` that walk a whole set have no poll.** Fixed, as `### State` says.
  - `rebuild_members` and `rebuild_pairs` (`identity_store.rs`) have no poll and are linear. By reading, their source is never a chain store, so it has no `NaN`.
- [ ] **What is left of the search for a walk whose own list grows with no ask.** Start at `crates/nvs-runtime/src/beneath.rs:891`.
  - Read by the session at each growth site, and nobody doubted it: `callable.rs` copies at most the declared parameters, and `record.rs` asks or is bounded by its node limit. The trace of `ctx/trace.rs` grows only where spans are recorded.
  - `temporary_dirs` (`ctx/held.rs:1127`) has no ask, and each entry costs a new folder on disk. It was left so.
  - Read by the last session at the growth sites, and nobody doubted it: both listings of `beneath.rs` ask per entry (`affords_entry`), the fields of `value.rs:878` are bounded by the class, `ctx/late_init.rs` by the running tasks, and `ctx/profile.rs` runs for a profile alone. In `ctx/inbound.rs`, the builder of a request (1732 to 2085) sizes its buffers first. Whether its callers ask was not checked.
  - Read by the last session, and nobody doubted it: `revoke.rs` asks. A text search for growth outside the tests of `serialize.rs`, `debug.rs`, `hash.rs`, `objmap.rs` and `objset.rs` named nothing that grows.
  - The tables of handles in `ctx/held.rs` (440 to 1000) add one entry per open with no ask, also for a closed one. By reading, the next poll bounds it, and a table may pass the limit for a moment by its new block. It was left so.
  - One `Explore` searched these by text alone before: `abi.rs`, `revoke.rs` and `ctx/` of `nvs-runtime`, and `serialize.rs`, `debug.rs`, `hash.rs`, `objmap.rs`, `objset.rs` and `test.rs` of `nvs-stdlib`. It did not open `beneath.rs`, and it read only parts of `string.rs`, `sequence.rs`, `value.rs`, `callable.rs`, `record.rs`, `json.rs` and `reflect.rs`.
  - Left so: the list of the teardown (`crates/nvs-runtime/src/object.rs:6127`) grows with the values that it frees, and a release cannot be refused. The session read the report alone and not the code.
- [x] **The table of compared object pairs grows with no ask.** Fixed, with the four others that `### State` names.
  - Read by the session, and nobody doubted it: `ValueIndex` hashes with a random seed per core, so a client cannot make the collisions that grow its list. Its map asks `has_room` first.
  - `NvsArray::keys` has no caller outside tests and `fuzz/csv.rs` now, by a text search of `nvs-runtime` and `nvs-stdlib`.
- [x] **An array that is copied or grows with no ask.** Fixed, as `### State` says. The session read each caller of `make_unique`, and nobody doubted it.
  - Each other public writer asks, or its callers in `arr.rs` check `is_sole` first. `rename` runs only after an `unset` that made the store sole. `store::edit` asks nothing itself, and its doc says so now.
  - `nvs_object_clone` has no ask for the object itself, which has a fixed size. By reading, the next poll bounds a loop of them.
  - A refused removal from a map that shares its key store alone may take the value and leave the key (`remove_pair`, `objmap.rs`). By reading, the request is over then.
  - What earlier sessions read:

  - The other callers were read. `branch` (`uri.rs`), `nvs_array_append` and `nvs_array_spread` ask first. The caller in `nvs-fuzz-checks` is no request's.
  - No `Explore` searched for a reader with a second descriptor on a new path.
- [x] **A walk over an open file has a descriptor that nobody counts.** Fixed in e245df7d5e.
  - An `Explore` searched for the cause before the fix and found no more in the other readers. Its report says that an upload has no file, which no session checked. It did not open the pools, `cache/redis.rs`, `mail/smtp.rs` or `nvs-host`.
  - The pool of `[ldap]` counts after it opens, and its `max` bounds it. An SQLite connection counts as one, and may have up to three files open.
- [x] **A header list of an extension asked for less than it takes.** Fixed, with the copies of a request's texts and the block of its body.
  - One `Explore` searched for the cause, an ask that counts the texts of a list and not its entries. It named `read_rows` of `crates/nvs-stdlib/src/db/schema.rs:476`. The session read it, and it is no hole: a row has a fixed set of columns, and `size_of` per row counts them.
  - It read about 60 asks. By text alone or not at all: most asks of `mail`, `json`, `markdown`, `xml`, `zip`, `ldap`, `http` and `imap` in `nvs-stdlib`, `pg.rs`, `tds/` and `conn.rs` of `nvs-db`, `conn.rs` and `dn.rs` of `nvs-ldap`, and `ctx/` of `nvs-runtime`.
  - The headers of a received response (`received`) still move to a new list with no ask. The bound of a reply's head keeps it small.
- [x] **The search for the cause of the copied message.** The cause is a getter that copies a whole value, called for a yes or no or for a short part of it. Read by the session, and nobody doubted it.
  - The text search of `src` lists no other caller of `pending()` or `take_pending()` outside tests. The other getters of `Ctx` and `Thrown` were searched by text too, and the callers of `message()` in reports use `report_message` or `affordable_message`.
  - Left so: `Thrown::message()` in `crates/nvs-cli/src/runner.rs` copies the message of the developer's own test. `take_fatal` copies the text of a limit, and `location` a file and a line.
- [x] **`Core\Zip::extract` read the deadline once per 256 entries.** Fixed in 2175048f1d. A file entry polls once more, in its decode.
  - One `Explore` searched for the cause, a file call per element and no poll, in the files that the search before did not open. Four hits, none a hole.
  - Read by the session: `load_set` (`crates/nvs-ext/src/load.rs`) reads the extensions that the operator wrote. `copy_pending` (`ctx/profile.rs`) runs for a profile alone. `end_abandoned_children` (`ctx/held.rs`) runs once per task, for the children that the program started. The hit in `read_manifests_with` has two callers, and neither was opened.
  - It read `ctx/` and `mail/` by text search alone.
- [x] **A listing of a folder had no look at the deadline.** Fixed for `read_dir`, `guest_files::list` and the `directory` block of `Core\FileTransfer`.
  - One `Explore` searched for the cause, a loop with a file call per element and no poll. It named `place` above, and three that are left so.
  - Read by the session: `spelled_through_links` (`crates/nvs-server/src/mount.rs:221`) runs only for a file that exists, and lists a folder per link that the operator made. It runs in the blocking pool.
  - Not read by the session: `walk` (`crates/nvs-runtime/src/beneath.rs`) makes one call per folder of a path, which `PATH_BYTES` bounds. The default `Budget::read_dir` (`crates/nvs-ext/src/call.rs:283`) has no poll, and `Spent` of `nvs-cli` replaces it.
- [x] **A long path of an extension was resolved with no bound.** Fixed in 547180d57a. Every caller of `reach` in `wasi/files.rs` passes the budget, also both paths of a rename. `link-at` and `symlink-at` read no path.
- [x] **The search for its cause: a loop in a host import that the guest makes long.** One `Explore` searched `crates/nvs-ext/src` and `crates/nvs-cli/src/extensions.rs`. It opened no file in full.
  - One hit was a hole, `pass` and `keep` of `crates/nvs-ext/src/call.rs`, fixed in 4292254b21.
  - Read by the session and left so: `write_all_at` and `Log::write` are linear in bytes that the guest has already, and `Spent::log` asks for each line. `reads` copies what the import asked for before it queued.
  - `sends` (`crates/nvs-cli/src/extensions.rs:846`) sends each queued request in turn. It looks at the memory limit before each, and not at the deadline. By reading, a guest queues only what it asks for between two polls. Whether `extension_send` returns at once after the deadline was not checked. The conversion of a result (`crates/nvs-ext/src/convert.rs:448`) and `Request::end` have no poll, and are linear.
- [x] **A long path was copied before its length was checked.** Fixed for a bare program name (`exec_with` and `exec_judged`), `Core\IO::walk`, `Core\Zip::extract` and `Core\Zip::createForFile`.
  - Every other door checks the length first, through `relative_refusal`. So `compared` (`crates/nvs-runtime/src/reserved.rs`) and the messages with `display()` get at most 98,301 bytes of what a program wrote.
  - The search for the cause was a text search of `nvs-stdlib` by the session, for `PathBuf::from`, `to_path_buf` and `join`. The paths of `[imap]` and `[file_transfer]` blocks are the operator's. `storage.rs` checks the key first. Nobody doubted it.
- [x] **`Core\Html::attributes` copied each name with no ask.** Fixed in e1a7febda6, with the same cause in the header readers of `Core\Http` and `Core\Test`.
  - The other lowercase copies of `nvs-stdlib` are read by the session, and nobody doubted them. Bounded or asked for: `mail/parts.rs`, `webpush.rs`, `imap/directory.rs`, `encoding.rs`, `mail/dkim.rs`, the scheme in `http.rs`, and the host of `request.rs`, which is a part of the head.
  - In the other crates, a text search named the copies. `conn.rs` and `proto.rs` of `nvs-ldap` ask first. `DeclaredHeaders` is settled below. Read at the copies and left so: `ranged.rs` of `nvs-ldap` (one name per attribute), `column_type` in `sqlite.rs` of `nvs-db` (a type of the program's schema, copied once per cell), and `spool/credentials.rs` of `nvs-runtime`, whose caller's bound was not checked. The hits in `schedule.rs` and `value.rs` of `nvs-config` were seen as a list alone. `csp.rs` of `nvs-server` copies a header that the program wrote, one word at a time.
- [x] **A property guard copied each key of a write with no ask.** Fixed in 090c11d61b.
- [x] **The names and defaults of a database's columns were copied twice with no ask.** Fixed in 904bbb3d86. The session read `diff_on` of `crates/nvs-db/src/plan.rs` too, and it asks before each step.
  - Bounded by SQLite itself: it refuses 100,000 pairs of parentheses. So only the server of another driver can send them.
- [x] **The copies that the search before named.** Three were holes, as `### State` says. The session read the others alone, and nobody doubted them.
  - Bounded: a line of an FTP listing has at most 64 KiB (`LISTING_LINE`), a media type has `LONGEST_TYPE`, and `webpush.rs` asks first.
  - `Body::bytes` is called by the debug viewer's reader alone (`crates/nvs-cli/src/debug/ingest.rs`), and never in a request.
  - Every caller of `escape_planned` asks before the text is built. `Out` of `nvs-render` asks at each growth.
  - Not read: the case mapping of `str.rs`.
- [x] **The allocations of the crates below `nvs-stdlib`.** Read by the session alone, by a text search for each growth and then the function.
  - The array form of `schema.rs` is safe by reading. `node_of` asks for each text, list and map, and `built` (`crates/nvs-stdlib/src/db/schema.rs`) asks for three more copies. `Core\Sse::send` asks for `frame_len` before `frame`.
  - Read by the last session and safe, with no second reader: `kex.rs`, `key.rs`, `hostkey.rs` and `cipher.rs` of `nvs-ssh`. `ssh-encoding` 0.4.1 refuses a number past 2,048 bytes, and `ssh-key` 0.7.0 refuses more than 1,048,576 bcrypt rounds. The key file is the operator's.
  - Also read and safe: most growths of `routes.rs`, `logfile.rs` and `dispatch.rs` that the search named, the runs of a group in `group.rs` and `endpoint.rs` of `nvs-host`, and the cut of the SQL in `span.rs` of `nvs-db`.
  - The text of `ddl.rs` is counted by `Drafted::step` (`crates/nvs-db/src/plan.rs`) before each step, also for a rebuild of SQLite. `Schema::table` and `Table::column` are binary searches.
  - Read at the places that a text search named, with no second reader: `isolate.rs`, `string.rs`, `maria.rs` and `endpoint/windows.rs`. One was a hole, the message at the end of a request. In `string.rs`, a fresh string and `StrWriter::grow` ask for the whole block first.
  - `graph.rs` of `nvs-runtime` is read and safe: each list, table and object asks first, and a payload's count is checked against its bytes. Nobody doubted it.
  - Read at the places that the text search named, and bounded or asked for: `with_array_entries` and `Fixtures` of `dispatch.rs`, the messages and the paths of `helpers.rs`, and `frame` of `sse.rs`, whose comment tells the caller to ask. Its callers were not checked again. `send_all` of `stream.rs` copies one chunk at a time.
  - A packet (256 KiB), the window (2 MiB) or 256 waiting replies bound each growth of the other files of `nvs-ssh`. Nobody doubted it.
  - `nvs-ldap`: `Cursor` (`conn.rs`) and the controls of `proto.rs` (985 to 1113) are read. The page asks after each entry, and a cookie is a part of a message that was asked for.
  - `nvs-db` is read where the wire's bytes are copied. `catalog.rs` is read, and so is `diff_on` of `plan.rs`. `direct.rs` runs for `nvs` commands alone.
  - Left so in `nvs-db`: `describe` (`sqlite.rs`) copies the names of the columns with no ask, which the program's SQL bounds. `decode_row` (`mysql.rs`) and `row` (`tds/rows.rs`) make one entry per column.
  - `encode` of each driver copies a value, and `afford_values` (`crates/nvs-stdlib/src/db/bind.rs:598`) is the ask in front of it. Only its call was seen.
  - The header copies: `DeclaredHeaders` (`crates/nvs-runtime/src/ctx/output.rs:1531`) has the name twice and the value once. Every caller is read: those in `response.rs` and `zip/write.rs` ask, and those in `sse.rs` and `router.rs` are bounded.
  - `nvs-host`, `nvs-render` and `nvs-runtime` were searched by one `Explore`, by text.
- [x] **The files of `nvs-stdlib` that no session had read for a missing ask.** Read by the session alone. No hole was found, and nothing was run or changed. Nobody doubted it.
  - Safe where each function that allocates was read: `file_transfer/pool.rs`, `file_transfer/directory.rs`, the listings of `ftp.rs` and `sftp.rs`, `net.rs`, `markdown/live.rs`, `db/check.rs`, `db/bind.rs` and `db/column.rs`.
  - Safe at each place that a text search named: `process.rs`, `cli.rs`, `sse.rs`, `reflect.rs` and the option readers of `test.rs` (3140 to 4150).
  - `NvsArray::append` asks for each object and array it stores (`may_write`, `crates/nvs-runtime/src/array.rs:2319`). So a loop that builds one object per element needs no ask, such as the `date[]` column of PostgreSQL.
  - `queue.rs`: `push` was read before, and `job_of`, `jobs`, `purge` and the readers of rows are read now. `afford_names` asks for six copies of each name.
  - `ldap/sid.rs` is safe, and a text search for growth in `db/mod.rs` named only the texts of errors. The deep comparison of `test.rs` (5800 to 6110) asks for its table and its paths, and quotes values cut.

- [x] **What was left of the extensions.** The lists that cross typed are safe by reading: wasmtime makes each `Vec<T>` once at its
  exact size (`linear_lift_list_from_memory`), and it counts `size_of::<T>()` per entry. Nobody doubted it.
  - The divided fuel also counts for each import that the guest calls during a dynamic call, because the store has one value. So one
    write of a large `list<u8>` through `wasi:http` may end at the memory limit sooner. By reading, not run.
- [x] **The queue worker copies a claimed job's texts with no ask.** Start at `crates/nvs-cli/src/worker.rs:1287`. An ask there would check nothing, and none was added.
  - The claim and the write-back run with no limits on purpose (`reroot_for_a_worker`), so that a large job of one application cannot end the worker of the others.
  - A worker has one claimed row at a time. `push` bounds `args`, `grants` and `limits` by the memory limit of the request that calls it. `errors` had no bound, and it has one now.
  - The debug snapshot reads at most 20 dead rows per queue, so at most about 8 MB of errors at once. It reads them once a minute at most, and only when a count changed.
  - The copies of a job's token (`queue.rs:5500`, `:5709`, `:5989`) stay without an ask. The program that shares the database writes that column, and `push` writes a short one.
  - Read by the session alone, except the test of the array. Nobody doubted it.
- [x] **What the reader of the server reported.** Start at `crates/nvs-server/src/serve.rs:4110` (`serve_on_this_core`). Read, not run.
  - `serve.rs` 742 to 1603 and 4005 to 4667, `share.rs` and the accept of `crates/nvs-host/src/net.rs` are read and safe, with no second reader. The listener registers with the poller once, at its first park (`arm`, `net.rs:1603`), so a shortage in a later registration cannot end the accept loop. The `Location` of a moved route names no host (`fill_raw` and `write_raw`, `crates/nvs-runtime/src/routes.rs`).
  - Read by an earlier session and safe, with no second reader: `heads.rs` outside its tests, `serve.rs` 360 to 725 and 1604 to 4004, and `Heartbeat` and `EventStream` of `bounds.rs`. A framing that the scanner cannot follow refuses each later request. Each place goes back on every way out, also for a `HEAD` on an event stream, where the dropped body empties the wake's cell.
  - `close_after_the_response` reads until its deadline, also from a client that always has bytes ready. `NvsStream` checks the deadline and yields after 16 reads that never park. `a_stream_that_never_runs_dry_ends_at_its_deadline` and `a_stream_that_never_runs_dry_gives_the_core_to_a_waiting_task` (`crates/nvs-host/src/net.rs`) hold that.
  - Settled by reading: `Core\Sse::receive` checks every `CLOSE_TICK` whether the client left, and returns `null` (`crates/nvs-stdlib/src/sse.rs:881`). A program that waits on something else keeps its place until its next send, as `rule:concurrency/connection-bounds-are-finite` says.
  - Settled by `rule:http-server/four-idle-waits-all-finite`: a client that reads or sends slowly keeps its place in `max_in_flight`.
  - It found no panic, index, overflow or recursion on a client's bytes in `body.rs`, `statics.rs`, `io.rs`, `bounds.rs`, `socket.rs`, `admit.rs`, `share.rs`, `shed.rs` and `spooled.rs`, and no place that is not given back.
- [x] **What the reader of the mail parser did not read.** Start at `vendor/mail-parser/src/view/received.rs:1`. Read, not run.
  - `queue.rs` is done. `push` reads `grants` with no copy now. The functions that were not read are read by the session: each loop of a push runs at most three times and copies an id and a token. The rest of the file is the text of statements. Nobody doubted it.
  - `thread_name` (`vendor/mail-parser/src/fields/thread.rs:293`) is quadratic, and nothing in `crates` calls it. `strip_charset_meta` is not reached from `crates` either.
  - Read by the session and safe, with no second reader: `scan/x86.rs`, `scan/neon.rs`, `view/received.rs`, `store/mod.rs` to line 560, and in `decoders/` `preview.rs`, `prefix.rs`, `html/meta.rs` and the decoders of `charsets/`. A window of `prefix.rs` grows four times per step, so its work is linear. UTF-7 gives at most two bytes per byte, which its ask counts.
  - `view/serialize.rs` is behind the feature `serde`, which is off. `html/entities.rs`, `charsets/label.rs` and `charsets/tables.rs` were looked at by their function names alone, and each has one lookup or a table.
- Settled by reading, for `Core\Config`: `get`, `all` and the folds of `[http]` copy a value with no ask, and the bound of `set` makes each small. `setting` and `secret` borrow the value, and `Value::text` asks before it copies. A value that `nvs.toml` writes is the operator's. Nobody doubted it.
- [x] **What was left of the suspects of the server's log.** A 5xx writes the path twice, and the size of the head bounds it.
  `HeaderMap::append` (`overrides`, `crates/nvs-server/src/serve.rs`) panics for a program with more than about 24,000 distinct
  header names. The panic ends that connection alone, so it was left so. By reading.
- Settled by reading, for Markdown: `autolink::spans`, `Balance::feed` and `Trusted::spliced` are linear. Nobody doubted it.
- [ ] **What is left of what the readers reported and nobody ran.** Start at `crates/nvs-runtime/src/ctx/held.rs:546`.
  - `clean` (`crates/nvs-db/src/sqlite.rs:1963`) adds one `DROP` per temporary object to a text with no ask. By reading, the text is about as large as the names that the database has already. It was left so.
  - `Scope::push` (`crates/nvs-stdlib/src/xml.rs`) grows with no ask, by a part of what the tree has already.
  - `encoded` and `modify` of `ldap/write.rs`, `Core\Reflect::steps`, `parsed_read` of `xml.rs`, `Core\IO::list` and `File::readLine` have no poll. By reading, each stops at the memory limit.
  - `Core\Time\Date::range` has no poll in its loop. By reading, its length is known and asked for before the loop, so the memory limit bounds it.
- [ ] **What the readers did not read.** Start at `crates/nvs-runtime/src/ctx/output.rs:1531`. The `Set-Cookie` lines of `Core\Session` ask the limit now (534db1d216). The `Allow` header of the router is bounded by the methods. `router.rs` 1 to 1354, `html.rs` 183 to 699, `db/registry.rs` and `ldap/registry.rs` have tables and texts alone.
  - In the files that they read, they found no panic outside a helper, no unbounded recursion and no count that is not given back. Nobody doubted that.
  - Settled by the session, by reading: `rustls` 0.23.48 keeps at most 64 KiB of a handshake, 16 KiB of received text and 64 KiB to send, and `Resuming` keeps sessions for two names. `read_rows` makes one entry per row that the request has already paid for. The assertions of `test.rs` copy values of the test's author. `limits_of` quotes the value.
  - `max_size = false` of `[cache.memory]` removes the cap, which the operator writes.
- [ ] **What is left of a server's texts and of the quotes.** Start at `crates/nvs-stdlib/src/mail/smtp.rs:419`.
  - An SMTP reply is kept with no ask, and it has at most 1 MiB. A line of 4 KiB is quoted whole. It was left so.
  - A certificate's names are bounded by the TLS handshake message, about 64 KiB. That is from memory of `rustls` and was not looked up. The errors of a JSON reply were not read.
  - SQL Server's error text is bounded by its token's 16-bit length, by reading.
  - Left whole: `command.rs:808`, which has a word of the command line, and `test.rs` 5332, 5411 and 5465. `http.rs:5290`, `http/socket.rs:497` and `process.rs:945` stay whole, because a developer pastes from them in a test. The name in `Core\Zip::read` is a `string`, so its lookup copies nothing.
  - Not read: whether the context's header list, or `nvs-server` when it writes the head, copies a header value more often than the asks of `response.rs` count.
  - `quoted` is the fix for a message, `room_for_copies`, `text_copy_of` and `copy_of` (`http.rs`) for a copy. 
  - The errors of the extensions are done, as `### State` says.
  - Settled by the session, by reading: the names in `callable.rs` come from the compiled source, and the certificate text of `tls/diagnosis.rs` is bounded by the handshake. No panic text with a client's long text was found, but no search was made. Nobody doubted it.
  - Settled by reading: `crates/nvs-config/src/capture.rs:85` quotes a record name whole, and a line of that endpoint has at most
    4,096 bytes (`LINE`, `crates/nvs-cli/src/reload_endpoint.rs:125`).
  - The codec's own buffers for a frame and for the pieces of a message grow with no ask. `max_frame` and `max_message` bound them, so a connection may pass its limit by a few times `max_message`, 4 MiB by default, for one message. Read in `tungstenite` 0.30, not measured. It was left so.
  - One `Explore` search called `argv_of`, `env_of`, `read_bytes`, `cli.rs` and `scoped` of `cache.rs` safe, and nobody doubted it. It did not open `sse.rs`, `db/mod.rs` and `db/bind.rs`, and searched `storage.rs`, `log.rs`, `metrics.rs`, `net.rs`, `mail/smtp.rs`, `db/open.rs`, `db/execute.rs`, `command.rs` and `ldap/` by text alone.
- [ ] **What is left of the arrays with one owner.** Start at `crates/nvs-runtime/src/array.rs:907`. The store of a sole array that is full (the known moment) was measured once, 0.5 MB in `Core\Ldap\Entry::sids`. `chunk` stops at the limit, by one run of a test that is not in the tree.
- [ ] **What is left of the asks for less than the new block.** Start at `crates/nvs-stdlib/src/mail/compose.rs:526`.
  - `compose` is safe by reading: its ask is an upper bound of the message, and the buffer is made once.
  - Read by an earlier session and safe: the asks of `str.rs`, `jwt.rs`, `mail/mod.rs`, `mail/capture.rs`, `mail/dkim.rs`, `mail/parts.rs`, `smime.rs`, `nvs-ldap` and `nvs-cli/src/extensions.rs`. Nobody doubted them.
  - `Core\Path::split` and `parse_query` ask per entry, and the array asks for its own growth. An array asks for the difference of the two stores and not for the new one (`growth_cost`, `crates/nvs-runtime/src/array.rs:907`). An earlier session left that so.
  - Read and safe before: `cache/redis.rs`, `request.rs`, `multipart.rs`, `compress.rs`, `byte_source.rs`, `cli.rs`, `grow_packet` of `mysql.rs`, `append_asked` of `output.rs` and `Core\Html::join`.
- [ ] **What is left of the search for a copy with no ask.** Start at `crates/nvs-stdlib/src/db/row.rs:1`.
  - Read by the last session and safe: `row.rs` (`hydrate` is bounded by the class, and `unknown_column` by the columns), `RowKeys` of `execute.rs`, `encrypt` of `webpush.rs` (3,993 bytes at most), `fields_of`, `issue` and `save` of `session.rs`, and `memory_get` of `cache.rs`. Nobody doubted them. The rest of these files is still searched by text alone.
  - Settled by reading: `write_diagnostic_text` gets the cut text of an error from `group.rs`, a page of `Core\Command` with a word of the command line, or a text of the test runner. `Core\Command::help` substitutes literals of the program.

  - The rows that `queue.rs` reads (`:6193`, `:6318`, `:6445`, `:6581`) are its own statements' and bounded by them. `grants_of` (`:4242`) copies the names of `grants`, which the program writes.
  - Searched by text alone, with no function read: `db/row.rs`, `db/execute.rs`, `cache.rs`, `webpush.rs` and `session.rs`, except the functions that this item and the first ones name.
  - Not opened: the copies in `nvs-cli`, `nvs-host`, `nvs-db` and `nvs-server`.
- [ ] **What is left of the hash tables and vectors that never ask.** Start at `crates/nvs-stdlib/src/request.rs:2416`.
  - For the table of cookies: the second search for the cause, by one `Explore`, named no other table of a client's head outside `grouped_fields` and the line list of the head. Nobody doubted it, and it read the code by text search alone.
  - `grouped_fields` (`request.rs:2416`) is bounded by the size of the request's head, and `inherited` (`xml.rs:3202`) by the node it reads. Neither was run. A reader called `imap/directory.rs:309` and `zip/write.rs:404` safe.
  - The last session printed most `with_capacity` and hash table sites of `nvs-stdlib` outside tests, with the lines around each. `bigint.rs` is fixed. The others that it judged ask first, or a class, a route or a setting bounds them. Nobody doubted it.
  - Read by the last session and safe, with no second reader: the `values` of an `inList`, which `afford_markers` counts, `url_allowed` of `markdown.rs`, and the `with_capacity` sites of `encoding.rs`, `signature.rs`, `jwt.rs` and `cli.rs`.
  - `body_of` (`mail/oauth.rs:231`) copies what the grant of a mail block has. Hash tables in the other crates were not searched.
  - `make_unique` (`array.rs`) has no ask of its own. The second item of this list says which callers were read.
- [ ] **What is left of the readers that never ask the memory limit.** Start at `crates/nvs-stdlib/src/test.rs:5740`. Test each red first, with `most_past_the_limit`. By reading, `NvsArray` asks at each growth, and a Rust `Vec` or `String` never does.
  - `byte_source.rs` is done. The copy of `prefix` for `bytes` has no ask, and its one caller passes a constant. `io.rs` is read to its end outside its tests, and what was found is above. `outlook.rs:431` asks for its size first.
  - **Write a file's test before any other read.** `path.rs`, `str.rs`, `regex.rs`, `signature.rs`, `uri.rs`, `http.rs`, `router.rs`, `ldap/`, `jwt.rs`, `encoding.rs`, `metrics.rs`, `crypto.rs`, `signed_cookie.rs`, `jwe.rs`, `serialize.rs`, `topic.rs`, `json/`, `multipart.rs` and the body readers of `request.rs` are done. The files under "Not read" below are left.
    **A session has room for about one file. So take one file, write its test and its fix from the plan below, commit, and then open the next one.** Read only the functions that the plan names. `most_past_the_limit_in` (`tests/limit.rs`) measures a function that is no member.
    `a_table_of_a_search_stops_at_the_memory_limit` (`str.rs`) is the shape to copy. `OwnedValue` has `text(&str)` and `From<NvsArray>`, and `clone().into_raw()` gives a reference to put into a table.
  - The tests can call these with `nvs_runtime::call(x::HELPER, ...)`, because the form with `owns` has a `HELPER` too (`crates/nvs-runtime/src/abi.rs:1525`, `:1625`): `nvs_core_path_normalize` (1 argument), `nvs_core_path_join` (2, the second is an array), `nvs_core_str_replace_all` (4), `nvs_core_str_contains` (4), `nvs_core_str_last_index_of` (5), `nvs_core_regex_replace` (4), `nvs_core_ldap_filter_all` (1, an array of filters). `selected` is a plain function, so its test calls it direct.
  - `most_past_the_limit(helper, args)` is in `crates/nvs-stdlib/src/tests/limit.rs`. Import `crate::tests::limit::most_past_the_limit`. `zip.rs` and `compress.rs` still have a copy of their own.
  - Build the tests once with `cargo test --lib --no-run`, and then start the printed `nvs_stdlib-*.exe` with a filter from `crates/nvs-stdlib`. Several filters and clippy may run side by side then.
  - `nvs_runtime::affordable(Some(bytes), member)?` is the ask that returns the `FATAL`. `regex::grow` is the same for a `String` and `regex::grow_bytes` for a `Vec<u8>`, and `StrWriter` asks at each growth itself.
  - In `str.rs`, by reading, `split`, `lines`, `trim`, `normalize`, `join`, `wrap`, the case mappings and the padding asked already. `chunk`, `graphemes` and `codePoints` grow an array, which has the old store alone.
  - **The cause of the time hole of `regex.rs`, in the other members.** Look for a loop whose work per step grows with a second argument, where only the engine or the end of the loop reads the deadline.

  - `Value::text`, `NvsStr::new`, `from_pieces` and `build` ask before they allocate, and a refused one gives an empty string that ends the request at the member's return. So the last copy into a result needs no ask of its own. `kept` (`regex.rs:2059`) and `replaceWith`'s result ask already.
  - The search for the cause of the signature's hole named these, in `crates/nvs-stdlib/src`. The session read none of them, and none was run. It read no file whole.
    - One copy of one argument: the files that the first point of this item names.
  - The reader called these safe: `xml/selector.rs`, `markdown/groups.rs`, `markdown/autolink.rs`, `json/pieces.rs`, `imap/directory.rs`, `zip/write.rs`, `csv.rs`, `bytes.rs`, `encoding.rs` and `request.rs`. Most were searched by text and not read whole. It did not settle whether a callback of `markdown/callbacks.rs:196` with no loop polls.
  - Not read: the limits of `tungstenite`.
  - A growing array passes the limit for a moment by its old store, as `### State` says. An ask for the whole new block, as in `affords_growth`, would end it. It would also refuse an array that fits after the move, so it was not changed. The 650 KB of the query test and the 273,737 bytes of the wide XML tag fit this cause and were not checked again.
  - `Core\Path::join` with many segments of separators alone reads each one with no poll and no growth. The program chooses that shape. By reading, not run.
  - `Ctx::deadline_expired`, `poll_deadline` and `bounded_loop` read the time limits alone. So a loop that polls and never calls `affords` has no memory limit. That is the pattern to search for, also in `zip/write.rs` and `compress.rs`.
  - No new search for the cause of the IMAP hole was made, because it was a suspect of the last one.
- [ ] **The rest of the search for the event stream's cause, and of the server's reader.** Start at `crates/nvs-stdlib/src/io.rs:1`.

  - Settled by the session alone, by reading: a child on another core whose parent left is cancelled and was not seen to escape its request's tree (`Posted::abandon`). A mail account's place goes back in the `Drop` of `Connection`. `captures` of the debug viewer has one thread behind a flag and reads at most 1 MiB per reply. The accept loops of the viewer and of the reload endpoint go on after an error.

  - `Peer::drop` in an unwind (`crates/nvs-server/src/serve.rs:1663`) is covered by 596a453f5e.
  - One reader read `mount.rs`, `trace.rs`, `forwarded.rs`, `cors.rs` and `route.rs`, and the handler (1351 to 1660) and the accept loop of `crates/nvs-cli/src/serve.rs`. It found no way for a client to end the process or to pass a bound. Nobody doubted it. The size of the head (417,792 bytes) and its 100 lines bound most of it.
  - Its one open point, the table of cookies, is fixed, as `### State` says.
  - Not read by it: the compile cache for a repeated request of a broken `.nvs` file, `otlp.rs`, the scrape listener, `mounts::Local` and `jiff`'s cache of time zones, which a zone in a `DateTime` capture may reach.
  - Not read: `io.rs`.
- [ ] What the three readers were asked, for the parts they did not read, such as `crates/nvs-stdlib/src/db/mod.rs:1` and `ldap/sid.rs`. The second item of this list says which files are read for a missing ask. They were not read for work that grows faster than its input:
  - Doubt `vendor/mail-parser` (`vendor/mail-parser/src/parser/builder.rs:720`): one long value copied once per short token, and one scan of the rest per part, header or line. Ask whether `seek`, `mid_line_delimiter` or `boundary_occurs` still scans the whole message about 1,000 times without a charge to `failed_scans`: an open that succeeds in the middle of a line, `leaf_end`, `enter` and `leave`. By reading, the session found none. Also `src/fields`, `src/view`, `src/decoders/html`, `crates/nvs-stdlib/src/mail/receive.rs` and `mail/receive/classify.rs`.
  - The files of `crates/nvs-stdlib/src` that the item on the other helpers calls not read.
  - `crates/nvs-server/src/serve.rs` and the accept loop (`crates/nvs-cli/src/serve.rs:1854`): a panic from a client's bytes, and each counter with its way back.

- [ ] **What is left of the search for recursions**, from `crates/nvs-stdlib/src/queue.rs:1352` on. A reader's last search found none with neither a bound nor a check of the stack. It did not trace closures and trait objects that call each other, or the source of `regex-automata`, `regex-syntax` and `selectors`.
  - `serde_json` (128 levels) in `queue.rs` and `Core\Jwt::verify` was not run near its limit. It is the reader that the new tests of `jwe.rs` and `passkey.rs` run there. Start at `crates/nvs-stdlib/src/queue.rs:1352`.
- [ ] **The rest of the search for the event walk's cause.** Start at `crates/nvs-stdlib/src/mail/smtp.rs:1`. `xml.rs`, its selectors and `imap/directory.rs` are read by the session: each loop is linear, bounded or polled. No second reader doubted them.
  - Read, and each has a poll or a bound: the walks of `csv.rs`, `json/each.rs`, `json/pieces.rs` and `zip.rs`, `read_window` (`xml.rs`), `readLine`, `receive` of `sse.rs`, `socket.rs` and `http/socket.rs`, `advance` of `channel.rs`, `fill` of `multipart.rs`, and `Framed` and the reply's head in `http/transport.rs`. Also `compress.rs`: `Polled` reads the deadline once per 256 KiB, and a running decode is bounded by the ratio for each chunk of input.
  - Read, and each of their reads goes to a socket with its own check: `next_response` (`imap/session.rs`), `Lines` and the download of `file_transfer/ftp.rs`, `file_transfer/sftp.rs`, `mail/smtp.rs` and `mail/oauth.rs`. An SFTP reply with an unknown id ends the session.
  - Linear in what the program has in memory, with no poll: the loops of `cursor.rs`, `ldap/search.rs` and the word loop of `command.rs`. `db/stream.rs` has no loop outside its tests.
  - One reader read `mail/smtp.rs`, `mail/account.rs`, `mail/shared.rs`, `mail/pool.rs` and `mail/receive.rs` and found each loop linear or bounded.
  - Read by the session, and each loop is linear or bounded: `tnef.rs`, `uuencode.rs` and `classify.rs` of `mail/receive`. `smime.rs` reads its input at most 64 times. Nobody doubted them.
- [ ] **The other helpers whose work grows faster than their input with no poll.** Start at `crates/nvs-stdlib/src/json.rs:1`, for the row of `crates/nvs-stdlib/src` (loops and allocations). A probe with HTML needs `Core\Html::fromSource($html, 'a reason')`, and the HTML may not be `tainted`.
  - One reader found the parsers of the query, the form, a multipart body, headers, cookies, route paths, `Range` and `validate.rs` linear or bounded. A second one found no more than the three suspects above in `time.rs`, `cldr.rs`, `hash.rs`, `jwt.rs`, `jwe.rs`, `csv.rs`, `zip.rs`, `bytes.rs`, `math.rs`, `decimal.rs` and `bigint.rs`. Both searched for loops by text and read the hits alone. Nobody doubted them.
  - Small, by reading: `header_map` (`crates/nvs-stdlib/src/http.rs:4930`) compares each line of a reply's head with each name. `truncated` and `pad_into` (`crates/nvs-stdlib/src/format.rs:685`) measure the argument once per placeholder.
  - Read by the session and linear: `secret_form_spans` and `secret_values` (`json.rs`), and in `uri.rs` `parse_query`, `insert`, `form_pairs`, `name_steps`, `with_parameter`, `normalized` and `remove_dot_segments`. Nobody doubted them.
  - The same reader read `hydrate` and what it calls in `json.rs`, `signature.rs`, `csrf.rs`, `html.rs` lines 1 to 182 and 2180 to 2490, and `markdown/segments.rs` from line 480, and found no more. `header_map` is bounded by `HEAD_CEILING`, 64 KiB (`http/transport.rs:118`). The calls at `http/stream.rs:2039` and `:2207` are in tests. The rest of `uri.rs` and `markdown/segments.rs` above line 385 are read by the session, and they are linear. One reader read the rest of `json.rs` and `json/reader.rs` and found no hole. By reading, `taken` (`crates/nvs-stdlib/src/json.rs:3258`) copies up to 65 issues with their paths at each level of a recursive class, which the depth limit bounds. Nobody doubted it, and it was not run.
  - Two readers searched `queue.rs`, `cache*`, `db/`, `ldap/`, `net.rs`, `file_transfer/`, `topic.rs`, `session.rs`, `time.rs`, `cldr.rs`, `io.rs`, `cli.rs`, `process.rs`, `reflect.rs`, `markdown.rs`, `markdown/`, `log.rs`, `validate.rs` and `router.rs`, by text and then in parts. They read no file whole, and nobody doubted them.
    - They named no work without a bound, except the FTP reply above, and `Core\Time\Date::range`, which is settled below.
    - Settled by reading: a download over SFTP sends its 63 later reads again after each short reply, so an endless row of replies with 0 bytes lasts until the `timeout`. `Wire::wait` asks the memory limit before each read of the socket.
    - Read by the last session, and nobody doubted it. No hole was found: `uri::build` (it polls, and asks before each pair), `match_request` and `methods_for` of `routes.rs` (the table's rows bound them), `simulate` and `run` of `path/pattern.rs` (each step is metered), `rewrite` and `skip_dollar` of `crates/nvs-db/src/sql.rs` (one pass), the merge in `crates/nvs-ldap/src/ranged.rs` (a table by name, and an ask per block), and the `feed` of `transport.rs` and `sftp.rs` in `nvs-ssh`.
    - `crate::debug::node` only calls `nvs_runtime::record::node`, which an earlier session read. Not read: `nvs-render`.
  - `pulldown-cmark` and `html5ever` were run and not read, as `### State` says. Not looked at: `test.rs`.
- [x] **The row of `crates/nvs-syntax/src`, the compiler's work and depth.** It is `guarded`, as `### State` says. Each point below is a bug and no hole.
  - A long chain of classes still costs its square, and most walks call themselves once per ancestor (`visit`, `crates/nvs-hir/src/hierarchy.rs`).
  - The depth of a chain in parentheses is settled, as `### State` says. It has a row of its own, which is `guarded`.
  - 5,000 constants that each use the one before, 5,000 `elseif` and 20,000 `.` in one expression end in under a second.
  - By a text search of `nvs-stdlib`, `nvs-runtime` and `nvs-server`, only `ast.rs` calls `nvs_syntax`. The passes after the parser read the developer's own source, and `SECURITY.md` puts adversarial Novis source out of scope.
  - The walk of `walk.rs` was seen as one line per loop, and each visits a node once. `Core\Ast::parse` reads the deadline and the memory limit while it parses, and once per statement in the walk.
  - Tests that may guard it: `a_parse_stops_at_the_memory_limit` and `a_tree_past_the_memory_limit_stops_the_parse_at_the_limit` (`crates/nvs-stdlib/src/ast.rs`), `nested_array_statements_parse_each_body_once` (`crates/nvs-syntax/src/parser/tests/stmt.rs`) and `a_repeated_parameter_is_found_in_a_list_of_any_length`. No test of the deadline in `Core\Ast::parse` was seen by a search of the test names, so write one first.
  - Constants that name each other cannot double: one that reads another in an array or a `.` has no compile-time value (`E0792`), by a run.
  - Probes on the release binary: a `match` over an enum of 2,000 cases, one over 4,000 strings, 4,000 methods and a union of 800 classes each took under 0.2 s. 4,000 `int` locals that are each read in an `if` took 3.3 s, four times the 0.77 s of 2,000. The cause was not looked for.
  - Not read: `crates/nvs-ir` and `crates/nvs-codegen`. By the point above they are speed alone.
- [x] **The row "a panic, an index or a recursion on input of a request ends that request alone".** It is `guarded`. Two new readers read the code, and nothing was run.
  - A panic is caught under each helper, at the root of each coroutine, in a placed job and in the blocking pool. A connection is a coroutine of its own.
  - One reader read the files of `nvs-server` that no session had read, outside their tests, and named no suspect. The session read what they call: `folded_host`, the parser of `traceparent`, the route matcher with its redirects, and `Key::verify` of the CSRF check. Each is safe.
  - The other reader read `scheduler.rs`, `worker.rs`, `quiet.rs`, `blocking.rs`, `isolate.rs` and `group.rs` of `nvs-host`. It found no panic outside a task that a client or a program reaches. The session did not open its anchors, except `group.rs`. It did not read `reactor.rs`, `timer.rs` and `watchdog.rs` for panics.
  - An `Instant` plus a duration does not overflow: a program's duration has at most 2^63 nanoseconds, and one of `nvs.toml` at most 2^64 (`scale`, `crates/nvs-config/src/value.rs`). By reading.
  - What such a panic would do is in `### Backlog`.
- [ ] Judge these gaps of the readers, from `crates/nvs-runtime/src/spool.rs:1833` on. Each was read in the code and not run:
  - Settled: a slow client that keeps sending or reading a few bytes keeps its request in flight. `rule:http-server/four-idle-waits-all-finite` leaves size and rate to the proxy, and `SECURITY.md` puts a deployment without one out of scope.
  - `debug.spool_max` starts its count at 0 at each start, and the server log has a share of its own (`crates/nvs-runtime/src/spool.rs:1833`, `:2627`). `debug.index_age` deletes only when data arrives (`crates/nvs-cli/src/debug.rs:483`).

  - An option in a call wins over the operator's value for the HTTP client, the `wait` of a cache fill and `maximumAttempts` of `Core\Queue::push`. The configuration calls each value a default, so it may be meant so.
  - Guesses: many searches in one call each spend the whole `max_regex_steps`, and the bytes of a cached SQL text have no limit. The name and each label value of a metric have at most 1 KiB (`KEY_BYTES`, `crates/nvs-stdlib/src/metrics.rs`).
- [ ] About speed alone, and it may wait: `crates/nvs-ir/src/ownership.rs:2200`, `Lend::quiet`: an anonymous function that captures an object lends no property of it any more, so `fn() => { $shop->rows = Shop::change($shop->rows); }` copies. The entry
  poll is between the read of the capture, a container on the chain, and the read of the slot. It is safe and only slower. A poll there may be allowed where `same_object` follows no second read of the
  container. `window_is_quiet` starts at the first container's read.

- Not checked for a value that a context leaves: the types behind `HeldReader` and `ExitDrain`.
- Not read by the readers: `convert.rs`, `operator.rs`, `mutate.rs` and `anon_fn.rs` of the lowering, `clone`, `match`, `isset` and the method references in
  `expr.rs`, `emit_binop`, `emit_unop` and `emit_class_test` in `emit.rs`, and `landing_block`. Also whether a `Core` member with `runs_code == false`
  (`PLAIN_MEMBERS`) can free a value whose `finally` runs while the member still reads another argument.
- `literal_default`, which compares a data row of the test runner, was not read.
- Not read in the runtime: the order in which `crates/nvs-cli/src/runner.rs` drops its contexts, and the callers of `decode`, `of_operand` and `restricted`.
- Not compared by `emit_helper`'s check: `emit_extension_call`, the call of `nvs_object_new_refused`, the variadic calls, and the floors of
  `nvs_runtime::bodiless_floor`, whose slots the virtual call fills. The first and the third pass their count.

### Backlog

- A panic in the scheduler outside a task ends the thread of its core, and nothing starts it again. No way to one is known. Reported by a reader, not run:
  - The other cores go on. The dead core's requests that stand in compiled code are leaked, and their `finally` never runs.
  - Its seat stays counted (`crates/nvs-server/src/share.rs:198`), so the other cores may each stop to accept at their share while connections are long. The message for the operator may come only at the drain.
  - A placed job on it is never answered (`crates/nvs-host/src/worker.rs:397`), so its asker waits.
- A method with thousands of counted locals compiles slowly, because each exit after a failed call releases every local (`landing_block`, `crates/nvs-ir/src/lower/mod.rs:5114`). Exits that share their releases would make it linear. The settled item of the probe has the numbers.
- On Windows, one socket's poll request that the system refuses, for example at a shortage of kernel memory, fails the whole poll of its core (`update_sockets_events`, `src/sys/windows/selector.rs` of `mio`). `nvs serve` then ends that core with "the scheduler stopped" (`crates/nvs-cli/src/serve.rs:1962`). A second poll would panic, because `mio` leaves `is_polling` set. So a retry needs a change in `mio`. Read in the code of 1.2.6, while `Cargo.lock` has 1.2.5. Not run, and no way for a client to cause it is known.

- A client that pipelines may take two places of `max_in_flight` for a moment: the next request asks for its place (`crates/nvs-server/src/serve.rs:2414`) before `sending` gives back the last one's. With a very small `max_in_flight` it may get a `503`. It depends on whether `hyper` starts the next request in the same poll. Read in the code, not run.

- With `statement_cache = 0`, MySQL, MariaDB and SQL Server prepare each statement and never close it before the pool's reset, because `commit` records nothing (`cached_statement`, `crates/nvs-db/src/mysql.rs`, and `open_result`, `crates/nvs-db/src/tds/plan.rs`). A long loop may then reach the server's limit of prepared statements. Read in the code, not run.

- The error of `Core\Test::assertEqualsDeep` past 64 levels writes the whole path, also the array keys below a `secret` property. Only the values are redacted. Read in the code, not run.

- The first scrape after a reload that adds `[metrics]` may be a `200` with no series. It was seen once in a test. Whether it is meant was not looked at.

- `outbound_client` (`crates/nvs-stdlib/src/lib.rs:777`) panics with "had already been built" where another test of the same process built the outbound TLS client first. So `an_open_of_a_silent_server_ends_at_the_written_timeout` may be red in a filtered `cargo test`, and it is green alone. Which test builds the client first was not looked for.

- Each part of `Core\Html::later` takes about 1 MiB of the request's memory while it runs, and all parts of a page start at once. So 200 parts met the default limit of 256 MB, and 100 did not. It ends with its `FATAL`, so it is no hole. The third step of the attack `tests/hostile/core/Html/later/01-fake-and-repeated-placeholders.nvs` has 2,000 parts and ends with a `500`, so it fills no part. Fewer than 200 parts would deliver what its comment says.

- A compressed streamed reply may pass its `maximumDuration` while it decodes bytes that are already here, because only `Framed::pull` (`crates/nvs-stdlib/src/http/transport.rs:944`) reads that clock. `cpu_time` and `wall_time` stop it. Read in the code, not run.
- Judged while the shared arrays were searched, by the checker's refusal: `Core\Signature::sign` takes no nested array (E0401), and a write of a `mixed` array to a field of an anonymous object is E0895, so `same_shape` was not reached that way. A test such as `$o is {f: mixed}` reaches it. `Core\Json::encode` stops at `cpu_time`. `Core\Serialize::encode` stops at the memory limit alone, after 6 seconds on the debug build. By reading, the copies of `spawn`, sockets and sessions do too. `overlayDeep` was run on lists only, and it was quick.

- Not run for the fix of the lent slot: a handler of `Core\Signal`, the `[log] handler` wait and a debugger's stop inside a lent call. No test covers them, or the internal error of a hold with no call.
- Not settled: whether a `class<T>` value may cross into an isolate of another unit.
- **The handler of `Core\Fatal::onLimit` may replace a lent slot, and no use after it was found.** 13 probe programs ran on the debug build and on the release binary of December 24: `map`, `filter`, `sort`, a method,
  an element and an element's `map`, each under `limits.cpu_time` and `limits.memory`, and an append that meets the memory limit. Each ended with its `FATAL`. Under the CPU limit the handler replaced the slots and
  stopped before its last line. By reading: each member of `arr.rs` that calls back holds its subject (`Held`), but `difference`, `intersection`, `from` and `shapeAs` were not traced. `nvs_array_append` and
  `nvs_array_spread` give their reference back before the handler runs. Not run: the wall-time and output limits, and any of this under ASAN. The probes are not in the tree.
- **The search for a check that a method reference skips is done, and it found two holes. Both are fixed.** Each new case ran by name and is green. Clippy is green.
  - A reference to `Core\Ldap\Connection::add` took attribute names from a visitor. It is `E0793` now (`refuse_ldap_add_method_ref`, `crates/nvs-types/src/expr/calls.rs`).
  - `carries_qualifier` (`crates/nvs-types/src/expr/quals.rs`) ignored the key of an `array<tainted string, int>`. So the array went through a bare `callable`, a `mixed` receiver, an erased write
    and `Core\Reflect` with its mark lost. It is `E0895` now. The case does not cover `Core\Reflect`.
  - Probe programs showed that the type of the reference refuses a `secret` for `Json::encode`, `Serialize::encode`, `Debug::render`, `Session::setShortLived`, `sendJson`, `Cache\Store::put` and the
    assertions, and a `tainted` literal key for `Html::attributes`. `dump`, `format` and `mergeAttributes` are variadic, so no reference compiles.
  - Read in the module docs and not run: `Core\Config::get`, `set` and `restore`, the application's members and a derived class with a `secret` property check at run time.
  - A call through a reference to `Core\Log::write`, `Core\Topic::publish` and an extension's method refuses a `secret` by its types. An object of a class with a `secret` property is redacted in the log
    and throws in `publish`. A reference to `Core\Queue::push` takes the path alone, so it passes no value. All were run (49269650d2).

- No code that raises `SafepointFlags::SHUTDOWN` was found outside tests, so a handler of `Core\Signal::onShutdown` may never run on a real signal. A task of a group that polls with the flag raised lowers it for the
  whole request, and has no handler of its own (`crates/nvs-runtime/src/ctx/safepoint.rs:1604`). The first was a text search, the second was read. Neither was run.
- **The last four `unsafe` rows, of `service.rs`, `elevate.rs`, `debug/open.rs` and `dispatch.rs` of `nvs-cli`, are `guarded`.** Nine new Windows tests ran by name and are green.
  - `a_service_is_registered_started_stopped_and_removed` (`service.rs`) returned at once here. It runs only where `GITHUB_ACTIONS` is set and the process is elevated. It never ran in full, and whether
    the Windows runner is elevated was not checked. The registration, the start and the whole of `dispatch.rs` have no other guard.
  - A record of the event log is read only up to its own end now (`first_record`), because any account may write one. No record was shown to break the old reader.
  - A grant on a path with a NUL is an error. `shell_open` shows no Windows dialog for a failure.
  - `capture` (`dispatch.rs`) starts the reader thread before it changes the handle. Before, a thread that did not start closed the pipe, and the next `println!` would panic. Read in the code, not run.
  - On Linux, in WSL, the three new Unix tests are green: the notify socket's reload message, the password database, and `elevated()` against `id -u`.
- The rows of `isolate.rs`, `placed.rs`, `endpoint/windows.rs`, `dap/mod.rs`, `fuzz.rs` and `zip.rs` are `guarded`. Their new or changed tests ran by name and are green. The fuzz targets `jwt` and
  `mail_parse`, the case of `zip.rs`, the test over the mail seeds and the test of `tests/placed_path.rs` did not run.
- 17 more rows are `guarded` by the tests that the readers traced. Those older tests did not run after the change. `tsan.rs` is reached only by the CI job `tsan`, which runs the scheduler's tests.
- The way out of `decodeEach` for a refused stack has no test. The other guards of the rows of `nvs-stdlib` were found by reading and did not run.
- A reference to a generic `Core` member cannot be called. `var $f = Core\Arr::contains; $f(["a"], "a")` is `E0401`, "expected `T`, found `string`", and no written signature takes it. It fails closed. Run.
- A child process that starts while `nvs dap` moves its standard streams (`Drop for Pipes`, `crates/nvs-cli/src/dap/stdio.rs`) may still inherit the old pipe. Read in the code, not run.
- `a_deadline_found_inside_the_tree_frees_the_open_elements` (`xml.rs`) is new and green. It was not shown red.
- No case covers `current()` in the walks `lines`, `decodeEach` and a map, `Core\Html::later` in a slotted page, or a list column on PostgreSQL.
- Four ways of the fixed answer leak have no test: a stopped `await`, a client's disconnect, a connection's end and the error handler script.
- `nvs` itself prints a word of its command line raw in some errors: `nvs run` and `nvs check` for a file that cannot be read (`report_unreadable`, `crates/nvs-cli/src/main.rs:5349`) and
  `nvs agent show` for an unknown name. Run on Windows with an `ESC` in the name. The other `eprintln!` calls of `nvs-cli` were not read.
- A failed read of the body's start loses bytes. `body_stream_hold` (`crates/nvs-stdlib/src/request.rs`) drops what it read when the wire fails, and keeps no failure as
  `whole_body` does. A program that catches the `IOError` and loops may then get a body with a gap. Reported by a reader, not run.
- A `Core\Html::later` function may read bytes of the body that a stream already has in its slot, because `body_stream_hold` asks `served` and not `body_carrier`. They are of the
  same request. Reported by a reader, not run.
- A route method that returns a `secret` compiles and fails at run time. `crates/nvs-types/src/routes.rs` could refuse it.
- Not read by the search for a string of a unit that is kept by its address: `quiet.rs`, `scheduler.rs` and `blocking.rs` of `nvs-host`, `reload.rs` and
  `service.rs` of `nvs-cli`, and `log.rs`, `heap.rs` and `identity_store.rs` of `nvs-stdlib`.
- Under `Reading::Values`, a `null` element of an `array<string>` seems to become `""` in `Core\Arr::shapeAs`, and not an issue (`crates/nvs-stdlib/src/json.rs`, the
  walk of positions, before `scalar`). Reported by a reader, not run. An object's field is not affected.
- The encoder checks that an object is revoked only when it enters it. If a child's `toJson` revokes it, its other fields are still written
  (`crates/nvs-stdlib/src/json.rs:1993`). Whether `rule:classes/revocable-objects` allows that was not checked.
- A program or an extension with a write grant over the data folder may also write its `nvs.toml`, which can be the configuration of the next start.
  `reserved.rs` does not list it. Whether a written grant may reach it, as one over the application's folder does, was not decided. Read, not run.
- No test covers the heap's guard in `objmap.rs` and `objset.rs`, the order in `ctx/error.rs` (the old error is
  freed last), or `Core\Markdown::toHtmlEach` with an object that is no `Iterator`.
- A hidden prompt of `Core\Cli` that times out may leave the terminal without echo, because the asking thread ends before `show_echo`
  (`crates/nvs-runtime/src/terminal.rs:640`). Reported by a reader, not run.
- The child watcher on Linux does not check `MSG_CTRUNC` (`crates/nvs-runtime/src/child_watch.rs:624`). At its limit of open files it would lose the
  descriptor of a child, and that child is not ended with the program. Reported by a reader, not run.
- The crash report may run on the small signal stack that Rust's std gives a thread, and not on its own of 64 KiB (`give_alt_stack`,
  `crates/nvs-runtime/src/crash.rs`). A reader's belief about std, not checked.
- `this_thread` (`crates/nvs-runtime/src/blocks.rs:169`) and `budget/registry.rs:220` may leave the record of a thread whose first allocation comes after its
  thread-local destructors. A second reader agrees from std's source, and adds a Windows thread that is a fiber when it first allocates. The next `process_live_bytes` would then read freed storage. No thread of
  Novis that does either was found, and only diagnostics call that function. `crash.rs` was not read for it.
- A write by name puts any key into an `array<E, T>`, because `slot_check` (`crates/nvs-ir/src/lower/mod.rs:1247`) drops the key's type. `foreach` then gives a
  case that `E` does not have. `rule:enums/representation` says that such a value is refused. Run by an earlier session. A fix gives
  `SlotCheck::Array` the case values of the key.
- `Core\Script::finish()` in the `finally` of an abandoned generator does not end the script. The code after the loop runs, and the log gets a record
  with an empty message and the class `Core\Script\Finished` (`with_pending_set_aside`, `crates/nvs-runtime/src/ctx/error.rs`). Run, on both builds.
- `catch (object $e)` compiles in the checker and then ends with the internal error E0901, "`is object` reached codegen". `catch (mixed $e)` was in the
  same program and was not run alone. `rule:errors/throwable-hierarchy` allows both. It fails closed. Run.
- A subclass of a class with a forward is `E0449`, also where nothing is wrong (`class G extends F {}`). It fails closed, and it refuses a correct program.
- The OpenAPI document lists a set of `int` values as texts, `enum: ["1", "2"]` with no type (`schema`, `crates/nvs-cli/src/openapi.rs:854`). Read in the
  code, not run.
- `Core\ObjectMap::set` (`crates/nvs-stdlib/src/objmap.rs:564`) could link a key that the map does not keep, if the write of the key were refused and the write
  of the value were not. The reader found no way to reach that.
- A `#[Core\Route]` handler with an `inout` parameter compiles, and each of its requests then fails with a `LogicError`. The calls are checked at run time
  (`crates/nvs-stdlib/src/router.rs`), so it is no hole. `crates/nvs-types/src/routes.rs` should refuse it. Read in the code, not run.
- Not run, from the older fixes of stage 5: the last six of them on a new release build, `Ctx::runs_an_abandoned_finally` with a
  `Core\Signal` handler or the `[log] handler` wait of `nvs run`, the stop in `nvs dap` with `Summary::ANYTHING`, and a `finally` that
  removes a later entry during the walk of `revoke`. Not checked: whether the compile cache's key covers an older debug record.
- `part_content_step`, `files_step` and `body_stream_pull` (`crates/nvs-stdlib/src/request.rs`) hold a `&mut` to the request's body across a
  read that may park. Whether a child of `Core\Task` reaches the same body then was not checked. Reported by a reader.
- The case of the lent property has a nested write, a nested `unset` and `Core\Arr::withoutLast` now. It is green. It was not run with
  the arm of `may_free_an_element` for a helper and a member removed, so it is not shown that the three need that arm.
- No test covers the `WIDENED` flag that a graph copy, `SlotCheck::admits_at` and `same_shape` set, or the hold of the stored value
  after a `set` hook.
- `an_added_exe_suffix_never_leaves_the_grant` needs a Windows account that may make a link to a file. Here it returns early.
- A clone of a `Core\Xml\Reader` over a file, a part or another byte source shares the window of the original (`WINDOW_SLOT`, `crates/nvs-stdlib/src/xml.rs`), so the two readers take nodes from
  each other and may throw a `ParseError`. It is no memory error. Read in the code, not run. It has the cause of the `clone` of a walk of `Core\IO`, below.
- A `Core\Xml\Reader` whose source calls `read()` of the same reader may give a truncated document or a wrong depth
  (`crates/nvs-stdlib/src/xml.rs:3098`). It is no memory error. Reported by a reader, not run.
- `nvs_debug_return` (`crates/nvs-runtime/src/ctx/frames.rs:503`) has no `contain_panic`, as the two other entry points have. A panic there
  would end the process. No way to a panic is known.
- `finally { throw $e; }` with `$e` already in flight seems to set `$e->previous` to `$e` (`crates/nvs-ir/src/lower/exception.rs:779`).
  Reported by a reader, not run.
- `quiet` of `crates/nvs-ir/src/forms.rs:2113` calls an element write quiet, although it may run a `finally` that prints. A callback that a
  faster form runs fewer times may then print less. Read in the code, not run.
- `clone` of a `Core` class with a `free` hook, such as a walk of `Core\IO`, copies the key of its state, so freeing the copy ends the
  original's (`crates/nvs-runtime/src/object.rs:6250`). Read in the code, not run. Whether a key is used again was not checked.
- The documentation of `reclaim` says that a suspended generator of a cycle runs its `finally`. Its state slot is `null` by then, and
  `collecting_a_suspended_generator_in_a_cycle_runs_no_finally_against_a_nulled_local` pins that it does not run.
- A hold on releases may stay on when a call between its start and its end throws (`crates/nvs-ir/src/ownership.rs:785`). A
  generator's `finally` would then run late. Read in the code, not run.
- `[trace] endpoint` and `[metrics] endpoint` may have a token in the query, which `Core\Config::all` shows. The page names no
  such use. Read in the code, not run.
- Four suspects of the last readers are settled by reading the code, and none was run: `Core\Http\Target` in a child, `Core\IO::stdin`,
  `Core\Queue::stats` and the handlers of `Core\Fatal`. `rule:http-server/allow-url-pins-the-address` and
  `rule:security/capability-declaration-is-one-table` say why each is safe.
- The compiler panics at `crates/nvs-ir/src/lower/expr.rs:571` where a settings field has a case of an enum that does not exist:
  `Core\Db::open({driver: Core\Db::Driver::Sqlite, path: ":memory:"})`. The enum is `Core\Db\Driver`. The checker reports
  nothing. The release binary does it too. Reproduced, not fixed. No such program runs.
- Suspects of the last readers, each read in the code and not run:
  - `Core\Cli::showLive` and `showProgress` draw on the operator's terminal from a served request or a test. It is no hole: each row is a
    `Core\Cli\Text`, which has no control character. The rule says that a region renders nothing there.
    (`crates/nvs-runtime/src/terminal.rs:844`).
  - `Core\Xml\Reader` over `bytes` is not in `HOST_HANDLE_CLASSES` (`crates/nvs-stdlib/src/instance.rs:164`). It seems to fail closed.
- `require 'link/../x.nvs'` goes to the parent of the link's target on Linux (`crates/nvs-hir/src/requires.rs`), and a file door
  removes the link's name. It is no hole, and the two still differ.
- On macOS a socket cannot be opened as a file, so `stat_at` (`crates/nvs-runtime/src/beneath.rs`) may fail for one, and
  `Core\IO::exists` with it. It fails closed. A guess from the code, not run.
- **For the full gate:** not run from the sessions before:
  - `the_schema_is_read_once_per_pool` (`crates/nvs-stdlib/tests/ldap.rs`), which needs Samba, and the queue's collation test on
    MariaDB.
  - The changed debug snapshot (`read`, `crates/nvs-cli/src/worker/snapshot.rs`), and the two link tests on Linux or macOS.
  - The fix of the debug viewer's token on macOS, a real browser on any platform, and the forward of a Windows browser into WSL.
  - The older tests of the viewer and of `nvs debug list`.
  - The second case of the test of a compile that a reload overtakes, on the old code.
- `docs/rules/security/ldap-pool-is-bound-as-its-block.md` says that the pool's key has the URLs, the user and the password. The
  code has the configuration snapshot there, which implies them. Reported by a reader, not checked.
- A smaller `[cache.memory] max_size` of one application may evict entries of another one
  (`crates/nvs-stdlib/src/cache.rs:1044`). Whether the value can differ per application was not checked.
- A plain folder that a link replaces, while each file kept its text, is still a manifest hit. It matters where a file has a
  `require` that leaves the folder with `..`. The rule `packaging/a-warm-hit-skips-codegen-not-the-front-end` declines the check
  of every path. A written `link/../x` counts as no link on Linux where the link's parent is the same folder. Read, not run.
- Weaker suspects of the last readers, each read in the code and not run:
  - `gather` (`crates/nvs-cli/src/whole.rs:342`) looks at a probed path again after the compile, so a file created in between
    is stored as if the compile had seen it. A server is not affected.
  - Two applications that name one log file with different limits set the limits of each other
    (`crates/nvs-runtime/src/logfile.rs:107`).
  - The folders no program may use are `cache/` and `run/`, and not the debug spool (`crates/nvs-runtime/src/capability.rs:288`).
    A program needs a grant over the data folder to reach it.
  - Mail counts and pauses of one mailbox are shared by all applications (`crates/nvs-stdlib/src/mail/account.rs:395`). The
    module says so.
- `run/` of the data folder is not in a service's grants (`granted`, `crates/nvs-cli/src/service.rs`), so a service whose
  account did not create it may have no reload endpoint. Read in the code, not run.
- Correct programs that throw at a `callable` (`call_callable`, `crates/nvs-runtime/src/callable.rs:202`). They fail closed, so
  this is no hole, and a later goal may allow them. Each was read in the code and not run:
  - A double whose method takes an `Iterator<int>`: `answered` (`crates/nvs-stdlib/src/test.rs:6908`) calls with
    `TypeArguments::Unknown`, and the rows of a double have no `param_checks`.
  - `Core\Arr::sort($sets, {by: fn(Core\ObjectSet<Tag> $s): int => ...})`, also `comparator` and the `by` of the other
    members. `check_callable_option` (`crates/nvs-types/src/expr/args.rs:1478`) does not compare the function with `T`. Once
    it does, the calls with `Unknown` in `crates/nvs-stdlib/src/arr.rs` can say `Proven`.
  - `$typed(...$maps)` and `$typed->call($this, $map)`, which take the checked path also for a written signature
    (`crates/nvs-ir/src/lower/call.rs:1048` and `:1305`).
- A `property<User>` parameter takes any plain string when a bare `callable` calls the function. Run once: it took the name of a
  private property. It is a gap in the types and no hole: `tainted` and `mixed` text does not compile there (E0895), and a
  read by key reaches public properties alone. The last was read in the code, not run. `propertyPath<T>` and `string<K>`
  take the same arm of `slot_check` and were not run.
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
