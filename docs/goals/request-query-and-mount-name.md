---
looper: 1
title: "a request reads its raw query string, and a mount can carry a name"
summary: "Reached when Core\\Request::queryString returns the raw tainted text after the question mark, a [[server.mount]] block takes an optional name that is checked at boot and read with Core\\Request::mount()->name(), the two declined policy homes are written down, and every feature the goal moved has its feature proofs."
context: [crates/nvs-stdlib/src/request.rs, docs/rules/routing/a-request-reads-its-mount.md, docs/rules/http-server/a-mount-carries-no-policy.md]
stages:
  - id: 1
    title: "Core\\Request::queryString returns the raw text after the question mark"
    status: done
    context: [crates/nvs-stdlib/src/uri.rs, docs/rules/security/tainted-sources.md]
  - id: 2
    title: "a [[server.mount]] block takes an optional name, checked at boot, and a request reads it"
    status: done
    context: [crates/nvs-config/src/tree.rs, crates/nvs-config/src/mount.rs, crates/nvs-config/src/default.toml, docs/rules/routing/an-origin-is-per-mount-and-checked-at-boot.md, docs/rules/config/a-mount-routes-and-an-app-block-sets-policy.md]
  - id: 3
    title: "every new member and key has its feature proofs, and the website says what changed"
    status: done
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: query-string
    stage: 1
    name: "queryString returns the raw percent-encoded text after the question mark, an empty string without one, and is tainted"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/a-request-reads-its-raw-query-string.nvst]
    timeout: 1800
  - id: mount-name-config
    stage: 2
    name: "a mount name is expanded from its captures, two rows with one name are refused at boot, and a name that is not an identifier is refused naming the block"
    run: [cargo, test, --test, mount]
    tests: [a_mount_name_is_expanded_from_its_capture, two_mount_rows_with_one_name_are_refused, a_mount_name_that_is_not_an_identifier_is_refused, a_scan_name_without_a_capture_is_refused_for_two_entries]
    timeout: 1800
  - id: mount-name-request
    stage: 2
    name: "a request reads the name of the mount it came through, and null where the mount has none"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/a-request-reads-the-name-of-its-mount.nvst]
    timeout: 1800
  - id: mount-name-serve
    stage: 2
    name: "one entry file served through two named mounts reads a different name through each"
    run: [cargo, test, --bin, nvs]
    tests: [one_entry_through_two_named_mounts_reads_each_name]
    timeout: 1800
  - id: names
    stage: 2
    name: "the naming check is green with queryString, name and mountName"
    run: [bun, nv, names, --check]
    timeout: 600
  - id: proofs
    stage: 3
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, request-query-and-mount-name]
    timeout: 1800
  - id: close
    stage: 4
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, request-query-and-mount-name]
    timeout: 900
---

# a request reads its raw query string, and a mount can carry a name

## Why

**No member returns the query string as it arrived.** `Core\Request::queryParameter`,
`queryParameters` and `queryParametersAs` (`crates/nvs-stdlib/src/request.rs:259`, body at `:2554`)
parse the query once per request through `uri::parse_query` (`crates/nvs-stdlib/src/uri.rs:3486`).
A plain name sent twice keeps its last value (`uri.rs:159`, `:3449`). A program that signs a URL,
forwards a query to another service or logs it needs the text as it arrived, and has no way to get it.

**A program cannot tell which of two mounts of one entry file a request came through.** An
application is its entry file (`rule:config/an-application-is-its-entry-file-path`), so one entry
file mounted at two prefixes shares every `[[app]]` block. `Core\Request::mount()` returns the prefix
and the captures (`rule:routing/a-request-reads-its-mount`). A prefix is deployment text that changes
with the URL, so a program that compares it breaks when the URL changes.

## Standing decisions

**`Core\Request::queryString(): tainted string`.** It returns the text after the first `?` of the
request target, exactly as it arrived: percent-encoded, not decoded, `+` not turned into a space. A
target with no `?` and a target that ends in `?` both return `""`. The text is `tainted`, as every
request field is (`rule:security/tainted-sources`). A plain name sent twice keeps last-wins in
`queryParameter`, unchanged. `queryString` is the way to read every value.

- **Cost.** One string copy per call, no parse. A request that does not call it pays nothing.
- **Row.** Beside `queryParameter` at `request.rs:259`, with its reference card, its body and its
  `address()` arm (`docs/agent/conventions.md` § *A `Core` member — the five edits*).
- **No request.** It throws as every reader of the class does
  (`rule:security/request-state-throws-in-an-isolate`).

**`[[server.mount]]` takes an optional key `name`.** It is operator-written, so it is a plain
`string` and not `tainted`. The checks run at boot and at every reload, where the mount rows are
expanded (`crates/nvs-config/src/mount.rs:240` to `:275`), and a failed check refuses the boot or the
reload as every mount check does, naming the block:

- **The grammar.** After expansion, a name is ASCII letters, digits and `_`, and does not start with
  a digit. Anything else is refused, naming the block and the name.
- **Captures.** A scanned mount may write `{1}` and `{1:lower}` in `name`, on the same rule `origin`
  uses (`rule:routing/an-origin-is-per-mount-and-checked-at-boot`). `name` joins the loop over
  templates at `mount.rs:256`.
- **Unique.** Two expanded rows with one name are refused, naming both blocks. A `scan` block whose
  `name` has no capture is refused when its glob matches more than one entry, because every row would
  have that name.
- **Stored.** `Mount` (`crates/nvs-config/src/tree.rs:1744`) gains `name: Option<String>`, and
  `Mounted` (`mount.rs:57`) gains the expanded `name: Option<String>`.
- **Cost.** One string per mount row, fixed at boot and at each reload. Nothing per request.

**`Core\Request\Mount::name(): ?string`.** It returns the expanded name of the mount the request came
through, and `null` for a mount with no `name`. `Core\Test::request` takes a new option
`mountName: ?string`. A `mountName` without a `mount` throws `LogicError`, as `captures` without a
`mount` does.

**A mount still carries no policy.** `name` says which door a request came through, and the program
decides what that means. Two other homes for per-mount policy are declined. Each gets a bullet in
the Declined list of `rule:http-server/a-mount-carries-no-policy`:

- **`[server.mount.settings]`**, settings written on a mount. It is a second home for what the
  `[[app]]` block owns.
- **`[[app]] mount = "..."`**, an `[[app]]` block keyed on a mount. `nvs run` has no mount, so
  `nvs run` and `nvs serve` would see different applications for one entry file.

**The rules.** `docs/rules/http-server/a-mount-carries-no-policy.md:1`: the closed key set gains
`name`, with one paragraph on its checks and its cost, and the two Declined bullets.
`docs/rules/config/a-mount-routes-and-an-app-block-sets-policy.md:1`: the key list names `name`.
`docs/rules/routing/a-request-reads-its-mount.md:1`: three facts, and `name()` is the
operator's plain text. `docs/rules/security/tainted-sources.md:29`: `queryString` is a source.
`bun nv rules --render` after each.

**The `mount-name-config` tests live in `crates/nvs-config/tests/mount.rs`.** Every other mount
test is there, with its in-memory `Fake` disk, so the check runs `cargo test --test mount` and not
`cargo test --lib`. A second fake disk in `src/mount.rs` would only copy that one.

**`Inbound::set_mount` takes the name as its third argument**, beside the prefix and the captures,
because the three are one row and one call writes them all. `nvs run --request` (the `.nvst` wire
format) passes `None`: a case file has no mount name, and `Core\Test::request`'s `mountName` covers
the tests.

**Website.** `website/src/data/changes.json` entries: `new` `Core\Request::queryString`, `new`
`Core\Request\Mount::name`, `changed` `Core\Test::request` (the option `mountName`), and `changed`
`directive:server` (the key `name`).

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `request.rs`'s `queryString` row and body. Stage 2 owns `nvs-config` and the
`Mount` class rows in `request.rs`, so it runs after stage 1. This goal shares no file with
`reflect-payload-values`, `derive-gaps` or `db-time-and-schema`, so it may run as a side goal beside
any of them.

## Stages

### 1. Core\Request::queryString returns the raw text after the question mark

- [x] `tests/conformance/core/a-request-reads-its-raw-query-string.nvst:1`: through
  `Core\Test::request`, a query with a percent-encoded byte, a `+`, a name sent twice, an empty query
  after `?` and no `?` at all. It shows that `queryParameter` keeps the last value of the name sent
  twice. Written first.
- [x] `crates/nvs-stdlib/src/request.rs:259` and `:2554`: the row, the reference card, the body and
  the `address()` arm. `rule:security/tainted-sources`.
- [x] `crates/nvs-stdlib/src/request.rs:157`: the module doc's cost section names `queryString`.
- [x] `docs/rules/security/tainted-sources.md:29`: `queryString` beside `queryParameter`. Then
  `bun nv rules --render`.

### 2. a [[server.mount]] block takes an optional name, checked at boot, and a request reads it

- [x] `crates/nvs-config/src/tree.rs:1744` and `crates/nvs-config/src/mount.rs:57`: the two fields.
  `crates/nvs-config/src/mount.rs:256`: expansion and the grammar check. The uniqueness check beside
  the `canonical` check at `mount.rs:163`. The four tests of the `mount-name-config` check in
  `crates/nvs-config/tests/mount.rs`, beside every other mount test, run once by name.
  `rule:http-server/a-mount-carries-no-policy`.
  - [x] `Mount::name` and `Mounted::name`, every `Mounted` literal in the tree given `name: None`.
  - [x] `shape` reads `name` as a template and judges a literal name; `mounted` judges the expanded one.
  - [x] `check` refuses two `entry` blocks with one name; `expanding` refuses two rows with one name.
  - [x] The four tests, green with `cargo test --test mount`.
