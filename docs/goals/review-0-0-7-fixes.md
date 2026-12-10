---
looper: 1
title: "the small holes the 0.0.7 review found are closed"
summary: "Reached when a written reason is checked through a method reference, W1040 and the I1001 fix say and keep what is true, no help text names the removed autoload form, a package file's autoload line adds code and links alone, a request near its ceiling collects once per sixteenth of growth, and the regex fuzz target searches."
context: [crates/nvs-types/src/reasons.rs, crates/nvs-hir/src/autoload.rs, crates/nvs-runtime/src/budget.rs, crates/nvs-runtime/src/alloc.rs]
stages:
  - id: 1
    title: "a written reason is checked through a method reference, and W1040 and the I1001 fix say and keep what is true"
    status: done
    context: [crates/nvs-types/src/expr/calls.rs, crates/nvs-types/src/case_options.rs, crates/nvs-ir/src/forms.rs, crates/nvs-stdlib/src/html.rs]
  - id: 2
    title: "no text names the removed autoload form, and a package's autoload line adds code and links alone"
    status: done
    context: [crates/nvs-diagnostics/src/code/names.rs, crates/nvs-types/src/package.rs, docs/rules/programs/autoload.md]
  - id: 3
    title: "a request near its ceiling collects as its live data grows, and the allocator's doc, the regex checks and the key files say and do what is true"
    status: done
    context: [crates/nvs-runtime/src/ctx/safepoint.rs, crates/nvs-fuzz-checks/src/regex.rs, crates/nvs-cli/src/registry.rs, tools/nv/cmd/deep.ts]
  - id: 4
    title: "the tests that waited on time wait on an event, and the rules and the website say what is true"
    status: done
    context: [crates/nvs-cli/tests/zero_growth.rs, crates/nvs-cli/tests/cold_memory.rs, crates/nvs-lsp/tests/lsp_zero_growth.rs, crates/nvs-cli/tests/incremental_reload.rs]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: reasons
    stage: 1
    name: "a method reference to a member with a written reason does not compile, and a reason with no letter or digit does not compile"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/reject/a-written-reason-cannot-be-passed-through-a-method-reference.nvst]
    timeout: 1800
  - id: case-forms
    stage: 1
    name: "W1040 says 'always true' for != and 'never true' for ==, and nvs check --fix offers no I1001 fix across a comment"
    run: [cargo, test, --lib]
    tests: [w1040_names_the_result_of_the_operator_it_was_given, no_case_form_fix_is_offered_across_a_comment]
    timeout: 1800
  - id: autoload-lines
    stage: 2
    name: "a package file's autoload line that names routes, commands, tests or discoverable is an error, and a prefix that starts with Core is an error at the line"
    run: [cargo, test, --lib]
    tests: [a_package_autoload_line_adds_code_and_links_alone, a_prefix_under_core_is_an_error_at_the_line]
    timeout: 1800
  - id: collections
    stage: 3
    name: "a request that keeps most of its ceiling live collects fewer times than half its rounds, counted, and a small block freed twice in a row is refused"
    run: [cargo, test, --lib]
    tests: [a_request_near_its_ceiling_collects_as_its_live_data_grows, a_small_block_freed_twice_in_a_row_is_refused]
    timeout: 1800
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, review-0-0-7-fixes]
    timeout: 900
---

# the small holes the 0.0.7 review found are closed

## Why

The review of the changes between 0.0.6 and 0.0.7 left a list of findings that are each too small
for a goal. This goal holds them. Each line says whether the review ran it or read it.

Compiler and diagnostics:

- **Run.** `Core\Html::fromSource` takes a reason that must be written as text in the call
  (`rule:core-classes/html-to-source`). `var $from = Core\Html::fromSource;` and then
  `$from('<b>x</b>', $reason)` with a reason made at run time compiles. `check_call`
  (`crates/nvs-types/src/reasons.rs:92`) returns early for anything but an argument list (`:114`), and
  a method reference is `CallArgs::MethodRef` (`crates/nvs-types/src/expr/calls.rs:513`). At run time
  the reason is only checked for being empty (`crates/nvs-stdlib/src/html.rs:1197`, and `:1153` for
  `toSource`).
