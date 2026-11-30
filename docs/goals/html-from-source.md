---
looper: 1
title: Stored HTML becomes Markup with a written reason
summary: "Reached when Core\\Html::fromSource(string $source, string $reason) returns a Core\\Html\\Markup with the source's bytes, a tainted source and a computed reason do not compile, an empty reason throws, E0417's help names the member, the rules say it is the written way into the carrier as toSource is the way out, and the member has its proofs, help and pages."
context: [crates/nvs-stdlib/src/html.rs, crates/nvs-types/src/reasons.rs, docs/rules/core-classes/html-to-source.md, docs/rules/core-classes/html-auto-escape.md]
stages:
  - id: 1
    title: "the rules say Core\\Html::fromSource is the written way into Markup"
    status: done
    context: [docs/rules/core-classes/html-sanitize.md, docs/rules/security/assert-trusted.md, docs/rules/security/tainted-sources.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "Core\\Html::fromSource is registered, checked and runs"
    status: done
    context: [crates/nvs-types/src/expr/calls.rs, crates/nvs-types/src/core_lib.rs, tests/conformance/core/]
  - id: 3
    title: the feature proofs, the help and the website
    status: open
    context: [docs/agent/testing.md, docs/agent/prose.md, docs/examples/core/Html/, website/src/content/docs/guides/how-to-use/sending-mail.mdx, docs/examples/core/Mail/send/about.md, website/src/data/changes.json]
  - id: 4
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: from-source
    stage: 2
    name: "Core\\Html::fromSource returns Markup with the source's bytes, and an empty reason throws"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/html-from-source-returns-the-bytes-as-markup.nvst]
    timeout: 1800
  - id: from-source-refuses
    stage: 2
    name: "a tainted source and a computed reason do not compile at Core\\Html::fromSource"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/html-from-source-refuses-a-tainted-source-and-a-computed-reason.nvst]
    timeout: 1800
  - id: proofs
    stage: 3
    name: "Core\\Html::fromSource owes no feature proof"
    run: [bun, nv, proofs, --owed, --goal, html-from-source]
    timeout: 1800
---

# Stored HTML becomes Markup with a written reason

## Why

`Core\Html\Markup` has a written way out, `Core\Html::toSource(Markup, reason)`, and no way back in for
text the program did not write as a literal. So an `.html` file a project ships, an email template kept
in a file, or a fragment cached with `toSource` can never be written to a page or sent as an HTML mail.
`Core\Html::sanitize` is no answer for trusted HTML: its closed list drops `style`, `class` and `<style>`.
A user report hit this with a framework's queued mail, and the user decided the language needs the door.

## Standing decisions

The user's calls (2026-11-30), not to be reopened:

- **The member is `Core\Html::fromSource(string $source, string $reason): Core\Html\Markup`**, the mirror
  of `toSource`, in the same escape-hatch shape as `Core\Taint::assertTrusted` and `Core\Secret::reveal`.
- **It takes a plain `string` only.** A `tainted` source does not compile, through the existing
  unclassified-parameter check (`rule:security/unclassified-parameter-refuses-tainted`). A file read
  through `Core\IO` is plain (`rule:security/tainted-sources`), so it needs one call. A DB row, a cache
  or session entry, `Core\Storage`, a job's arguments and request data are tainted, so they pass through
  `Core\Taint::assertTrusted` first: two written reasons, because stored XSS is where the risk is.

The session's calls, each with its fallback:

- **The reason is the same as `toSource`'s:** a string literal at the call, non-empty, one more row in
  `crates/nvs-types/src/reasons.rs`'s `REASONS`. An empty literal throws at run time, as `toSource`'s does.
- **The bytes are not parsed, checked or changed.** `fromSource` trusts them as `as Markup` trusts a
  literal. Parsing would cost a request-path parse and could only repair, never refuse, since an HTML
  parse never fails (`rule:core-classes/html-parsing`). `toSource` then `fromSource` gives the same bytes.
- **No `bytes` form.** A program decodes bytes to a string first. If a real case needs one, it is a
  second row like `assertTrustedBytes`.
- **E0417's help names `fromSource`** for text the program trusts, after the template and the escape.
- **What it spends:** one carrier object per call. The carrier shares the source string's bytes by
  reference and copies none, as `as Markup` does. No memory is held past the request.
- **The source is written `Qual::Sink`, not left unclassified.** The library's own tests fail on an
  unclassified parameter, and raw HTML is an instruction a browser runs (`rule:security/sink-predicate`),
  so the refusal is the sink mark's. A `tainted` source gets its own E0401 help naming `sanitize` and
  `assertTrusted`, because `Core\Html`'s launderers return a `Markup`, which this parameter does not take.
  Fallback: none needed; the user's call is unchanged in what compiles.
