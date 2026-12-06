---
looper: 1
title: "Core\\Str::equals ignores case by folding, and the compiler names the clearer form"
summary: "Reached when Core\\Str::equals exists, ignoreCase folds and ignoreCaseByLetter lowercases on every Core\\Str member that had caseInsensitive, lower(a) == lower(b), its fold form and a mapped call against a literal compile without copies, every silent cheaper form with a clearer written form raises an info with its fix, a case-mapped side compared with a literal it can never equal warns, and the members have their cards, proofs and pages."
context: [crates/nvs-stdlib/src/str.rs, crates/nvs-ir/src/forms.rs, docs/rules/expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named.md, crates/nvs-diagnostics/src/diagnostic.rs]
stages:
  - id: 1
    title: "the rules say what ignoreCase, ignoreCaseByLetter and an info are"
    status: done
    context: [docs/rules/types/ordering.md, docs/rules/errors/diagnostic-record.md, docs/rules/ide/check-json-is-the-diagnostic-record-as-a-document.md, docs/rules/tooling/a-todo-is-a-comment-the-tools-list.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "Core\\Str::equals exists, and ignoreCase folds on every Core\\Str member that had caseInsensitive"
    status: done
    context: [crates/nvs-stdlib/src/registry.rs, crates/nvs-diagnostics/src/code/types.rs]
  - id: 3
    title: "every program in the tree writes the new options"
    status: done
    context: [docs/examples/core/Str/, website/snippets/]
  - id: 4
    title: "the compiler raises an info, and every silent form with a clearer written form raises one"
    status: done
    context: [crates/nvs-diagnostics/src/record.rs, crates/nvs-diagnostics/src/render.rs, crates/nvs-lsp/src/diagnostics.rs, crates/nvs-diagnostics/src/code/warnings.rs, crates/nvs-ir/src/lower/tests.rs]
  - id: 5
    title: "a case-mapped comparison compiles without copies, and one that can never be true warns"
    status: done
    context: [crates/nvs-diagnostics/src/code/warnings.rs, tests/conformance/forms/calls/, crates/nvs-ir/src/lower/tests.rs]
  - id: 6
    title: the feature proofs, the help and the website
    status: done
    context: [docs/agent/testing.md, docs/agent/prose.md, docs/examples/core/Str/, benches/members/core/Str/, website/src/data/changes.json]
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: str-case
    stage: 3
    name: "equals, compare, indexOf, lastIndexOf, replace and replaceAll give the fold and the lowercase answers, and both options together throw"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/str-ignore-case-folds-and-by-letter-lowercases.nvst]
    timeout: 1800
  - id: forms
    stage: 5
    name: "every cheaper-form row, the case rows among them, has its cases, its info where it owes one, and they pass"
    run: [bun, nv, suite, tests/conformance/, --no-cheaper-forms-too]
    timeout: 1800
  - id: proofs
    stage: 6
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, ignore-case]
    timeout: 600
  - id: close
    stage: 7
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, ignore-case]
    timeout: 900
---

# Core\Str::equals ignores case by folding, and the compiler names the clearer form

## Why

Projects compare text without case all the time: a typed status against a list of labels, an email
against a stored one. Today that is written `Core\Str::lower($a) == Core\Str::lower($b)`. It makes two
copies for every comparison, and it fails for text such as `STRASSE` and `straße`. Only
`Core\Str::fold` gets that right, and nothing points a programmer to it. `Core\Str` has no equality
member, so the correct comparison is `compare(...) == 0` or folding both sides by hand.

Measured on the release `nvs` (2026-11-30), 1M comparisons of short labels, `Core\Str::lower` on both
sides against `Core\Str::compare` with `caseInsensitive` (no copies) as the stand-in for the fast form:

| Strings | `lower(a) == lower(b)` | no copies | Gain |
|---|---|---|---|
| equal but for case | 274–293 ms | 142–144 ms | ~2x |
| different | 271–294 ms | 48–49 ms | ~6x |

A loop that looks a value up in a list compares mostly different strings, so 6x is the common case.

A `lower string` qualifier, the first idea, was declined: see the Declined list under stage 1.

## Standing decisions

The user's calls (2026-11-30), not to be reopened:

- **No `lower` or `upper` qualifier.** The clear comparison is a member, and the compiler makes the
  common hand-written forms fast.