- **Run.** W1040 says a comparison is "never true" when the operator is `!=`, where it is always true
  (`crates/nvs-types/src/case_options.rs:97`). It also warns for the text arms of a `match` (`:70`).
- **Run.** `nvs check --fix` for I1001 deletes a comment that stands between the two operands
  (`CaseForm::text`, `crates/nvs-ir/src/forms.rs:651`).

Autoload:

- **Read.** `autoload` is a call, `autoload('./src', { prefix: 'App', code: true })`. Text for the
  removed keyword form is still in the E0327 card (`crates/nvs-diagnostics/src/code/names.rs:240`), in
  `crates/nvs-diagnostics/src/code/types_e08.rs:1242` and `:1246`, `crates/nvs-stdlib/src/router.rs:457`,
  `crates/nvs-hir/src/link_targets.rs:179` and `:186`, `crates/nvs-hir/src/members.rs:2029`, the help
  at `crates/nvs-cli/src/check.rs:74`, and the top comments of
  `tests/hostile/tools/server/links-between-modules/01-call-a-method-of-another-module.nvs` and
  `02-create-an-object-of-another-module.nvs`.
- **Read.** A package's own `autoload` line may name any of the six features (`check_line`,
  `crates/nvs-hir/src/autoload.rs:1620`, `Feature` at `:118`). `crates/nvs-types/src/package.rs:129`
  checks only that its folder is inside the package. A fetched package can add routes and commands to
  the program that requires it.
- **Read.** `prefix_segments` (`autoload.rs:1922`) checks the case of each segment. A prefix that
  starts with `Core` passes the line and fails later, somewhere else.
- **Read.** `features_at` (`autoload.rs:1043`) compares each file with every root.

Runtime:

- **Run.** With `[limits] memory = "64M"`, 240000 live objects and a temporary of 4.5 MB per round, a
  program collects once per round: `gc=300` for 300 rounds, `gc=600` for 600, and 8.5 s where a run
  with a higher limit takes 3.0 s. `rearm_collect` (`crates/nvs-runtime/src/budget.rs:1248`, `collect_at`
  at `:1257`, called from `collect_if_asked`, `crates/nvs-runtime/src/ctx/safepoint.rs:542`) arms the
  next collection at a point the live data is already past.
- **Read.** The allocator's doc says its secure mode detects a double free
  (`crates/nvs-runtime/src/alloc.rs:102`). Small blocks are freed into a pool of the runtime's own
  (`alloc.rs:593`), which has no such check. The doc's claim about the purge delay (`:166`) was not
  confirmed either.
- **Read.** SQLite allocates with the platform's allocator, outside a request's ceiling.

Regex, keys and tests:

- **Run.** `(?<=x|(x))\1` matches `xx`. The lookbehind is not atomic, which is the vendored engine's
  behaviour (`vendor/fancy-regex`, `rule:core-classes/regex-two-tiers`). The fuzz target only compiles
  a pattern (`crates/nvs-fuzz-checks/src/regex.rs:6`), and nothing runs the vendored crate's own
  tests.
- **Read.** `nvs registry key` writes the private key in place (`crates/nvs-cli/src/registry.rs:258`),
  with no access list on Windows. The ML-KEM private keys are not cleared from memory
  (`crates/nvs-ssh/src/kex.rs:84`, `crates/nvs-host/src/tls/hybrid.rs:126`).
