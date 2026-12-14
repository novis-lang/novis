---
looper: 1
title: "a Value's reference is released by its handle's drop, never by hand outside the runtime"
summary: "Reached when nvs-runtime has OwnedValue, a 16-byte handle whose drop releases and whose clone retains, every production and test caller in nvs-stdlib, nvs-host, nvs-cli, nvs-codegen's tests and nvs-db counts references through it or a typed handle, Value::release and Value::retain are private to nvs-runtime, and every member the baseline lists takes exactly the reference steps it took before."
context: [crates/nvs-runtime/src/value.rs, crates/nvs-runtime/src/owned.rs, docs/rules/errors/helper-abi.md]
stages:
  - id: 1
    title: the rule, OwnedValue, and the baseline of reference steps
    status: done
    context: [crates/nvs-runtime/src/budget.rs, crates/nvs-runtime/src/abi.rs, crates/nvs-runtime/src/release.rs, docs/agent/doc-style.md]
  - id: 2
    title: the stdlib files with five or more hand-counted production sites use OwnedValue
    status: done
    context: [crates/nvs-stdlib/src/arr.rs]
  - id: 3
    title: every other production caller in nvs-stdlib, nvs-host and nvs-db uses OwnedValue
    status: done
    context: [crates/nvs-host/src/group.rs, crates/nvs-db/src/pg.rs]
  - id: 4
    title: the eleven largest stdlib test modules use OwnedValue
    status: done
  - id: 5
    title: every other test outside nvs-runtime uses OwnedValue
    status: open
  - id: 6
    title: Value::release and Value::retain are private to nvs-runtime
    status: open
    context: [tools/nv/cmd/lints.ts]
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: owned-value
    stage: 1
    name: "an OwnedValue is 16 bytes, its drop releases once, its clone retains once, and into_raw hands the reference on with no step"
    run: [cargo, test, --test, owned_value]
    tests: [a_handle_is_sixteen_bytes, a_dropped_handle_releases_its_reference_once, a_cloned_handle_retains_once, into_raw_hands_the_reference_on_without_a_step, a_scalar_handle_takes_no_step]
    timeout: 1800
  - id: reference-steps
    stage: 1
    name: "every member the baseline lists takes exactly the retains and releases it took before the conversion, on its normal path and on its throw path"
    run: [cargo, test, --test, reference_steps]
    tests: [every_listed_member_takes_its_baseline_reference_steps]
    timeout: 1800
  - id: steps-are-private
    stage: 6
    name: "Value::release and Value::retain are visible only inside nvs-runtime"
    run: [cargo, test, --test, owned_value]
    tests: [value_reference_steps_are_private_to_the_runtime]
    timeout: 1800
  - id: close
    stage: 7
    name: the goal-end checks are green
    run: [bun, nv, close, --goal, values-own-their-references]
    timeout: 900
---

# a Value's reference is released by its handle's drop, never by hand outside the runtime

## Why

`Value` (`crates/nvs-runtime/src/value.rs:49` onward) is `Copy`, and a string, array or object value
owns one reference that its holder must give back with `unsafe { value.release() }`
(`value.rs:1078`). Nothing in the type system says who owns a copy, so every way out of a function,
the `?` on a throw path included, has to release by hand what the normal path releases. The typed
handles already own their reference structurally: `NvsStr`, `NvsArray` and `NvsObj` retain in
`Clone` and release in `Drop` (`string.rs:2031`, `array.rs:3114`, `object.rs:5389`), and the owning
form of `nvs_helper!` made the subject protocol structural (`owned.rs:1`). The untyped `Value` is
the one place left where a forgotten release is a leak and an extra one is a use-after-free.

Measured at `9e544353c2`, by a line count of `.release()` and `.retain()` calls split at each
file's `#[cfg(test)]`:

| Crate | Production release / retain | Test release / retain |
|---|---|---|
| `nvs-stdlib` | 106 / 150 | 1,085 / 43 |
| `nvs-runtime` | 76 / 32 | 54 / 3 |
| `nvs-host` | 10 / 1 | 1 / 0, plus 24 in `tests/` |
| `nvs-cli` | 0 / 0 | 14, plus 5 in `tests/accept_share.rs` |
| `nvs-codegen` | 0 / 0 | 3 in `tests/` |

