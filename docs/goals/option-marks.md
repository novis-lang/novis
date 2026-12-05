---
looper: 1
title: An option's mark is read like a parameter's
summary: "Reached when a Core member's option checks a tainted value by the mark its CoreOption row declares, exactly as a positional parameter does, so Core\\Mail::send's cc, bcc and replyTo take a tainted address; every option row's mark is audited, each option whose value must stay untainted is a sink and still refuses, no contagious option admits a tainted value its result does not carry, and the rule says so."
context: [crates/nvs-types/src/expr/args.rs, crates/nvs-stdlib/src/registry.rs, docs/rules/security/unclassified-parameter-refuses-tainted.md]
stages:
  - id: 1
    title: every option row's mark is audited, and the ones that must refuse are sinks
    status: done
    context: [crates/nvs-stdlib/src/]
  - id: 2
    title: the checker reads an option's mark
    status: done
    context: [crates/nvs-types/src/expr/quals.rs, tests/conformance/core/]
  - id: 3
    title: the help, the changelog and the website
    status: done
    context: [website/src/data/changes.json, docs/agent/prose.md]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: option-marks
    stage: 2
    name: "a tainted cc, bcc and replyTo compile at Core\\Mail::send, and a tainted value at a sink option does not"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/an-option-carries-the-mark-its-row-declares.nvst]
    timeout: 1800
---

# An option's mark is read like a parameter's

## Why

`check_options_arg` checks an option's value against its declared type alone, and never reads the mark
its `CoreOption` row declares (only `Sink` adds help text). So every option refuses a tainted value,
whatever its row says. `Core\Mail::send`'s `cc`, `bcc` and `replyTo` refuse a tainted address, though
`send` checks every address and its `to` parameter takes one. A sign-up form or a queued job that copies
somebody in cannot compile without `Core\Taint::assertTrusted`, which is meant only for places that have
no check. The marks were never enforced, so about 88 option rows carry a non-sink mark nobody tested.

## Standing decisions

The user's call (2026-11-30): fix the cause, not Mail alone. Reading the mark is the cause.

The session's calls, each with its fallback:

- **Every option row is audited before the checker reads any mark.** Reading first would open each
  wrongly marked option at once. The fallback for a row nobody can classify is `Sink`, which keeps
  today's behaviour.
- **These options were named as must-refuse by the audit that found the bug, and are written `Sink`**
  unless the audit shows a check in the member that makes a tainted value safe: `Core\Http` `connectTo`
  (a request would choose the host to connect to), the TLS `ca` option of `Http`, `Db` and `Ldap`,
  `Core\Process` `env`, `Core\Storage` `prefix`, `Core\Http` `headers` and `retryKey`, `Program` `class`,
  and the `Core\Queue` options.
- **A contagious option** (`Uri`, `Math`, `Str`, `Cli` rows) is admitted only if the result carries the
  contagion back, as a contagious parameter's does. Where the result cannot carry it, the option is a
  sink.
- **The audit (c06558480c) kept three named rows neutral, because the member checks them.** Storage
  `prefix` stays neutral: `get` and `delete` already take a tainted `key`, and a prefix reaches less.
  The Queue limits stay neutral: `[limits.hard]`, which only an operator writes, bounds each one.
  Http `tlsMinVersion` stays neutral: it can only raise the floor. `Program`'s `class` and the Db
  and Ldap `tlsCa` are not options.
- **The rule is written once**: `rule:security/unclassified-parameter-refuses-tainted`'s options sentence
  ("A mark inside an options bag is not read at all") becomes the rule that an option's mark is read as a
  parameter's.
- **Only a bag's options are read, not a shape parameter's fields.** `Db\Settings`, the Ldap settings
  and `Program`'s rows carry `Neutral` field marks stage 1 never audited, so reading them would open
  them unaudited. A shape keeps the declared-type check, and its mark names the fix only. The checker
  tells the two apart by `CoreShape::is_options_bag` (one arm, no required field), and the registry
  test `every_shape_arm_requires_a_field` holds that every shape arm has a required field.
- **An option's mark needs the call's signature.** A bag checked with none (any `check_arg` caller
  but `check_args` and the generic path) keeps the declared-type check, which refuses `tainted`. The
  fallback fails closed.

## Stages

### 1. every option row's mark is audited, and the ones that must refuse are sinks

**Split:** a read-only subagent lists every `CoreOption` with a text-carrying type and its mark, as
`file.rs:NN member option mark`. The session decides each row.

- [x] The list, with a decision per row, in the commit body.
- [x] Each row that must refuse is written `Sink` in its registry row, with a one-line reason.

### 2. the checker reads an option's mark

- [x] `check_options_arg` at `crates/nvs-types/src/expr/args.rs:1093` checks an option's value by its
  row's mark through the same path a positional parameter takes (`Admitted`, `check_arg_admitting_quals`).
  `CoreOption` is at `crates/nvs-stdlib/src/registry.rs:1076`.
- [x] The conformance case the check names: tainted `cc`, `bcc` and `replyTo` compile, and a tainted
  `connectTo` does not.
- [x] The rule fragment's options sentence is rewritten.

### 3. the help, the changelog and the website

- [x] The help of every option whose behaviour changed says so where a reader needs it, held to AGENTS.md
  § *Text an end user reads*.
  - [x] Mail `cc`, `bcc`, `replyTo` and `to` say a `tainted` address compiles, and what `tainted` is.
  - [x] No other non-sink option's desc says it refuses a `tainted` value (36 rows read).
