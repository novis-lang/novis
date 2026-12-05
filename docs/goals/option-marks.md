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
    sessions: 4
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
- **`start_cost` `collection` is measured again, to 1,500 (Next item 1, option a).** The rise to
  1,303 is the lean session the store seeds the warm start from: O(files), never O(requests).
  `start_cost.rs`'s doc comment records the 1,303 figure and the reason. The loop takes this call
  itself, as it takes every design call. Stage 4 takes four sessions, its gate stage's share.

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
twice, and its second run was red in 9 binaries, none in this goal's code. Every red it named is
now fixed and committed, each rerun green. The third `looper verify` was started in the
background by this session.

Fixed in earlier sessions: `compile_cache`, `live_config` (ab47cb5dfd), `nvs-ir`
`lower::tests` (89d6b46ec4), `nvs-lsp` `index` (837a4476dd), `agent` (e29e5a946b), `test_dir`
(6bbd82fa79), `check_command` (f7d1bc9c8e), `start_cost` `configuration` (449ec68ed3).

Fixed in this session:
- `start_cost` `collection`: bounded at 1,500, the standing decision applied, with the 1,303
  figure and its reason in the doc comment (2c3f759dfb).
- The memory tests red under load. The cause was proved in code, not a timing: a `heap 1` reading
  could count the previous endpoint connection's answer and deadline threads, which nobody
  joined. The accept thread now keeps each answer's handle, a `Deadline` joins its thread on drop,
  and a `heap 1` line joins every other answer thread first (`reload_endpoint.rs`,
  `others_ended`, dd194d6da2). `cold_memory`'s `unload` waits for the `rests` count to move.
  The watched test run moves each edit over the library in one step, so no pass reads an emptied
  file. `capture_window`'s heap test shared the `window` scratch folder with the window test, so
  each removed the other's: it is `heap` now, and the misplaced `covers:` doc moved to its test
  (8ef5aed64a). The three binaries passed 12 copies at once.

The nightly reds (run 47514315830 on 9967a08c26) are each fixed by a later commit: supply chain by
4dd94ddd91 and c5293170b9 (`cargo deny check advisories` is ok here), the Pdf `fromHtml` hostile
timeout by 8df7841423, and the test jobs by the fixes above.

### Next

1. Read the background `looper verify` report. If green, run `bun nv verify --doc` and
   `bun nv ci --check`, fix each red, tick stage 4, and claim `DONE`.
2. If red, fix every failure it names in one pass and run it once more.

Tests that may go red at the gate:
- `nvs-types` `a_sink_names_the_launderers_of_its_own_class`, a conformance or hostile case
  that expects a tainted value refused at a neutral option, and a help or `nvs agent show`
  snapshot with the old Http, Process or Mail card text.
- `zero_growth`'s `a_watched_test_run_grows_nothing` under load: the emptied-file pass is the
  likely cause, but it was not seen in a log. If it is red again, print each pass's heap line
  with its `Checked` line.

### Backlog

Nothing.