`nvs-db` forbids `unsafe`, so it cannot release a `Value` at all. It leaks one on purpose in a test
(`crates/nvs-db/src/tds/rpc.rs:1088`), avoids building string rows in two more tests
(`pg.rs:8093`, `mysql.rs:7442`), and shapes its array decoder around the wall (`pg.rs:1989`). A safe
owning handle removes that wall.

The user asked for a way to write Novis where this class of mistake cannot be made, and chose this
over a new implementation language: the compiler, not the author, puts the release on every path.

## Standing decisions

**The handle is `nvs_runtime::OwnedValue`, in `crates/nvs-runtime/src/value.rs`, re-exported at the
crate root.** `#[repr(transparent)]` over `Value`, so it is 16 bytes, and neither `Copy` nor
`Clone`-by-bits. Its surface, and nothing more:

- `Drop` releases the reference through `crate::release::release_value`. A scalar's drop is the
  same no-op `release_value` already is.
- `Clone` retains once.
- `From<NvsArray>` and `From<NvsObj>` are safe: a typed handle owns exactly one reference, and the
  conversion moves it. A string handle has no `From`: `bytes(NvsStr)` is safe, and `str(NvsStr)` is
  listed in `clippy.toml` beside `Value::str`, because a `From<NvsStr>` would make text from bytes
  past `rule:types/string-is-utf8`'s audit. Security outranks the shorter surface.
- Safe constructors for what owns nothing or owns a fresh reference: `null`, `bool`, `int`, `uint`,
  `float`, and `text(&str)`. `OwnedValue` also implements `Debug` through `Value`'s.
- `unsafe fn from_raw(value: Value) -> OwnedValue` is the one adoption point. Its obligation is the
  one `Value::release` states today: the caller owns exactly this reference.
- `unsafe fn retained(value: Value) -> OwnedValue` replaces `Value::retain`. Its obligation is the
  one `Value::retain` states today: the value is live. A retain stays an `unsafe` block, and its
  release becomes the drop.
- `fn into_raw(self) -> Value` is safe: handing a reference on can leak, never free twice. A helper
  body returns `Ok(handle.into_raw())`.
- `fn get(&self) -> Value` gives a borrowed copy for a call that borrows. Once stage 6 lands, code
  outside the runtime cannot release that copy.

Safe default if the implementation forces otherwise: keep this name and this surface, and add a
method only where a stage cannot finish without it, recording it in the rule.

**`HelperResult` and the helper ABI do not change.** `nvs_helper!` keeps writing a `Value` through
`out`, so no compiled code, symbol or codegen path changes. Declined: `HelperResult` over
`OwnedValue`, which touches all 1,275 `nvs_helper!` bodies for no step saved.

**The conversion does the same work at the same point.** A release becomes a drop at the same
point: where the release came before the end of the scope, the converted code writes `drop(handle)`
there, so no value is held longer than today. The check `reference-steps` proves the counts with
`nvs_runtime::budget::refcount_calls` (`budget.rs:1562`), which compiles to nothing in a release
build. What it spends: nothing per request and nothing per task. The handle inlines to the same
`release_value` call, and the release binary's work is unchanged. A converted site that cannot keep
its count stays hand-written with its reason, and the rule names it.

**A site that holds a typed value uses the typed handle.** `OwnedValue` is for a value whose kind is
not known at that point. Where a site already knows it has a string, array or object, it converts to
`NvsStr`, `NvsArray` or `NvsObj`, which carry the same guarantee and a typed API.

**The runtime's own counting stays by hand.** The 76 production releases and 32 retains inside
`crates/nvs-runtime/src` are the audited core: primitives compiled code calls
(`rule:errors/helper-abi`), the release paths themselves, and the object and array internals, under
Miri and ASAN. Converting them is not this goal. The runtime's unit tests may keep the raw calls,
because `pub(crate)` still reaches them.

**Out of scope, and a candidate for a later goal:** the other adoption points, which are typed and
already audited: `NvsArray::from_raw` and `NvsObj::from_raw` (87 sites), a class descriptor's
liveness (`the caller owes the liveness of a descriptor`, 24 sites), and slot reads. This goal does
not touch them.