- **`Core\Str::equals(a, b, { … })` is added.**
- **`ignoreCase` means folding on every `Core\Str` member that has the option**, not on `equals` alone.
  `equals("STRASSE", "straße", { ignoreCase: true })` is `true`. Novis is pre-alpha, so the changed
  results of the other members are allowed.
- **Two booleans, and the old name is gone.** `caseInsensitive` is removed from `Core\Str`.
  `{ ignoreCase: true }` folds. `{ ignoreCaseByLetter: true }` lowercases, so `ß` and `SS` differ; it
  is for matching another system's rule, and it is the same-result fix of the info on
  `lower(a) == lower(b)`. The short name gives the correct answer, because Unicode defines caseless
  matching as folding.
- **`lower(a) == lower(b)` is compiled without copies, silently, and raises an info with the fix.**
  An info is a new diagnostic level below a warning. The user's reason: the program is already fast,
  but a hint to write the better form is always good.
- **The info covers every silent cheaper form whose written alternative is clearer**, not this row
  alone. The table under stage 4 says which rows.

The session's calls, each with its fallback:

- **Definitions.** `ignoreCase` compares as if both strings had gone through `Core\Str::fold`, and
  `ignoreCaseByLetter` as if both had gone through `Core\Str::lower`, word-final `Σ` included
  (`crates/nvs-stdlib/src/str.rs:4853`). A search member searches the mapped haystack for the mapped
  needle and returns offsets in the original. Today's per-letter key at
  `crates/nvs-stdlib/src/str.rs:3373` ignores the `Σ` context, so `ignoreCaseByLetter` fixes that.
- **Both options `true` together** is a compile error where both are literals, and the options' usual
  `Core` error thrown at run time otherwise. It takes the next free `E` code.
- **`Core\Regex` keeps its `caseInsensitive` option.** It is PCRE's `i` flag, which no regex engine
  can fold, and its card already says `ß` and `SS` differ. Only `Core\Str` changes.
- **`equals` takes `Qual::Neutral` on both text parameters**, as `compare` does
  (`crates/nvs-stdlib/src/str.rs:336`): a tainted argument is allowed, and `secret` is refused. A row
  below never fires when an operand is `secret`, because `==` on two secrets is constant-time
  (`rule:security/secret-comparison-is-constant-time`).
- **`equals` with no case option is `==`.** It is a cheaper-form row compiled as `a == b`, with an
  info whose fix is `a == b`.
- **The info level.** `Severity::Info` sits between `Help` and `Warning` in
  `crates/nvs-diagnostics/src/diagnostic.rs:28`. Info codes take a new `I` letter, from `I1001`.
  `nvs check` prints infos by default, and they never change its exit status. The language server
  shows them as `Information`, as todos already are (`rule:tooling/a-todo-is-a-comment-the-tools-list`).
  An info's fix gives the same result, so it is an ordinary fix that `nvs check --fix` applies, never an
  `alternative`. Fallback: if the `I` letter breaks a code-table check, the infos take `W` numbers
  with the info severity, and the rule says so.
- **The new rows**, all `Proof::Static`, all only where neither operand is `secret`:

  | As written | Compiled as | Info and its fix |
  |---|---|---|
  | `lower(a) == lower(b)`, `!=` | a no-copy comparison by `lower`'s mapping | `Core\Str::equals(a, b, { ignoreCaseByLetter: true })` |
  | `fold(a) == fold(b)`, `!=` | a no-copy comparison by `fold`'s mapping | `Core\Str::equals(a, b, { ignoreCase: true })` |
  | `upper(a) == upper(b)`, `!=` | a no-copy comparison by `upper`'s mapping | none: no option gives `upper`'s answer (`ı` and `i` are equal in upper case) |
  | `lower(a) == "x"` where `lower("x")` is `"x"`, and the `fold` form | the same comparison against the literal | the `equals` form with the literal |
  | `Core\Str::equals(a, b)` with no case option | `a == b` | `a == b` |

  Each row is built only if it measures 2x or better, as the cheaper-form rule requires. The `fold`,
  `upper` and literal rows are measured in stage 5 and dropped, with their figures in the Declined
  list, if they fall short. Stage 5 measured them: `fold` and the literal row are built. `upper` and
  `equals` with no option fell short and are declined. `lower` measured 1.27x and is built anyway,
  because the user's call above requires it; the rule says so beside its figure. Fallback: none.
- **A case-mapped side compared with a literal it can never equal warns.** `lower($x) == "Admin"` is
  never `true`. It is `W1040`, raised from the written tree, with no fix: the intended literal is not
  known. The same holds for `upper` with a literal that is not upper case, and `fold` with one that is
  not folded.