- **Read.** Three tests wait a fixed time for a server to rest (`REST`,
  `crates/nvs-cli/tests/zero_growth.rs:42`; `STEADY`, `crates/nvs-cli/tests/cold_memory.rs:954`; the
  poll at `crates/nvs-lsp/tests/lsp_zero_growth.rs:324`). One test needs a variable only a debug build
  reads (`NVS_TEST_WATCH_FAILS`, `crates/nvs-cli/tests/incremental_reload.rs:970`). `nvs test --watch`
  prints "Waiting for a file to change." and the test at `crates/nvs-cli/tests/test_watch.rs:176`
  trusts that the watcher is armed when the line is out.

## Standing decisions

**A method reference to a member with a written reason does not compile.** `reasons.rs` has the table
of such members. `method_ref_type` (`calls.rs:1670`) refuses a reference to any of them, beside
`reject_unforwardable_method_ref` (`:1718`), with the error the missing reason gets and a sentence
that the member must be called directly. A reason must also hold at least one letter or digit: the
check is in `check_call` for the written text, and the run-time checks at `html.rs:1153` and `:1197`
follow it. The cost is nothing at run time for a compiled call.
An empty written reason is now a compile error too, since it has no letter or digit. The core case
that pinned its throw became `core/to-source-takes-any-reason-with-a-letter-or-digit.nvst`, and the
refusals moved to the reject case. The run-time throw stays as the second line for a call the checker
cannot see. The refusal is inside `reject_unforwardable_method_ref`, so all three method-reference
sites reach it. The `changes.json` entry is marked `breaking`, with `instead`.

**W1040 names the result.** The message says "always true" for `!=` and "never true" for `==`, and
the card (`crates/nvs-diagnostics/src/code/warnings.rs:429`) shows both. A text arm of a `match` keeps
its warning, because the arm can never be taken. A constant instead of a written text is in
`### Backlog`.

**No fix across a comment.** `CaseForm::text` offers no fix when a comment lies inside the span it
would replace. The message stays.

**The removed form is named nowhere.** Every text in the list of § *Why* is rewritten to the call
form with its option, as `names.rs:381` already does ("`links: true` on the `autoload` line"). An
`Explore` subagent lists every hit of the keyword form in `crates/`, `docs/examples/`, `tests/hostile/`
and `website/` first, so the list above is a floor.

**A package's line adds `code` and `links`.** The check is `program_features` in
`nvs_types::package`, beside the package's path check, because that pass is the one that knows which
package a line's file is in. `check_line` in `nvs-hir` knows no packages. A line written in a package
that names `routes`, `commands`, `tests` or `discoverable` is `E0668` (`E_PACKAGE_AUTOLOAD_FEATURE`)
at that key, with a fix that deletes the key. A package offers its
classes, and the program decides what they serve. This is the stricter reading of
`rule:programs/autoload`, and it is taken because the alternative lets a dependency add an endpoint.

**A prefix under `Core` is an error at the line.** `prefix_segments` refuses a first segment `Core`,
written or read off a `{..}` folder, as `E0327`. A folder named `Core` matched by a glob with no
`prefix` is not checked yet (`### Backlog`).

**`features_at` is counted first.** The item counts its calls and comparisons in a check of the
largest fixture project. If the count grows with files times roots, a search by longest prefix
replaces the loop. If the roots are few everywhere, a comment gives the count and nothing changes.
Counted: `apps/registry`, the largest program, has one folder and 80 files, so 80 calls and 80
compares. The loop stays, with the count in its doc.

**The next collection follows the live data.** After a collection, `collect_at` is the live size plus
half of the room left under the ceiling, and never less than the live size plus one sixteenth of the
ceiling. A request whose live data is near its ceiling then collects once per sixteenth of the ceiling
it allocates, where it collected at every check. The memory spent is the garbage of one such step,
inside the ceiling the request already has. The floor of seven eighths stays, so a request below it
makes no extra collection. Measured with 64M: 54M live and a 4.5 MB temporary per round went from
300 collections to 1. With 58M live the temporary still crosses half the room each round, so it
collects once per round, under one per sixteenth it allocates. The proof is a count: the program of § *Why* with 300
rounds collects fewer than 150 times. An allocation past the ceiling is still refused where
`rule:errors/an-allocation-past-the-ceiling-is-refused-in-front-of-itself` says.