**`nvs-db` frees what it builds.** Its tests release their values through `OwnedValue`, the leaked
value in `tds/rpc.rs:1088` is dropped, and every comment that cites the wall (`pg.rs:1864`,
`pg.rs:1989`, `pg.rs:8093`, `mysql.rs:7442`, `tds/rpc.rs:1088`) is rewritten as a whole. The decoder's
decode-then-allocate shape stays: it also keeps the type map testable without an allocator, and the
array pre-pass does less work on a column that fails. Because the crate forbids `unsafe`, it cannot
adopt a `Value` through `from_raw`, so each driver's `into_value` and its `decode` (`PgColumn::decode`,
`mysql::decode`, `tds::decode_column`) return `Option<OwnedValue>`, built with the safe constructors.
`nvs-stdlib`'s `db/column.rs` takes `into_raw()` of it. That needed one method the surface lacked,
`OwnedValue::decimal`, which owns nothing like `float`, and the rule lists it. Declined: an
`into_owned` beside `into_value`, which is two constructors for one value.

**Lowering the `unsafe` count is not the aim**, and `tools/nv/cmd/lints.ts:35` stays true. The aim
is that a missing release on a way out does not compile into a leak or a double free. Stage 6
rewrites `nvs-stdlib`'s `UNSAFE_CRATES` reason (`lints.ts:86`), because "retains and releases the
runtime's reference-counted values" stops being what that crate does.

**The rule is `docs/rules/security/a-rust-caller-owns-a-value-through-its-handle.md`.** A
use-after-free in a helper is request isolation lost, which is why it is a security rule. It states
the handle, the one adoption point, the same-work guarantee and its count, what stays by hand in the
runtime, and its Declined list: a new implementation language for Novis, `HelperResult` over
`OwnedValue`, making `Value` non-`Copy` (every compiled-code interchange and 269k lines of stdlib for
the same guarantee at the boundary), and a runtime wrapper that checks liveness on every call.

**Lanes.** Stages 2 to 5 touch the same files, since one `.rs` file holds both its production code
and its test module, so they run in order. Stage 2's and stage 3's file sets are disjoint from each
other, and so are stage 4's and stage 5's, but each pair still runs in order to keep one build per
session.

**The goal moves no feature,** so it has no proofs check and owes the website nothing.

## Stages

### 1. the rule, OwnedValue, and the baseline of reference steps

**Split:** none, one session. The baseline test is written and its numbers pinned before any site is
converted, so this stage converts nothing.

- [x] `docs/rules/security/a-rust-caller-owns-a-value-through-its-handle.md:1`: the rule, from this
  file's standing decisions, added the way `docs/agent/doc-style.md` says. Then `bun nv rules
  --render` and `bun nv rules --check` are green.
- [x] `crates/nvs-runtime/src/value.rs:1089`: `OwnedValue` with exactly the surface the standing
  decision lists, its doc comment pointing to the rule, and its re-export in
  `crates/nvs-runtime/src/lib.rs`. `Value::release`'s and `Value::retain`'s doc comments
  (`value.rs:1021`, `:1078`) say to use `OwnedValue` outside the runtime.
- [x] `crates/nvs-runtime/tests/owned_value.rs:1`: the five tests the check `owned-value` names, each
  reading `nvs_runtime::budget::refcount_calls` and `retain_calls` around the step it tests. Run
  once: `cargo test --test owned_value`.
- [x] `crates/nvs-stdlib/tests/reference_steps.rs:1`: `every_listed_member_takes_its_baseline_reference_steps`
  calls two members from each of `arr.rs`, `reflect.rs`, `request.rs`, `router.rs`, `objmap.rs`,
  `html.rs`, `io.rs`, `xml.rs`, `uri.rs` and `regex.rs` through `nvs_runtime::call(<member>::HELPER, ..)`:
  one whose production body releases or retains on its normal path, and one called with arguments
  that make it throw after it took a reference. Each row pins the `refcount_calls()` and
  `retain_calls()` deltas of one call, measured now on the unconverted tree. A failure names the
  member and both counts. Run once: `cargo test --test reference_steps`.

### 2. the stdlib files with five or more hand-counted production sites use OwnedValue

**Split:** three writing subagents on disjoint files, then the session builds once. Each converts
only the code above its file's `#[cfg(test)]`, by the standing decisions, and leaves an `unsafe`
retain with its reason. (a) `arr.rs` (36), `heap.rs` (14), `test.rs` (12), `script.rs` (7),
`identity_store.rs` (7). (b) `cli.rs` (15), `reflect.rs` (14), `request.rs` (10), `router.rs` (8),
`objmap.rs` (8). (c) `html.rs` (8), `io.rs` (7), `xml.rs` (6), `uri.rs` (6), `regex.rs` (5),
`command.rs` (5), `byte_source.rs` (5). All under `crates/nvs-stdlib/src/`.

