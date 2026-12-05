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

Stages 1, 2 and 3 are done. `bun nv close --goal option-marks` is green.

Stage 3's last session fixed every newcomer-review finding on the 12 help cards. The 9 Http
Client cards, Process `run` and `spawn`, and Mail `send` were reread and stamped. Their pages and
question lists were stamped too. The Process `$path` text said `PATH` is not searched. The runtime
does search it for a bare name (`nvs_config::capability::bare_program`), so the text now says so.
`openSocket` now lists the `TimeoutError` and `IOError` that `transport::upgrade` throws. The 38
stale perf records (Process, Http, Http Client, Response, TlsInfo, Part and Identity members) were
measured again with `bun nv proofs --record-perf --group <class>`. That took about 25 minutes.

The nightly reds (run 47514315830 on 9967a08c26) predate their fixes: wasmtime 50.0.4
(4dd94ddd91), the yanked `pin-project-lite` (a49dedda78), and later nvs-lsp and Pdf commits.

### Next

Stage 4: the goal's gate. Run the check the pack names for this stage. At a close, that is the
build, clippy, and the goal's own case by name:
`bun nv suite tests/conformance/ --case tests/conformance/core/an-option-carries-the-mark-its-row-declares.nvst`.
At a full gate, start `looper verify` in the background.

Tests that may go red at stage 4:
- `nvs-types` `a_sink_names_the_launderers_of_its_own_class`, which now sees the new Http sinks.
- Any conformance or hostile case that passes a tainted value to a neutral, launder or contagious
  option and expects a refusal.
- A help or `nvs agent show` snapshot test that holds the old text of an Http, Process or Mail card.

### Backlog

Nothing.