**The allocator's doc says what is true, and one check is added.** `heap-corruption-guards`, earlier
on the chain, writes the doc at `alloc.rs:102`, the compare that refuses a block already at the head of
its free list, the encoded next pointer, and the test `a_small_block_freed_twice_in_a_row_is_refused`
that the `collections` check names. This goal checks that they landed and writes nothing more for them.
The purge delay sentence at `:166` is checked against the allocator's installed version and corrected.

**SQLite's memory is a gap record.** One record under `data/gaps/`, in the shape
`data/schema/gap.schema.json` gives, says that SQLite's allocations are outside a request's ceiling
and what bounds them today.

**The regex engine keeps its one patch.** The rule says a lookbehind is not atomic, with the example,
and a conformance case pins the result. The fuzz check compiles the pattern, searches a short input
with it, and compares the answer of the two tiers where both accept the pattern. `bun nv deep` runs
`cargo test` in `vendor/fancy-regex`. Landed: the rule, the case and the fuzz check, through the
hidden `nvs_stdlib::regex::search_each_tier`. The vendored tests did not land in one attempt
(`### Backlog`).

**A key file is written whole, and a key leaves memory.** `nvs registry key` writes a temporary file
with owner-only access and renames it. On Windows the folder it writes into is created with an access
list for the owner alone, by the function the data folder already uses, or a new one in the same
module if there is none. The ML-KEM private keys are held in a type that clears itself when dropped.
The session checks first whether the SSH crate's `Secret` type already does that.
Checked: it does not, and `libcrux-ml-kem` 0.0.12's key has no `Drop` and no mutable access to its
bytes. `ClearedKey` in `kex.rs` and in `tls/hybrid.rs` assigns the all-zero `Default` on drop and
passes it to `black_box`. `nvs registry key` refuses a file that exists before the temporary is
written, and the rename does not check again.

**Tests wait on events.** The three memory tests wait until the server reports that it has rested (the
`rested` count, `crates/nvs-host/src/quiet.rs:268`, through the endpoint line they already read),
with their bound as the only time. The watch test is compiled for debug builds only. `nvs test
--watch` prints its waiting line after the watcher is armed, and the item reads the order in the code
before it changes anything.