- **How an applied form becomes an info.** A static row's site pushes a `forms::Recorded` with
  `info: true` onto `Lowering::form_infos`, which becomes `Function::form_infos`. `forms::run` moves
  them into the function's form rows, and adds one for each proven callback row. The rows reach
  `Program::forms` and a stub's `Linked::forms`, so a reload keeps them. `forms::warnings` gives
  `W1034` or `I1001` by the flag. Each `Row` has an `info` column, which
  `every_form_row_has_its_cases` checks by lowering every case. `contains-of-keys` and
  `contains-of-values` raise one too, as the rule's *Info* column says. `nvs check --fix` lowers the
  program and takes the forms' infos alone, so the copy and reread fixes stay out of its batch.
  Stage 5's rows push their infos the same way. Fallback: none needed.
- **`filter-contains` has no `b-assigned` condition.** The callback captures `b` when the filter
  runs, so the fast form gives the same `b`. The compiler already compiled it there. The case's
  program moved into `filter-contains-holds.nvst`, and the rule's *Holds when* cell says why.

**Lanes:** stages 2 and 3 share the corpus and run in order. Stage 4 touches only the diagnostics
crates, `forms.rs` and the language server, so it may run as a side lane after stage 1. Stage 5 needs
stage 2's `equals` and stage 4's info, so it runs after both.

## Stages

### 1. the rules say what ignoreCase, ignoreCaseByLetter and an info are

- [x] A new fragment `docs/rules/core-classes/ignore-case-folds-and-by-letter-lowercases.md:1`: the two
  options and their definitions, the members that take them, both `true`, `equals` and its `Neutral`
  parameters, `Regex` keeping PCRE's flag, what it trades, and a Declined list: a `lower` or `upper`
  string qualifier (it is a fact about the content, so every `Core\Str` member would need a third
  classification beside `tainted` and `secret`; lowercasing is not caseless matching; and `==` would
  need its own rule to catch the bug), one enum option (the user found it too long to write), and
  `caseInsensitive` kept as a third name. Its `docs/ground-rules.md` line, and `bun nv rules --check`
  green.
- [x] `docs/rules/expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named.md`: the opening at
  `:1` says a silent form whose written alternative is clearer raises an info. "Nobody writes a hint for
  it" goes. The table at `:30` gets the five rows above, and an `Info` column on both tables that names
  each row's info or "none" (stage 4 lists them). A new paragraph after `:112` says what an info is, and
  `W1040` gets its paragraph. The Declined list at `:161` gets a `lower` qualifier, and an info on rows
  that are already the natural way to write.
- [x] `docs/rules/errors/diagnostic-record.md:1` and
  `docs/rules/ide/check-json-is-the-diagnostic-record-as-a-document.md:1` name the `info` severity.

### 2. Core\Str::equals exists, and ignoreCase folds on every Core\Str member that had caseInsensitive

**Split:** one session; every file is in the goal's `context`.

- [x] `Core\Str::equals` registered beside `compare` at `crates/nvs-stdlib/src/str.rs:336`, with its
  reference card and `nvs_core_str_equals`. With no option it compares bytes. Both mappings stream both
  strings and stop at the first difference, with no copy. An all-ASCII pair compares by ASCII case.
- [x] `INDEX_OF_OPTIONS` (`crates/nvs-stdlib/src/str.rs:1740`), `LAST_INDEX_OF_OPTIONS` (`:1760`),
  `COMPARE_OPTIONS` (`:1781`), `REPLACE_OPTIONS` (`:1708`) and `REPLACE_ALL_OPTIONS` (`:1727`) take
  `ignoreCase` and `ignoreCaseByLetter` in place of `caseInsensitive`, and each card's option text says
  which mapping it uses in plain words, with `ß` and `SS` as the example.
- [x] The search key at `crates/nvs-stdlib/src/str.rs:3373` takes the mapping: `fold` for `ignoreCase`,
  `lower` with the word-final `Σ` context for `ignoreCaseByLetter`. `compare` (`:4190`), `indexOf`
  (`:3843`) and `replace` (`:3475`) read it.
- [x] Both options `true`: the checker's compile error `E1025`, and the thrown error
  at run time.
- [x] The conformance case the check `str-case` names: each member with each option over `straße` and
  `STRASSE`, `ﬁle` and `FILE`, a word-final `Σ`, and both options together.