- [x] Group (a): `crates/nvs-stdlib/src/arr.rs:1`, `heap.rs:1`, `test.rs:1`, `script.rs:1`,
  `identity_store.rs:1` have no production `.release()` call on a `Value`.
- [x] Group (b): `crates/nvs-stdlib/src/cli.rs:1`, `reflect.rs:1`, `request.rs:1`, `router.rs:1`,
  `objmap.rs:1` have none.
- [x] Group (c): `crates/nvs-stdlib/src/html.rs:1`, `io.rs:1`, `xml.rs:1`, `uri.rs:1`, `regex.rs:1`,
  `command.rs:1`, `byte_source.rs:1` have none.
- [x] `cargo build` and `cargo clippy --all-targets -- -D warnings` are green, and
  `cargo test --test reference_steps` is green with its pinned numbers unchanged.

### 3. every other production caller in nvs-stdlib, nvs-host and nvs-db uses OwnedValue

**Split:** an `Explore` subagent first lists every file under `crates/nvs-stdlib/src` and
`crates/nvs-host/src` with a production `.release()` or `.retain()` on a `Value` that stage 2 did not
cover, as `path:line` lines. At `9e544353c2` that was about 45 stdlib files with one to four sites
each, `http/stream.rs`, `task.rs`, `socket.rs`, `cursor.rs`, `channel.rs` and `out.rs` among them,
and `nvs-host/src/group.rs` (7), `blocking.rs` (3) and `isolate.rs` (1). Then up to four writing
subagents on disjoint file sets. `nvs-db` is the session's own slice.

- [x] Every stdlib file on the list has no production `.release()` call on a `Value`.
- [x] `crates/nvs-host/src/group.rs:1`, `blocking.rs:1` and `isolate.rs:1` have none.
- [x] `crates/nvs-db/src/tds/rpc.rs:1088` drops its value, and `pg.rs:8093` and `mysql.rs:7442`
  assert the string and bytes rows they skipped. Each comment the `nvs-db` standing decision names is
  rewritten as a whole.
- [x] `cargo build` and `cargo clippy --all-targets -- -D warnings` are green, and
  `cargo test --test reference_steps` is green with its pinned numbers unchanged.

### 4. the eleven largest stdlib test modules use OwnedValue

**Split:** writing subagents on disjoint files, then the session builds once. Each converts the test
module below its file's `#[cfg(test)]`: a value a test built is an `OwnedValue` or a typed handle,
and the hand release goes. (a) `reflect.rs` (130). (b) `http.rs` (117). (c) `cli.rs` (71), `ast.rs`
(23). (d) `io.rs` (47), `arr.rs` (44). (e) `html.rs` (44), `regex.rs` (36). (f) `uri.rs` (33),
`request.rs` (31), `process.rs` (27). All under `crates/nvs-stdlib/src/`.

- [x] Groups (a) to (f): each named file's test module has no `.release()` call on a `Value`.
- [x] `cargo build` and `cargo clippy --all-targets -- -D warnings` are green. The converted test
  modules run once, because this stage rewrote them: `bun nv verify --fast -p nvs-stdlib`.

### 5. every other test outside nvs-runtime uses OwnedValue

**Split:** an `Explore` subagent first lists every file left with a `.release()` or `.retain()` on a
`Value` outside `crates/nvs-runtime/src`, as `path:line` lines. At `9e544353c2` that was about 60
stdlib test modules, `crates/nvs-host/tests/deferred.rs` (8) and `limits.rs` (16),
`crates/nvs-cli/tests/accept_share.rs` (5) and `crates/nvs-cli/src`'s test modules (14), and
`crates/nvs-codegen/tests/hidden_slot.rs`, `objects.rs` and `strings.rs` (1 each). Then writing
subagents on disjoint file sets of about ten files each.