- [x] A `website/src/data/changes.json` entry, and `bun nv site --check stale changes review` green.
  - [x] The `Core\Mail::send` entry, reviewed and stamped; `site --check changes` is green.
  - [x] `docs/examples/core/Mail/send/about.md` and `sending-mail.mdx` reread and stamped.
  - [x] The newcomer review's findings on the 12 help cards fixed, and each stamped.
  - [x] `bun nv close --goal option-marks` green.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done. `bun nv close --goal option-marks` is green. Stage 4's full gate ran
twice. The first run stopped at the build: Windows denied access to
`target/covws/.../debug/nvs.exe`, held for a moment by another job. The second run reached the
tests and was red in 9 binaries. None of the failures is in this goal's code. They come from
warm-start, autoload-features and cold-memory-returns.

Fixed and committed, each test rerun green:
- `compile_cache` (4) and `live_config` (2): the unit counters counted the `NVSC` code records
  that a8d6fa059b stores beside each program list (ab47cb5dfd).
- `nvs-ir` `lower::tests` (2): 185233c88d made a shape and plain-object read return an owned
  reference, so the snapshots lose a `retain` (89d6b46ec4).
- `nvs-lsp` `index`: 909deff2c5's `impl Indexed {` was counted as a construction site, and the
  file's `CARGO_MANIFEST_DIR` reads beside a `../../Shop` literal made the binary wide. Both
  reads now go through `nvs_repo::path` (837a4476dd).

The nightly reds (run 47514315830 on 9967a08c26) predate their fixes, each checked with
`git merge-base --is-ancestor`: wasmtime 50.0.4 (4dd94ddd91), `pin-project-lite` 0.2.19
(c5293170b9), the Pdf `fromHtml` attack's bound (8df7841423), and the nvs-lsp fixes after it
(`crates/nvs-lsp/tests/incremental.rs` and `walk.rs` failed there). The full gate reruns those tests.

### Next

Stage 4's fix pass goes on. The rest of the second run's reds, each with its diagnosed cause.
Fix them all, then run `looper verify` once more in the background:

1. **`check_command` `count_reports_file_system_work` and `an_autoloaded_file_is_resolved_once`:**
   each file now resolves its path about 4 times, where once is right. This is extra work, so fix
   the code, not the bound. 5c08d38f1b's store records call `ParseCache::key_of`
   (`crates/nvs-lsp/src/parse_cache.rs:616`). It runs `canonical_key` whenever `keys` has no entry:
   from `records::seed` (`crates/nvs-lsp/src/records.rs:153`, before any parse), from `entry()`
   (parse_cache.rs:530) and from `Surfaces` (`crates/nvs-lsp/src/file_key.rs:194`). Fix: store the
   canonical key the walk already made (`nvs_hir::requires`, requires.rs:549 and 592) on
   `SourceFile` (`crates/nvs-diagnostics/src/source.rs:73`, a `load_keyed`), and have `key_of`
   read it first. Then add `"checked"` to `count_reports_file_system_work`'s expected list, since
   74bb22c703 added that counter.
2. **`start_cost` `a_small_program_starts_within_its_counted_work`:** `configuration` made 545
   allocations against a bound of 500. 5c08d38f1b ends `config.rs`'s `grants()` with
   `cache::from_config`. With `--data`, that opens the store, and its `trust::check` runs inside
   the configuration phase. Move the store opening out of that phase, after
   `mark.end(Phase::Configuration)` in `front_end_in` (main.rs ~1425), and count it on its own.
3. **`agent` (3 tests):** docs/reference/tools/50-agents.md's `$ nvs agent find autoload`
   transcript is missing two lines that the binary prints, in this order. The first is
   `attributes#core-route-and-core-access-the-route-table` after the `statements#` line. The second
   is `server#links-between-modules` after `cli#nvs-build-compile`. Check its
   `docs/examples/tools/agents/a-worked-session/about.md` copy too. In `crates/nvs-cli/tests/agent.rs`
   at :475 and :971, the expected section text is now `autoload('./src', { prefix: 'App', code: true });`.
   :971 has doubled braces that never match.
4. **`test_dir` `a_package_class_the_program_loads_runs_no_test`:** the fixture
   `crates/nvs-cli/tests/fixtures/test-dir/loads-a-package/AppTest.nvs` gives the package
   `tests: true` and `require`s `Client.nvs`. Under 1bddcd4e01's rule, a required file keeps every
   feature. Load the package the way `nvs pkg fetch` writes it, with one code-only autoload line:
   `autoload('vendor/acme/http/src', { prefix: 'Acme\Http', code: true });`. Then fix the doc
   comment at test_dir.rs:229.
5. **`cold_memory` (2), `capture_window` and `zero_growth`:** the gate said all but zero_growth
   failed alone too, but a reader's runs alone passed all four. The suspected cause is the tests'
   rest detection. A 700 ms steady window (`cold_memory.rs:941`, `zero_growth.rs:42`) can close
   before the watch thread's pass frees memory (`script.rs:3025-3066`), and `capture_window.rs:476`
   reads twice with no wait at all. Before changing any wait, prove the cause: print `rests` and
   `live` at each reading under load. Then wait on `rests` (an event), never on a longer clock.
   If a step comes with no `rests` move, something is really kept.

Tests that may go red at stage 4:
- `nvs-types` `a_sink_names_the_launderers_of_its_own_class`, which now sees the new Http sinks.
- Any conformance or hostile case that passes a tainted value to a neutral, launder or contagious
  option and expects a refusal.
- A help or `nvs agent show` snapshot test that holds the old text of an Http, Process or Mail card.

### Backlog

Nothing.