### 3. every program in the tree writes the new options

**Split:** an `Explore` subagent lists every file that passes `caseInsensitive` to a `Core\Str` member.
On 2026-11-30, 36 files under `website/src/`, `docs/examples/`, `tests/conformance/` and `benches/`
contain the word, and `Core\Regex` calls among them stay. Writing subagents take disjoint batches.

- [x] Each listed `Core\Str` call gets `ignoreCase` where the program means "any case", and
  `ignoreCaseByLetter` only where its `.out` or its test depends on `ß` and `SS` differing.
- [x] Each changed example's `.out` is regenerated, and any output that changed is read: a change is the
  folding this goal adds, or a bug.

### 4. the compiler raises an info, and every silent form with a clearer written form raises one

**Split:** one session; every file is in the goal's `context`.

- [x] `Severity::Info` at `crates/nvs-diagnostics/src/diagnostic.rs:28`, rendered by
  `crates/nvs-diagnostics/src/render.rs:94`, recorded as `Level::Info` at
  `crates/nvs-diagnostics/src/record.rs:162`, and shown as `Information` at
  `crates/nvs-lsp/src/diagnostics.rs:516`. `nvs check` prints it and keeps its exit status, and
  `nvs check --fix` applies its fix.
- [x] The `I` code letter and `I1001`, "a clearer form of this code exists", in
  `crates/nvs-diagnostics/src/code/`, with a card in plain words.
- [x] `nvs_ir::forms::warnings` at `crates/nvs-ir/src/forms.rs:1258` raises `I1001` for every applied
  static row and every proven callback row marked yes below, with the written fast form as its fix.

  | Row | Info |
  |---|---|
  | `match-null-test` | yes: `Core\Regex::matches(s, p)` |
  | `count-of-keys-or-values` | yes: `Core\Arr::count(a)` |
  | `first-of-keys-or-values` | yes: `firstKey(a)`, `first(a)` |
  | `filter-contains` | yes: `difference(a, b)`, `intersection(a, b)` |
  | `caught-conversion` | yes: `$v = X as ?T;` |
  | `caught-parse` | yes: `$v = K::tryParse(X);` |
  | `foreach-keys-or-values` | the `values` half only: `foreach (m as $v)` |
  | `unread-foreach-key` | yes: the loop without its key |
  | `first-of-filter`, `first-key-of-filter`, `any-of-filter`, `comparator-by`, `comparator-by-desc`, when proven | yes: the fast form the pass already writes |
  | `foreach-range`, `constant-key-literal`, `static-member`, `named-method-call`, `property-getter` | none: the written form is already the natural one |

- [x] `every_form_row_has_its_cases` at `crates/nvs-ir/src/lower/tests.rs:6858` also checks that each
  row marked yes has a case that expects its info, and each row marked none a case that expects no
  info. The existing cases under `tests/conformance/forms/` get their expected infos.

### 5. a case-mapped comparison compiles without copies, and one that can never be true warns

- [x] The five rows of the standing decisions in `ROWS` at `crates/nvs-ir/src/forms.rs:216`, each
  measured first against its written form on the release `nvs`, by counting the copies it saves and
  timing both. A row under 2x is not built, and its figure goes to the rule's Declined list.
  - [x] Measured on the release binary: `fold` 2.6x, literal 2.7x, `lower` 1.27x (built by the user's
    decision), `upper` about 1.3x and `equals` without an option 1.28x (both declined).
  - [x] `lower-compared`, `fold-compared` and `literal-compared` in `ROWS`, lowered by
    `lower_case_compared` in `crates/nvs-ir/src/lower/expr.rs`.
- [x] Their cases under `tests/conformance/forms/calls/`: each row where it holds, a `secret` operand
  where it does not, `ß` against `SS` for each mapping, and a word-final `Σ` for `lower`.
  - [x] `lower` and `fold` take no `secret`, so a `secret` operand cannot reach a row and has no
    case. The site still keeps the written form where the checker recorded a secret comparison.
- [x] `W1040` after `W1039` at `crates/nvs-diagnostics/src/code/warnings.rs:418`, raised from the
  written tree for `lower`, `upper` and `fold` compared with a literal that their mapping changes, with
  a case for each and one for a literal that already matches.

### 6. the feature proofs, the help and the website