- [x] `crates/nvs-config/src/default.toml:767`: `#name = "shop"` with one comment line.
- [x] `crates/nvs-stdlib/src/request.rs:1189`: `Core\Request\Mount::name` beside `prefix`, with its
  card. The option `mountName` on `Core\Test::request`, with its card.
  `tests/conformance/core/a-request-reads-the-name-of-its-mount.nvst:1`.
  `rule:routing/a-request-reads-its-mount`.
  - [x] `Inbound::set_mount` and `InboundSpec::set_mount` take the name; `nvs_server::mount::carry` passes it.
  - [x] The `name` row, card, body and `address()` arm; the third slot in `instance.rs`'s `SLOT_TYPES`.
  - [x] `mountName`, the 14th argument of `Core\Test::request`, with its card and its `LogicError`.
  - [x] The conformance case, green.
- [x] `crates/nvs-cli/src/serve.rs:7960`: `one_entry_through_two_named_mounts_reads_each_name` beside
  the mount tests, run once with `cargo test --bin nvs -- one_entry_through_two_named_mounts`.
- [x] `bun nv names --check` is green.
- [x] `docs/rules/http-server/a-mount-carries-no-policy.md:1`,
  `docs/rules/config/a-mount-routes-and-an-app-block-sets-policy.md:1` and
  `docs/rules/routing/a-request-reads-its-mount.md:1`: the text of § *The rules*, then
  `bun nv rules --render`.

### 3. every new member and key has its feature proofs, and the website says what changed

**Split:** two writing subagents, one for `Core\Request::queryString` and one for
`Core\Request\Mount::name`, each in its own folder. None of them builds, and the session builds once
they both end. The session writes the rest.

- [x] For `Core\Request::queryString` and `Core\Request\Mount::name`: `about.md`, three examples,
  one bench with its growth, one attack and the tests from Novis and from Rust, at the paths
  `bun nv proofs --id '<feature>'` prints. `rule:testing/feature-proofs`.
  - [x] the two folders, by two writing subagents
  - [x] a Rust test for each in `request.rs`, run once by name
  - [x] every example and attack run green under `proofs --only ... --run`
- [x] For `Core\Test::request` and `directive:server`: what `bun nv proofs --id '<feature>'` names as
  owed for the new option and the new key.
  - [x] `Core\Test::request`'s card reviewed, and its `about.md` names `mountName`
  - [x] the mount key belongs to `tools:server/mounts-which-file-answers-a-request`, and the four
    config tests credit it with `// covers:`
- [x] Each page `bun nv site --check stale` names after the change, reread and stamped with
  `bun nv site --stamp`.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal request-query-and-mount-name`, and every proof it names is written.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done, and every check each named was run once and is green. Stage 3 wrote
both new methods' folders, a Rust test for each in `request.rs` (run once, green), the four
`changes.json` entries and every stamp. The mount key's entry names
`tools:server/mounts-which-file-answers-a-request`: `directive:server`'s behaviour hash does not
read the mount tests, so the four `name` tests in `crates/nvs-config/tests/mount.rs` carry
`// covers:` for it. `queryString`'s card no longer points at `Core\Uri::parseQuery` for a name
sent twice, because `parseQuery` keeps the last value. `Core\Request::mount`, `path` and
`Mount::captures`/`prefix` have `unseen` records, because only their tests moved. The 72 stale perf
figures are measured again at unit 3.4 ns. `proofs --gate --goal`, `site --check stale`, `changes`
and `review` are green, and clippy is clean.

The nightly run 48605834825 is the one already triaged: each red job has a fixing commit after it.
If asan stops again after `deferred::tests::a_throwing_after_response_callable_logs_what_it_printed`,
look at `crates/nvs-runtime/src/deferred.rs:711`–`:889`.

No test should go red.

### Next

Stage 4, the close: this goal is not the chain's full gate, so a build, clippy and
`bun nv close --goal request-query-and-mount-name`, with each red it names fixed. Then move any
decision only the goal's prose holds into a rule or module doc, delete the goal file and claim
`DONE`. The two new `.nvst` cases are
`tests/conformance/core/a-mounts-name-is-plain-text-from-the-same-mount-as-its-captures.nvst` and
`tests/conformance/core/a-request-query-string-keeps-a-second-question-mark-and-throws-without-a-request.nvst`.
`benches/members/core/Request-Mount/name.nvs` measures the `null` path, because a `.nvsr` request
file cannot set a mount name.

### Backlog