**Website.** `website/src/data/changes.json` entries of kind `fixed`: `Core\Html::fromSource` (a
method reference), `tools:cli/nvs-check` (W1040's wording and the I1001 fix),
`lang:programs/autoload-find-a-class-by-its-namespace` (a package's line, a `Core` prefix), `[limits]
memory` (collections near the ceiling) and `nvs registry key`.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it. The items are independent, so a blocked one
never holds the next.

**Lanes.** The four content stages own disjoint files and may run as side goals in any order. Stage 3
edits `budget.rs`, which `serve-endpoint-hardening` also edits in `skip_idle_time`, so that stage runs
after it.

## Stages

### 1. a written reason is checked through a method reference, and W1040 and the I1001 fix say and keep what is true

- [x] `tests/conformance/reject/a-written-reason-cannot-be-passed-through-a-method-reference.nvst:1`:
  a reference to `Core\Html::fromSource` and to one more member of the table, and a reason of spaces
  and punctuation alone. `rule:core-classes/html-to-source`, `rule:security/assert-trusted`.
- [x] `crates/nvs-types/src/expr/calls.rs:1670` and `crates/nvs-types/src/reasons.rs:92`: the two
  checks of § *A method reference to a member with a written reason does not compile*.
- [x] `crates/nvs-stdlib/src/html.rs:1153` and `:1197`: the run-time checks follow.
- [x] `crates/nvs-types/src/case_options.rs:97` and `crates/nvs-diagnostics/src/code/warnings.rs:429`:
  the message and the card, with `w1040_names_the_result_of_the_operator_it_was_given`.
- [x] `crates/nvs-ir/src/forms.rs:651`: no fix across a comment, with its test.

### 2. no text names the removed autoload form, and a package's autoload line adds code and links alone

**Split:** an `Explore` subagent lists every hit of the keyword form first, as `file:line`.

- [x] Every hit of the list: rewritten to the call form. The two hostile files' comments follow
  AGENTS.md § *Text an end user reads*.
- [x] `crates/nvs-hir/src/autoload.rs:1620`: a package's line, with its test and the error's card.
  `rule:programs/autoload`.
- [x] `crates/nvs-hir/src/autoload.rs:1922`: the `Core` prefix, with its test.
- [x] `crates/nvs-hir/src/autoload.rs:1043`: the count of § *`features_at` is counted first*, and what
  follows from it.
- [x] `docs/rules/programs/autoload.md:15`: the rule says which features a package's line may name,
  and its Declined list says why the others are the program's.

### 3. a request near its ceiling collects as its live data grows, and the allocator's doc, the regex checks and the key files say and do what is true

- [x] `crates/nvs-runtime/src/budget.rs:1248`: `rearm_collect` as § *The next collection follows the
  live data* says, with the counting test and the memory it spends in the doc comment.
- [x] `crates/nvs-runtime/src/alloc.rs:166`: the purge sentence. The doc at `:102`, the check and its
  test are `heap-corruption-guards`'s, and this item only confirms they landed.
- [x] `data/gaps/`: the SQLite record.
- [x] `docs/rules/core-classes/regex-two-tiers.md:19` and
  `tests/conformance/core/regex-a-lookbehind-is-not-atomic.nvst:1`: the sentence and the case.
- [x] `crates/nvs-fuzz-checks/src/regex.rs:6` and `tools/nv/cmd/deep.ts:71`: the fuzz check searches
  and compares, and `bun nv deep` runs the vendored crate's tests. The second half is in
  `### Backlog`.
- [x] `crates/nvs-cli/src/registry.rs:250`: the key file. `crates/nvs-ssh/src/kex.rs:84` and
  `crates/nvs-host/src/tls/hybrid.rs:126`: the cleared keys.
  `rule:security/every-key-exchange-is-hybrid-post-quantum-first`.

### 4. the tests that waited on time wait on an event, and the rules and the website say what is true

- [x] `crates/nvs-cli/tests/zero_growth.rs:42`, `crates/nvs-cli/tests/cold_memory.rs:954` and
  `crates/nvs-lsp/tests/lsp_zero_growth.rs:324`: each waits on the rest count.
  [testing.md](../agent/testing.md) § *A test holds on every CI runner*.
- [x] `crates/nvs-cli/tests/incremental_reload.rs:970`: compiled for debug builds only.
- [x] `crates/nvs-cli/tests/test_watch.rs:176`: the order of arming and printing, read and then fixed
  where the line is printed.
- [ ] `website/src/data/changes.json:1`: the entries of § *Website*. The pages of
  `Core\Html::fromSource`, `autoload`, the memory limit and the registry key are reread and stamped
  with `bun nv site --stamp`. `rule:testing/every-change-reaches-the-website`.
  - [x] The five entries, with `// covers:` markers on the tests they need, and `site --check
    changes` green.
  - [x] The 22 pages and cards `site --check stale` names are reread, corrected where untrue, and
    stamped.
  - [x] `Core\Html::fromSource`'s owed `about` is paid.

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 4 are done. Nightly run 48341303290's six failures were each fixed on `main` before
this session: serde 1.0.230 (`7616981df1`), the Miri value-index rounds (`6758b29e63`), the
`Queue-AttemptError` example (`7431720c80`) and `Expand-Archive` on Windows (`805a2260a5`).

- `site --check stale` is green: all 22 pages and cards were reread and stamped. The namespaces
  page and the autoload `about.md` name E0327 and E0668, the transparency log's `about.md` says the
  key goes to a new owner-only file, and `fromSource`'s `about.md` is 160 words or fewer. Those four
  texts are review-stamped. The help cards of `toSource`/`fromSource` still say an empty reason
  throws `LogicError`, which stays true for a call the checker cannot see.
- `changes.json` has all five entries and `site --check changes` is green.
- `data/gaps/nvs-host/a-stream-armed-for-both-halves-keeps-one-interest.json` names this goal, so
  `close` is red on it until it is built or moved to a later owner.
- `website/src/data/core.json` and `llms-full.txt` keep the removed autoload form until the site is
  regenerated.
- `proofs --owed --goal` lists `perf` for each `Core\Regex` and `Core\Html` member, and `reviewed`
  for the features whose texts this session did not edit. Stage 5 records the perf with `--record-perf
  --group` for `Core\Regex`, `Core\Regex\Match` and `Core\Html`, with no other build running.

Tests expected to go red: none known. A slow runner makes each language server reading about
half a second longer, because the server logs `at rest` after 500 ms of quiet.

### Next

Stage 5, a close (not a full gate): `cargo build`, `cargo clippy --all-targets -- -D warnings`,
then `bun nv close --goal review-0-0-7-fixes`, and fix each red it names. Expected reds: the gap
`data/gaps/nvs-host/a-stream-armed-for-both-halves-keeps-one-interest.json` (move it to a later
owner on the chain), `perf` for `Core\Regex`, `Core\Regex\Match` and `Core\Html` (record with
`bun nv proofs --record-perf --group <class>`, one group each, no `rustc` running), and `reviewed`
(`bun nv site --review --brief <key>`, then `--review --stamp`). Then run the acceptance checks by
name (`looper check --name reasons` and so on) and delete the goal file once `close` is green.

### Backlog

- The vendored `fancy-regex`'s own unit tests run nowhere. `cargo test --locked -p fancy-regex
  --lib` from the root resolves, but the tests import `regex`, `matches` and `quickcheck`, and the
  vendored `Cargo.toml` has no dev-dependencies. Adding them puts `quickcheck` and `matches` in the
  lockfile and under the supply-chain checks. Then a `test-vendored` step in `deep.ts` (job `test`)
  and a step on `ci.yml`'s `linux-x86_64` conformance 2/2 leg run it.
- SSH's shared secret `Secret` (`kex.rs`) is a `Vec<u8>` that is not cleared on drop.

- W1040 for a constant whose value has the wrong case, as it warns for a written text.
- A glob with no `prefix` that matches a folder named `Core` gives that folder the prefix `Core`.
  `prefix_segments` does not see it, because `discover` (`autoload.rs`) names each matched folder
  itself. It fails later, at the first name, as before.
- The interoperability tests for the hybrid key exchange run on one CI leg.
- `crabgrind` and `bindgen` are in `Cargo.lock` for one optional tool.
- `features_at` unions the features of every root that contains a path. An inner folder cannot take a
  feature away from an outer one. Nobody asked for it.
- From `mail-queue-hardening`: `nvs_host::worker::serving_cores_expected` counts serving cores only.
  A queue worker core that sends mail is not counted, so a server with worker placements can keep
  more mail sessions than `connections`.
- From `mail-queue-hardening`: a send on a thread with no runtime host
  (`nvs_runtime::host::with_current` is `None`) does not wait for a connection or a limit slot.
  `connection_for` and `take_slots` in `mail/mod.rs` throw `TryLater` at once. Whether every
  `nvs run` and CLI path has a host is not checked.
- From `mail-queue-hardening`: no test pins that a mail pause holds with no `[cache.shared]`.
  `Accounts::take` reads `entry.pause` (`mail/account.rs`), reached from `Slots::take`.