- [x] `docs/examples/core/Str/equals/`: `about.md` and three examples (a status label typed in any case,
  `straße` against `STRASSE`, and `ignoreCaseByLetter` where `ß` and `SS` must stay different), with
  their `.out` files. Comments follow AGENTS.md § *Text an end user reads*.
- [x] `benches/members/core/Str/equals.nvs` and its `.scale.nvs`, with `// bench: allocations 0`.
- [x] The `about.md` of `compare`, `indexOf`, `lastIndexOf`, `replace`, `replaceAll`, `fold` and `lower`
  under `docs/examples/core/Str/` are reread. `lower` and `fold` say to compare with `equals`.
- [x] `website/src/data/changes.json` entries: new `Core\Str::equals`; changed `Core\Str::compare`,
  `indexOf`, `lastIndexOf`, `replace` and `replaceAll`; new info diagnostics; new `W1040`.
  `bun nv site --check stale changes review` green.
- [x] `bun nv proofs --owed --goal ignore-case` names nothing.

### 7. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stages 1 to 6 are done. `Core\Str::equals` is `nvs_core_str_equals` in
`crates/nvs-stdlib/src/str.rs`, and both options `true` is `E1025`
(`crates/nvs-types/src/case_options.rs`). `I1001` is raised for every applied form that owes one,
and `W1040` by `check_mapped_literal`. The case rows are `lower-compared`, `fold-compared` and
`literal-compared` in `crates/nvs-ir/src/forms.rs` (`84531630ea`).

Stage 6 added `docs/examples/core/Str/equals/` (about, three examples), its attack under
`tests/hostile/core/Str/equals/` and its bench under `benches/members/core/Str/`. Every example
that wrote `lower(a) == lower(b)`, `fold(a) == fold(b)` or `lower(x) == 'literal'` now writes
`Core\Str::equals`, so no published program raises `I1001`. `changes.json` has four entries, and
ten `Str` members whose tests alone moved are `unseen`. The `Str` perf figures were recorded again,
and the newcomer review ran over all 36 texts. `site --check stale changes review` and
`proofs --gate --goal ignore-case` are green, and `website/src/data/core.json` is rendered on a
fresh binary.

The sweep named nightly run 47514315830 (sha `9967a08c26`) a third time. Its six reds were fixed
on HEAD before stage 4: wasmtime 50.0.4 (`4dd94ddd91`), the LSP tests (`b366c0bc31`,
`ac287f70b1`) and the PDF hostile bound (`8df7841423`).

### Next

Stage 7, a close (the full gate runs at a later goal): `cargo build`, `cargo clippy --all-targets
-- -D warnings`, the goal's own tests by name (`every_form_row_has_its_cases`,
`crates/nvs-types/tests/mapped_literal.rs`,
`ignore_case_folds_and_ignore_case_by_letter_lowercases_in_every_member`), then
`bun nv close --goal ignore-case` and every red it names. Then the goal file is deleted.

Tests that may go red at the gate: none expected. A `.lspt` or `nvs check` snapshot that compares
`lower(..)` with a capitalised literal would now show `warning[W1040]`.

### Backlog

- Push run 47588567711 (`d5a5f4ef98`) has reds that HEAD does not fix yet. Its Miri reds are fixed by
  `192f0c62ee`. Still open:
  - `asan`: `cargo test -p nvs-runtime --lib` passes all 662 tests, then LeakSanitizer reports one
    direct leak of 56 bytes at exit. The frames are unsymbolized. Reproduce it with ASAN in WSL and
    symbolize it.
  - `zero_growth` (`crates/nvs-cli/tests/zero_growth.rs:371`, `:504`) and `cold_memory`
    (`cold_memory.rs:1061`, `:1101`) fail on Linux x86_64, aarch64 and macOS, a different set of
    kinds on each. The deltas are +1203 in one kind and -1203 in the next, plus ±24, -19 and +64 bytes.
    `every_request_kind_grows_nothing` passes alone in WSL on HEAD. One allocation that lands in a
    different window each run looks like a timed or first-use event. Read the playbook's timed-event
    bullet before bisecting.
- Windows flake: `an_edit_during_a_parallel_index_requeues_the_entries_that_read_it`
  (`crates/nvs-lsp/tests/incremental.rs:2022`) filed a different index once, in nightly 47514315830.
  If it shows again, print both `indexed` lists whole.
- Windows: the hostile `Pdf-Document/fromHtml/01-html-nested-and-broken.nvs` got a 30 s bound in
  `8df7841423`. Its step 8 (100000 nested `div` elements) is still unexplained under load.
