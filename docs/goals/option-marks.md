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
    status: open
    context: [crates/nvs-types/src/expr/quals.rs, tests/conformance/core/]
  - id: 3
    title: the help, the changelog and the website
    status: open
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

## Stages

### 1. every option row's mark is audited, and the ones that must refuse are sinks

**Split:** a read-only subagent lists every `CoreOption` with a text-carrying type and its mark, as
`file.rs:NN member option mark`. The session decides each row.

- [x] The list, with a decision per row, in the commit body.
- [x] Each row that must refuse is written `Sink` in its registry row, with a one-line reason.

### 2. the checker reads an option's mark

- [ ] `check_options_arg` at `crates/nvs-types/src/expr/args.rs:1093` checks an option's value by its
  row's mark through the same path a positional parameter takes (`Admitted`, `check_arg_admitting_quals`).
  `CoreOption` is at `crates/nvs-stdlib/src/registry.rs:1076`.
- [ ] The conformance case the check names: tainted `cc`, `bcc` and `replyTo` compile, and a tainted
  `connectTo` does not.
- [ ] The rule fragment's options sentence is rewritten.

### 3. the help, the changelog and the website

- [ ] The help of every option whose behaviour changed says so where a reader needs it, held to AGENTS.md
  § *Text an end user reads*.
- [ ] A `website/src/data/changes.json` entry, and `bun nv site --check stale changes review` green.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stage 1 is done (c06558480c). Its commit body is the audit, with one decision per row. Http
`headers`, `tlsCa`, `tlsPin`, `connectTo`, `retryIdempotencyKey` and the request `contentType`
became sinks, and so did Process `env`. Every other row keeps its mark. The checker still reads no
option mark, so nothing a program sees has changed.

The nightly reds of 9967a08c26 are fixed or already green on this head (8df7841423). Only the Pdf
`fromHtml` attack needed a fix: it now states a 30 s bound.

### Next

Stage 2, at `check_options_arg` (`crates/nvs-types/src/expr/args.rs:1093`):
- Read the option's mark through the positional path (`Admitted`, `check_arg_admitting_quals`). A
  contagious option must carry contagion into the result, as a positional one does.
- `sink_site`/`sink_help` (`args.rs:1313`) already give help for a `Sink` option. Check that their
  advice fits the new Http sinks.
- The comments that say an options bag's mark is never read must be rewritten. The Http `form`/`body`
  comment near `crates/nvs-stdlib/src/http.rs:1014` says this, and so may `nvs_types::core_lib`'s
  `qual_of`.
- Write the conformance case `tests/conformance/core/an-option-carries-the-mark-its-row-declares.nvst`
  and rewrite the rule's options sentence.

Tests that may go red at stage 4:
- `nvs-types` `a_sink_names_the_launderers_of_its_own_class`, which now sees the new Http sinks.
- Any conformance or hostile case that passes a tainted value to a neutral option and expects a
  refusal.

### Backlog