- [ ] Every file on the list has no `.release()` or `.retain()` call on a `Value`.
- [ ] `cargo build` and `cargo clippy --all-targets -- -D warnings` are green.

### 6. Value::release and Value::retain are private to nvs-runtime

- [ ] `crates/nvs-runtime/src/value.rs:1021` and `:1078`: `retain` and `release` are `pub(crate)`.
  Every site the compiler then names outside the runtime is converted. A runtime macro expanded in
  another crate that needs a step calls a `#[doc(hidden)] pub` runtime function, never these.
- [ ] `crates/nvs-runtime/tests/owned_value.rs:1`: `value_reference_steps_are_private_to_the_runtime`
  reads `value.rs` and fails if either signature is `pub` without `(crate)`. Run once:
  `cargo test --test owned_value`.
- [ ] `tools/nv/cmd/lints.ts:86`: `nvs-stdlib`'s `UNSAFE_CRATES` reason no longer says it retains and
  releases values by hand. It names the retains it still takes and the typed adoption points.
  `bun nv lints --check` is green.
- [ ] The rule fragment names every site that stayed hand-written, with its reason, or says there is
  none. `bun nv rules --check` is green.
- [ ] Website: this goal moves no feature, so it owes no page, card or `changes.json` entry.

### 7. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 4 are done. `OwnedValue` is in `crates/nvs-runtime/src/value.rs`, and its rule is
`docs/rules/security/a-rust-caller-owns-a-value-through-its-handle.md`. No production code in
`crates/nvs-stdlib/src` or `crates/nvs-host/src` calls `.release()` or `.retain()` on a `Value`.
The test modules of the eleven stage-4 files (`reflect`, `http`, `cli`, `ast`, `io`, `arr`, `html`,
`regex`, `uri`, `request`, `process`) have none either. Build, clippy, `bun nv verify --fast -p
nvs-stdlib`, the eleven modules' unit tests and `cargo test --test reference_steps` are green.

`crates/nvs-stdlib/tests/conformance_coverage.rs`'s `head` now ends a `Fault::` call's message
window at the call's closing parenthesis (`call_end`). Stage 3's `#[expect]` reason in `socket.rs`
`method_program` had been read as the message of the `Fault::thrown_as` above it.

Shapes stages 5 and 6 reuse:

- A release before the scope's end is `drop(handle)` there. A lone release is
  `drop(unsafe { OwnedValue::from_raw(v) })` under its `#[expect]`.
- A test module with many adoptions has a local `fn owned(Value) -> OwnedValue` holding its one
  `from_raw` (`html.rs`, `regex.rs`, `cli.rs`). An argument array is `[OwnedValue; N]`, passed as
  `owned.each_ref().map(OwnedValue::get)` (`io.rs`, `uri.rs`).
- A retain that hands a reference on is `unsafe { OwnedValue::retained(v) }.into_raw()`, or
  `handle.clone().into_raw()`.
- `reflect.rs`'s tests only adopt at the old release point: `drop(OwnedValue::from_raw(x))` in the
  existing `unsafe` block. That is enough for stage 6, which needs only that no test calls
  `Value::release`.

### Next

Stage 5, split as its `**Split:**` line says. First an `Explore` subagent lists every file outside
`crates/nvs-runtime/src` with a `.release()` or `.retain()` on a `Value`, as `path:line` lines.
Then writing subagents work on disjoint sets of about ten files each, and the session builds once.
The brief this session gave its subagents worked: the handle's surface, the shapes above, drop
before the `Ctx` or class table a value depends on, remove each `#[expect(unsafe_code)]` whose
block went, Edit tool only, no cargo.

- [ ] `crates/nvs-host/tests/limits.rs:1`: it and every other file the list names have no
  `.release()` or `.retain()` on a `Value` (`deferred.rs`, `crates/nvs-cli/tests/accept_share.rs`
  and `crates/nvs-codegen/tests/objects.rs` among them).
- [ ] `crates/nvs-runtime/src/value.rs:1087`: nothing outside the runtime still calls this
  `release`, and `cargo build` and `cargo clippy --all-targets -- -D warnings` are green.

Expected red: none.

### Backlog