- **Where it is written:** `rule:core-classes/html-to-source` becomes the rule of both written doors (its
  title and lead name both members). `rule:core-classes/html-auto-escape`'s "a runtime-computed or
  `tainted` string can never become `Markup` that way" stays true of `as Markup` and points at
  `fromSource`. `rule:core-classes/html-sanitize`'s "fourth way to obtain one" count is rewritten so it
  does not depend on a number.
- **A `Markup` still cannot be serialized** (`rule:classes/serialize-is-a-closed-format`): a program
  stores `toSource`'s string and calls `fromSource` when it reads it back.

## Stages

### 1. the rules say Core\Html::fromSource is the written way into Markup

- [x] `docs/rules/core-classes/html-to-source.md:1` states both members, the plain-`string` source, the
  two-reason path for tainted text, and a Declined list: a tainted source accepted with one reason, a
  sealed `Markup` instead, a parse of the bytes. Its `docs/ground-rules.md` line names both members.
- [x] `docs/rules/core-classes/html-auto-escape.md:13` points at `fromSource` beside the literal rule.
- [x] `docs/rules/core-classes/html-sanitize.md:1` drops the "fourth way" count.

### 2. Core\Html::fromSource is registered, checked and runs

**Split:** one session; every file is in the goal's `context`.

- [x] The member row beside `toSource`'s at `crates/nvs-stdlib/src/html.rs:274`, its native function beside
  `nvs_core_html_to_source` at `crates/nvs-stdlib/src/html.rs:1104`, its symbol at
  `crates/nvs-stdlib/src/html.rs:663`, and its reference card beside `toSource`'s at
  `crates/nvs-stdlib/src/html.rs:582`.
- [x] The `REASONS` row at `crates/nvs-types/src/reasons.rs:76`, and the comment at
  `crates/nvs-types/src/expr/calls.rs:969` names both members.
- [x] The roster tests at `crates/nvs-stdlib/src/html.rs:3254` and `crates/nvs-stdlib/src/html.rs:3344`
  place the new member. The second stays the test of the one way out.
- [x] E0417's help names `fromSource`.
- [x] The two conformance cases the checks name, plus a Rust test of the round trip
  `fromSource(toSource($m))`.

### 3. the feature proofs, the help and the website

- [ ] `bun nv proofs --id 'Core\Html::fromSource'`: `about.md`, three examples (an email template read from
  a project file with `Core\IO`, a fragment cached with `toSource` and read back through `assertTrusted`,
  a queued job that sends stored HTML), one bench with its growth, one attack (request text through
  `fromSource` does not compile), and its help.
- [ ] `docs/examples/core/Mail/send/about.md` and the background section of
  `website/src/content/docs/guides/how-to-use/sending-mail.mdx` are reread. They keep "build the HTML in
  the job" as the first way, and may name `fromSource` for stored HTML.
- [ ] A `website/src/data/changes.json` entry, and `bun nv site --check stale changes review` green.

### 4. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 and 2 are done. `Core\Html::fromSource` is registered in `crates/nvs-stdlib/src/html.rs`
(row, card `FROM_SOURCE_DOC`, native `nvs_core_html_from_source`, symbol), its source is
`Text(Qual::Sink)` and its reason `Text(Qual::Neutral)`, and `REASONS` has its row. E0417's card and
help name it, and a `tainted` source gets its own E0401 help in `nvs-types/src/expr/args.rs`'s
`sink_help` (`sanitize`, or `assertTrusted` first). Three conformance cases are in
`tests/conformance/core/html-from-source-*.nvst` and in the rule's `guardedBy`: the third
(composing) exists because `conformance_coverage`'s floor needs three cases per member. Both stage 2
checks are green, as are `tainted`, `capability`, `ext_world`, `taint_signatures`,
`conformance_coverage` and `start_cost`. The nightly run 46256794684 the sweep named is the one at
2d3b8043d1 already read: its causes are fixed at HEAD.

### Next

Stage 3, from its items above. `bun nv proofs --id 'Core\Html::fromSource'` lists what is owed and
where: `about.md` under `docs/examples/core/Html/fromSource/`, three examples, a bench, an attack and
the help. The two Rust tests already carry `// covers: Core\Html::fromSource`. The generated copies
of the roster are stale and go red until regenerated: `docs/reference/core/Html.md`,
`website/src/data/core.json`, `website/public/llms-full.txt` and the E0417 card's copies (the
reference and help snapshots, and `site --check stale`). Then the `changes.json` entry and
`bun nv site --check stale changes review`.

### Backlog
